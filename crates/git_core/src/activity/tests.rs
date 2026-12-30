use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;

struct TestRepo(PathBuf);

impl TestRepo {
    fn new(label: &str) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "githunk-activity-test-{label}-{}-{nonce}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        let path = githunk_util::path::canonicalize_path(&path).unwrap();
        let status = Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        Self(path)
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn commit_as(
        &self,
        name: &str,
        email: &str,
        date: &str,
        message: &str,
        file: &str,
        content: &str,
    ) -> [u8; 20] {
        std::fs::write(self.0.join(file), content).unwrap();
        self.git(&["add", file]);
        let output = Command::new("git")
            .args([
                "-c",
                &format!("user.name={name}"),
                "-c",
                &format!("user.email={email}"),
                "commit",
                "-qm",
                message,
            ])
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date)
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(output.status.success());
        let hex = self.git(&["rev-parse", "HEAD"]);
        parse_oid(&hex).unwrap()
    }
}

impl Drop for TestRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Some(stripped) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        return PathBuf::from(stripped);
    }
    path.to_path_buf()
}

#[test]
fn deduplicates_linked_worktrees_preferring_main_worktree() {
    let repo = TestRepo::new("worktree");
    repo.commit_as(
        "Alice",
        "alice@example.com",
        "2026-12-12T10:00:00+00:00",
        "init",
        "README.md",
        "hello\n",
    );
    let wt_path = repo.0.join("linked-wt");
    let wt_git = git_path(&wt_path);
    let wt_str = wt_git.to_str().unwrap();
    repo.git(&["worktree", "add", "-qb", "feat", wt_str]);

    let missing = repo.0.join("does-not-exist");
    let entries = resolve_activity_repositories(&[wt_path.clone(), repo.0.clone(), missing]);
    assert_eq!(entries.len(), 2);
    match &entries[0].status {
        ActivityRepoStatus::Ready { context, .. } => {
            assert_eq!(context.work_dir, repo.0);
            assert_eq!(context.git_dir, context.common_dir);
        }
        other => panic!("expected main worktree entry, got {other:?}"),
    }
    assert!(matches!(entries[1].status, ActivityRepoStatus::Missing));

    // Cleanup linked worktree before Drop
    repo.git(&["worktree", "remove", "--force", wt_str]);
}

#[test]
fn handles_empty_repo_stashes_branch_scopes_and_mailmap() {
    let repo = TestRepo::new("scopes");
    let cli = GitCli::default();
    let ctx = RepoContext::open(&repo.0).unwrap();

    // Unborn empty repo returns empty scan without failing
    let empty_scan =
        scan_repo_activity_headers(&ctx, &cli, &ActivityBranchScope::LocalBranchesAndHead, true)
            .unwrap();
    assert!(empty_scan.commits.is_empty());

    repo.git(&["config", "user.email", "LocalMe@Example.com"]);
    let emails = read_configured_user_emails(std::slice::from_ref(&repo.0), &cli);
    assert!(emails.contains("localme@example.com"));

    // Root commit + mailmap
    std::fs::write(
        repo.0.join(".mailmap"),
        "Alice Canonical <alice@canon.dev> <alice@old.dev>\n",
    )
    .unwrap();
    repo.git(&["add", ".mailmap"]);
    repo.commit_as(
        "Alice Old",
        "alice@old.dev",
        "2026-12-12T10:00:00+00:00",
        "root",
        "a.txt",
        "one\ntwo\n",
    );

    // Create a stash that must be excluded
    std::fs::write(repo.0.join("a.txt"), "dirty\n").unwrap();
    repo.git(&["stash", "push", "-qm", "wip-stash"]);

    // Feature branch commit
    repo.git(&["checkout", "-qb", "feature"]);
    let feat_oid = repo.commit_as(
        "Bob",
        "bob@example.com",
        "2026-12-12T12:00:00+00:00",
        "feat",
        "b.txt",
        "x\ny\nz\n",
    );

    // Switch back to main
    repo.git(&["checkout", "-q", "main"]);

    let head_only =
        scan_repo_activity_headers(&ctx, &cli, &ActivityBranchScope::HeadOnly, true).unwrap();
    assert_eq!(head_only.commits.len(), 1);
    assert_eq!(head_only.authors[0].email.as_ref(), "alice@canon.dev");

    let local_and_head =
        scan_repo_activity_headers(&ctx, &cli, &ActivityBranchScope::LocalBranchesAndHead, true)
            .unwrap();
    assert_eq!(local_and_head.commits.len(), 2);
    assert!(local_and_head.commits.iter().any(|c| c.oid == feat_oid));

    let without_mailmap =
        scan_repo_activity_headers(&ctx, &cli, &ActivityBranchScope::HeadOnly, false).unwrap();
    assert_eq!(without_mailmap.authors[0].email.as_ref(), "alice@old.dev");
}

#[test]
fn parses_root_binary_rename_and_merge_numstats_and_range_summary() {
    let repo = TestRepo::new("numstat");
    let cli = GitCli::default();
    let ctx = RepoContext::open(&repo.0).unwrap();

    let root_oid = repo.commit_as(
        "Alice",
        "alice@example.com",
        "2026-12-12T09:00:00+00:00",
        "root",
        "file.txt",
        "a\nb\nc\n",
    );

    // Binary commit
    std::fs::write(repo.0.join("img.bin"), [0_u8, 1, 2, 3, 0]).unwrap();
    repo.git(&["add", "img.bin"]);
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Alice",
            "-c",
            "user.email=alice@example.com",
            "commit",
            "-qm",
            "add binary",
        ])
        .current_dir(&repo.0)
        .output()
        .unwrap();
    assert!(output.status.success());
    let bin_oid = parse_oid(&repo.git(&["rev-parse", "HEAD"])).unwrap();

    // Branch + commit + merge back to main
    repo.git(&["checkout", "-qb", "feat", "HEAD~1"]);
    let feat_oid = repo.commit_as(
        "Bob",
        "bob@example.com",
        "2026-12-12T11:00:00+00:00",
        "feat change",
        "feat.txt",
        "1\n2\n3\n4\n",
    );
    repo.git(&["checkout", "-q", "main"]);
    repo.git(&[
        "-c",
        "user.name=Alice",
        "-c",
        "user.email=alice@example.com",
        "merge",
        "--no-ff",
        "-qm",
        "merge feat",
        "feat",
    ]);
    let merge_oid = parse_oid(&repo.git(&["rev-parse", "HEAD"])).unwrap();

    let scan =
        scan_repo_activity_headers(&ctx, &cli, &ActivityBranchScope::LocalBranchesAndHead, true)
            .unwrap();
    let merge_rec = scan.commits.iter().find(|c| c.oid == merge_oid).unwrap();
    assert!(merge_rec.is_merge);

    let stats =
        scan_repo_line_stats_for_oids(&ctx, &cli, &[root_oid, bin_oid, feat_oid, merge_oid])
            .unwrap();
    assert_eq!(
        stats[&root_oid],
        CommitLineStats {
            insertions: 3,
            deletions: 0,
            files_changed: 1,
        }
    );
    assert_eq!(
        stats[&bin_oid],
        CommitLineStats {
            insertions: 0,
            deletions: 0,
            files_changed: 1,
        }
    );
    assert_eq!(
        stats[&feat_oid],
        CommitLineStats {
            insertions: 4,
            deletions: 0,
            files_changed: 1,
        }
    );
    // Merge commits do not double-count child branch lines
    assert_eq!(stats[&merge_oid], CommitLineStats::default());

    assert!(is_ancestor_oid(&ctx, &cli, root_oid, merge_oid).unwrap());
    assert!(!is_ancestor_oid(&ctx, &cli, merge_oid, root_oid).unwrap());
    assert_eq!(
        merge_base_oid(&ctx, &cli, "main", "feat").unwrap(),
        Some(feat_oid)
    );

    let range_summary = load_range_author_summary(&ctx, &cli, root_oid, merge_oid, true).unwrap();
    assert_eq!(range_summary.commit_count, 2); // excludes merge commit
    assert_eq!(range_summary.insertions, 4);
    assert_eq!(range_summary.authors.len(), 2);
    assert!(
        range_summary
            .file_authors
            .contains_key(Path::new("feat.txt"))
    );

    let details = load_activity_commits_summary(&ctx, &cli, &[feat_oid], true).unwrap();
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].subject, "feat change");
}

#[test]
fn prefers_conventional_review_base_branch() {
    let branches = |names: &[&str]| {
        names
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        default_review_base_branch(&branches(&["feat", "main"])).as_deref(),
        Some("main")
    );
    assert_eq!(
        default_review_base_branch(&branches(&["feat", "master", "develop"])).as_deref(),
        Some("master")
    );
    assert_eq!(
        default_review_base_branch(&branches(&["feat", "release"])).as_deref(),
        Some("feat")
    );
    assert_eq!(default_review_base_branch::<&str>(&[]), None);
}

#[test]
fn incremental_header_scan_appends_new_commits_and_falls_back_on_reset() {
    let repo = TestRepo::new("incremental");
    let cli = GitCli::default();
    let ctx = RepoContext::open(&repo.0).unwrap();

    let c1 = repo.commit_as(
        "Alice",
        "alice@example.com",
        "2026-12-12T10:00:00+00:00",
        "first",
        "a.txt",
        "1\n",
    );
    let initial =
        scan_repo_activity_headers(&ctx, &cli, &ActivityBranchScope::LocalBranchesAndHead, true)
            .unwrap();
    assert_eq!(initial.commits.len(), 1);
    assert_eq!(initial.tip_oids, vec![c1]);

    // Unchanged repo returns Unchanged without rescanning
    let unchanged = scan_repo_activity_headers_incremental(
        &ctx,
        &cli,
        &ActivityBranchScope::LocalBranchesAndHead,
        true,
        Some(&initial),
    )
    .unwrap();
    assert!(matches!(unchanged, IncrementalHeaderScanOutcome::Unchanged));

    // Fast-forward commit is merged incrementally
    let c2 = repo.commit_as(
        "Bob",
        "bob@example.com",
        "2026-12-12T11:00:00+00:00",
        "second",
        "b.txt",
        "2\n",
    );
    let IncrementalHeaderScanOutcome::Updated(after_c2) = scan_repo_activity_headers_incremental(
        &ctx,
        &cli,
        &ActivityBranchScope::LocalBranchesAndHead,
        true,
        Some(&initial),
    )
    .unwrap() else {
        panic!("expected Updated after new commit");
    };
    assert_eq!(after_c2.commits.len(), 2);
    assert!(after_c2.commits.iter().any(|c| c.oid == c1));
    assert!(after_c2.commits.iter().any(|c| c.oid == c2));
    assert_eq!(after_c2.authors.len(), 2);
    assert_eq!(after_c2.tip_oids, vec![c2]);

    // Creating a branch pointing to an existing commit needs no new commits
    repo.git(&["branch", "alias-branch"]);
    let IncrementalHeaderScanOutcome::Updated(after_branch) =
        scan_repo_activity_headers_incremental(
            &ctx,
            &cli,
            &ActivityBranchScope::LocalBranchesAndHead,
            true,
            Some(&after_c2),
        )
        .unwrap()
    else {
        panic!("expected Updated when refs_fingerprint changes");
    };
    assert_eq!(after_branch.commits.len(), 2);

    // Resetting HEAD~1 drops c2 -> must fall back to full scan and drop c2
    repo.git(&["branch", "-D", "alias-branch"]);
    repo.git(&["reset", "--hard", "HEAD~1"]);
    let IncrementalHeaderScanOutcome::Updated(after_reset) =
        scan_repo_activity_headers_incremental(
            &ctx,
            &cli,
            &ActivityBranchScope::LocalBranchesAndHead,
            true,
            Some(&after_branch),
        )
        .unwrap()
    else {
        panic!("expected Updated after reset");
    };
    assert_eq!(after_reset.commits.len(), 1);
    assert_eq!(after_reset.commits[0].oid, c1);
    assert_eq!(after_reset.tip_oids, vec![c1]);
}

#[test]
fn range_author_summary_does_not_emit_rename_arrow_paths() {
    let repo = TestRepo::new("rename-no-arrow");
    let ctx = RepoContext::open(&repo.0).unwrap();
    let cli = GitCli::default();
    std::fs::create_dir_all(repo.0.join("src")).unwrap();
    let base = repo.commit_as(
        "Alice",
        "alice@example.com",
        "2026-01-01T10:00:00Z",
        "init",
        "src/old_name.rs",
        "fn a() {}\nfn b() {}\n",
    );
    repo.git(&["mv", "src/old_name.rs", "src/new_name.rs"]);
    std::fs::write(
        repo.0.join("src/new_name.rs"),
        "fn a() {}\nfn b() {}\nfn c() {}\n",
    )
    .unwrap();
    repo.git(&["add", "src/new_name.rs"]);
    repo.git(&[
        "-c",
        "user.name=Alice",
        "-c",
        "user.email=alice@example.com",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "rename file",
    ]);
    let head = crate::head_oid(&ctx, &cli).unwrap().unwrap();
    let summary = load_range_author_summary(&ctx, &cli, base, head, false).unwrap();
    assert!(!summary.file_authors.is_empty());
    for path in summary.file_authors.keys() {
        assert!(
            !path.to_string_lossy().contains("=>"),
            "unexpected rename arrow in file_authors key: {}",
            path.display()
        );
    }
}
