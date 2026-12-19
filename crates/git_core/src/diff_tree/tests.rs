use super::*;
use crate::context::RepoContextExt;
use githunk_review_model::DiffRow;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

struct TestRepo {
    path: PathBuf,
    cli: crate::cli_runner::GitCli,
}

impl TestRepo {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let id = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "githunk-diff-{label}-{}-{nonce}-{id}",
            std::process::id()
        ));
        std::fs::create_dir(&path).unwrap();
        let cli = crate::cli_runner::GitCli::default();
        let repo = Self { path, cli };
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo.git(&["config", "user.name", "GitHunk Tests"]);
        repo.git(&["config", "user.email", "githunk@example.invalid"]);
        std::fs::write(repo.path.join("tracked.txt"), "one\ntwo\n").unwrap();
        repo.git(&["add", "."]);
        repo.git(&["commit", "-qm", "initial"]);
        repo
    }

    fn git(&self, args: &[&str]) {
        self.cli.run(&self.path, args).unwrap();
    }

    fn context(&self) -> RepoContext {
        RepoContext::open(&self.path).unwrap()
    }

    fn head(&self) -> [u8; 20] {
        let repo = gix::open(&self.path).unwrap();
        repo.head_id()
            .unwrap()
            .detach()
            .as_slice()
            .try_into()
            .unwrap()
    }
}

impl Drop for TestRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[test]
fn commit_to_worktree_diff_uses_commit_as_a_and_worktree_as_b() {
    let repo = TestRepo::new("commit-worktree");
    std::fs::write(repo.path.join("tracked.txt"), "one\nworking\n").unwrap();
    let context = repo.context();
    let change = FileChange {
        path: PathBuf::from("tracked.txt"),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Modified),
    };
    let diff = load_commit_worktree_file_diff(&context, &repo.head(), &change).unwrap();
    assert_eq!(diff.added, 1);
    assert_eq!(diff.removed, 1);
    assert!(diff.rows.iter().any(
        |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "working")
    ));
}

#[test]
fn fingerprints_raw_content_instead_of_rendered_rows() {
    let first = diff_contents(Path::new("a.rs"), b"same\n", b"same\n").unwrap();
    let identical = diff_contents(Path::new("a.rs"), b"same\n", b"same\n").unwrap();
    let changed = diff_contents(Path::new("a.rs"), b"same\n", b"diff\n").unwrap();
    assert_eq!(first.fingerprint, identical.fingerprint);
    assert_ne!(first.fingerprint, changed.fingerprint);
}

#[test]
fn leaves_unquoted_patch_paths_in_place() {
    let patch =
        String::from("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-a\n+b\n");
    let allocation = patch.as_ptr();

    let normalized = normalize_quoted_patch_paths(patch);

    assert_eq!(normalized.as_ptr(), allocation);
    assert!(normalized.contains("--- a/a.rs\n+++ b/a.rs"));
}

#[test]
fn rejects_large_worktree_files_from_metadata() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("githunk-large-diff-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = std::fs::File::create(dir.join("large.bin")).unwrap();
    file.set_len(MAX_DIFF_BYTES as u64 + 1024).unwrap();

    let source = read_worktree(&dir, Path::new("large.bin")).unwrap();
    assert_eq!(source.large_size(), Some(MAX_DIFF_BYTES as u64 + 1024));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn loads_worktree_diff_against_index() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("githunk-diff-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["config", "core.autocrlf", "false"],
        vec!["config", "user.name", "GitHunk Test"],
        vec!["config", "user.email", "test@example.com"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    std::fs::write(dir.join("a.rs"), "one\ntwo\n").unwrap();
    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["add", "."])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["commit", "-qm", "initial"])
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(dir.join("a.rs"), "one\nthree\n").unwrap();

    let context = RepoContext::open(&dir).unwrap();
    let repo = gix::open(&dir).unwrap();
    let changes = crate::status::list_changes(&repo).unwrap();
    let diff = load_file_diff(&context, &changes[0]).unwrap();
    assert_eq!(diff.added, 1);
    assert_eq!(diff.removed, 1);
    assert!(diff.rows.iter().any(
        |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "three")
    ));

    std::fs::write(dir.join("a.rs"), "one\nfour\n").unwrap();
    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["add", "."])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["commit", "-qm", "second"])
            .status()
            .unwrap()
            .success()
    );
    let history =
        crate::commit_store::load_history(&context, &crate::cli_runner::GitCli::default()).unwrap();
    let oid = history.head.unwrap();
    let commit_diff = load_commit_file_diff(
        &context,
        &oid,
        &FileChange {
            path: PathBuf::from("a.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        },
    )
    .unwrap();
    assert_eq!(commit_diff.added, 1);
    assert_eq!(commit_diff.removed, 1);
    assert!(
        commit_diff.rows.iter().any(
            |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "four")
        )
    );
    assert!(
        commit_diff.rows.iter().any(
            |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "two")
        )
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn staged_addition_in_an_unborn_repository_compares_against_missing_head() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("githunk-unborn-diff-{nonce}"));
    std::fs::create_dir(&dir).unwrap();
    let cli = crate::cli_runner::GitCli::default();
    cli.run(&dir, &["init", "-q", "-b", "main"]).unwrap();
    std::fs::write(dir.join("first.txt"), "first\n").unwrap();
    cli.run(&dir, &["add", "first.txt"]).unwrap();

    let context = RepoContext::open(&dir).unwrap();
    let repo = gix::open(&dir).unwrap();
    let changes = crate::status::list_changes(&repo).unwrap();
    assert_eq!(changes.len(), 1);
    let diff = load_file_diff(&context, &changes[0]).unwrap();
    assert!(diff.patch.contains("new file mode 100644"));
    assert!(diff.patch.contains("--- /dev/null"));
    assert!(diff.patch.contains("+first"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn preserves_empty_file_addition_and_deletion_headers() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("githunk-empty-diff-{nonce}"));
    std::fs::create_dir(&dir).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "core.autocrlf", "false"],
        vec!["config", "user.name", "GitHunk Tests"],
        vec!["config", "user.email", "githunk@example.invalid"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    std::fs::write(dir.join("base.txt"), "base\n").unwrap();
    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["add", "."])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["commit", "-qm", "initial"])
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(dir.join("empty.txt"), "").unwrap();
    let context = RepoContext::open(&dir).unwrap();
    let added = FileChange {
        path: PathBuf::from("empty.txt"),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Added),
    };
    let diff = load_file_diff(&context, &added).unwrap();
    assert!(diff.patch.contains("new file mode 100644"));
    assert!(diff.patch.contains("--- /dev/null"));
    assert!(!diff.patch.contains("+++ /dev/null"));

    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["add", "empty.txt"])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["commit", "-qm", "add empty file"])
            .status()
            .unwrap()
            .success()
    );
    std::fs::remove_file(dir.join("empty.txt")).unwrap();
    let deleted = FileChange {
        path: PathBuf::from("empty.txt"),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Deleted),
    };
    let diff = load_file_diff(&context, &deleted).unwrap();
    assert!(diff.patch.contains("deleted file mode 100644"));
    assert!(diff.patch.contains("+++ /dev/null"));
    assert!(!diff.patch.contains("--- /dev/null"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn reads_symlink_targets_instead_of_following_them() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("githunk-symlink-diff-{nonce}"));
    std::fs::create_dir(&dir).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "GitHunk Tests"],
        vec!["config", "user.email", "githunk@example.invalid"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    std::os::unix::fs::symlink("missing-target.txt", dir.join("link")).unwrap();
    let context = RepoContext::open(&dir).unwrap();
    let change = FileChange {
        path: PathBuf::from("link"),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Untracked),
    };
    let diff = load_file_diff(&context, &change).unwrap();
    assert!(diff.patch.contains("new file mode 120000"));
    assert!(diff.rows.iter().any(
        |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "missing-target.txt")
    ));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn compares_a_committed_rename_against_its_old_path() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("githunk-rename-diff-{nonce}"));
    std::fs::create_dir(&dir).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "core.autocrlf", "false"],
        vec!["config", "user.name", "GitHunk Tests"],
        vec!["config", "user.email", "githunk@example.invalid"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    std::fs::write(dir.join("old.txt"), "same\n").unwrap();
    for args in [vec!["add", "."], vec!["commit", "-qm", "initial"]] {
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["mv", "old.txt", "new.txt"])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["commit", "-qm", "rename"])
            .status()
            .unwrap()
            .success()
    );
    let context = RepoContext::open(&dir).unwrap();
    let cli = crate::cli_runner::GitCli::default();
    let oid = crate::commit_store::head_oid(&context, &cli)
        .unwrap()
        .unwrap();
    let changes = crate::commit_store::load_commit_files(&context, &cli, oid).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].old_path, Some(PathBuf::from("old.txt")));
    let diff = load_commit_file_diff(&context, &oid, &changes[0]).unwrap();
    assert_eq!(diff.old_path, Some(PathBuf::from("old.txt")));
    assert!(!diff.patch.contains("new file mode"));
    assert_eq!(diff.added, 0);
    assert_eq!(diff.removed, 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn compares_complete_endpoint_trees_in_both_directions() {
    let repo = TestRepo::new("commit-pair");
    repo.git(&["checkout", "-qb", "side"]);
    std::fs::write(repo.path.join("tracked.txt"), "side\n").unwrap();
    repo.git(&["add", "tracked.txt"]);
    repo.git(&["commit", "-qm", "side"]);
    let side = repo.head();
    repo.git(&["checkout", "-q", "main"]);
    std::fs::write(repo.path.join("tracked.txt"), "one\nthree\n").unwrap();
    repo.git(&["add", "tracked.txt"]);
    repo.git(&["commit", "-qm", "target"]);
    let target = repo.head();
    let context = repo.context();
    let cli = repo.cli.clone();
    let pair = crate::commit_store::CommitPair::new(side, target);

    let files = crate::commit_store::load_commit_pair_files(&context, &cli, pair).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, Path::new("tracked.txt"));
    let diff = load_commit_pair_file_diff(&context, pair, &files[0]).unwrap();
    assert_eq!(diff.added, 2);
    assert_eq!(diff.removed, 1);
    assert!(diff.patch.contains("+three"));
    assert!(diff.patch.contains("-side"));

    let reverse = load_commit_pair_file_diff(&context, pair.reversed(), &files[0]).unwrap();
    assert!(reverse.patch.contains("+side"));
    assert!(reverse.patch.contains("-three"));
}

#[test]
fn rejects_gitlinks_instead_of_reading_commit_objects_as_text() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("githunk-gitlink-diff-{nonce}"));
    std::fs::create_dir(&dir).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "GitHunk Tests"],
        vec!["config", "user.email", "githunk@example.invalid"],
        vec!["commit", "--allow-empty", "-qm", "initial"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let context = RepoContext::open(&dir).unwrap();
    let cli = crate::cli_runner::GitCli::default();
    let oid = crate::commit_store::head_oid(&context, &cli)
        .unwrap()
        .unwrap();
    let oid = oid
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args([
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{oid},submodule"),
            ])
            .status()
            .unwrap()
            .success()
    );
    let change = FileChange {
        path: PathBuf::from("submodule"),
        old_path: None,
        staged: Some(ChangeKind::Added),
        unstaged: None,
    };
    let diff = load_file_diff(&context, &change).expect("loads submodule diff");
    assert_eq!(
        diff.submodule,
        Some(SubmoduleDiff {
            before_oid: None,
            after_oid: Some(oid),
            dirty: false,
        })
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn handles_oversized_untracked_staged_and_committed_files() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("githunk-large-diff-{nonce}"));
    std::fs::create_dir(&dir).unwrap();
    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["init", "-b", "main"])
            .status()
            .unwrap()
            .success()
    );
    std::fs::File::create(dir.join("large.bin"))
        .unwrap()
        .set_len(githunk_review_model::diff_engine::MAX_DIFF_BYTES as u64 + 1)
        .unwrap();
    let context = RepoContext::open(&dir).unwrap();
    let change = FileChange {
        path: PathBuf::from("large.bin"),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Added),
    };
    let diff = load_file_diff(&context, &change).unwrap();
    assert_eq!(diff.rows.len(), 2);
    assert!(diff.patch.contains("new file mode 100644"));
    assert!(matches!(
        &diff.rows[0],
        DiffRow::FileHeader { path, .. } if path == Path::new("large.bin")
    ));
    assert!(matches!(
        &diff.rows[1],
        DiffRow::LargeFileNotice {
            is_binary: false,
            ..
        }
    ));

    std::fs::write(dir.join("base.txt"), "base\n").unwrap();
    for args in [
        vec!["config", "core.autocrlf", "false"],
        vec!["config", "user.name", "GitHunk Tests"],
        vec!["config", "user.email", "githunk@example.invalid"],
        vec!["add", "base.txt"],
        vec!["commit", "-qm", "initial"],
        vec!["add", "large.bin"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let staged = FileChange {
        path: PathBuf::from("large.bin"),
        old_path: None,
        staged: Some(ChangeKind::Added),
        unstaged: None,
    };
    let diff = load_file_diff(&context, &staged).unwrap();
    assert_eq!(diff.rows.len(), 2);
    assert!(diff.patch.contains("new file mode 100644"));
    assert!(matches!(
        &diff.rows[0],
        DiffRow::FileHeader { path, .. } if path == Path::new("large.bin")
    ));
    assert!(matches!(
        &diff.rows[1],
        DiffRow::LargeFileNotice {
            is_binary: false,
            ..
        }
    ));

    assert!(
        Command::new("git")
            .current_dir(&dir)
            .args(["commit", "-qm", "add large file"])
            .status()
            .unwrap()
            .success()
    );
    let repo = gix::open(&dir).unwrap();
    let oid = repo.head_id().unwrap().detach();
    let oid: [u8; 20] = oid.as_slice().try_into().unwrap();
    let commit_diff = load_commit_file_diff(
        &context,
        &oid,
        &FileChange {
            path: PathBuf::from("large.bin"),
            old_path: None,
            staged: Some(ChangeKind::Added),
            unstaged: None,
        },
    )
    .unwrap();
    assert!(commit_diff.patch.contains("new file mode 100644"));

    let modified = FileChange {
        path: PathBuf::from("large.bin"),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Modified),
    };
    let first = load_file_diff(&context, &modified).unwrap();
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open(dir.join("large.bin"))
        .unwrap();
    std::io::Write::write_all(&mut file, b"x").unwrap();
    let modified_at = std::fs::metadata(dir.join("large.bin"))
        .unwrap()
        .modified()
        .unwrap();
    file.set_modified(modified_at + std::time::Duration::from_secs(1))
        .unwrap();
    drop(file);
    let second = load_file_diff(&context, &modified).unwrap();
    assert_ne!(first.fingerprint, second.fingerprint);

    std::fs::remove_file(dir.join("large.bin")).unwrap();
    let deleted = FileChange {
        path: PathBuf::from("large.bin"),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Deleted),
    };
    let diff = load_file_diff(&context, &deleted).unwrap();
    assert!(diff.patch.contains("deleted file mode 100644"));
    assert!(diff.patch.contains("+++ /dev/null"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn staged_then_modified_diff_compares_index_to_worktree() {
    let repo = TestRepo::new("staged-worktree");
    std::fs::write(repo.path.join("tracked.txt"), "staged\n").unwrap();
    repo.git(&["add", "tracked.txt"]);
    std::fs::write(repo.path.join("tracked.txt"), "worktree\n").unwrap();

    let context = repo.context();
    let git_repo = gix::open(&repo.path).unwrap();
    let changes = crate::status::list_changes(&git_repo).unwrap();
    let change = changes
        .iter()
        .find(|change| change.path == Path::new("tracked.txt"))
        .unwrap();
    assert_eq!(change.staged, Some(ChangeKind::Modified));
    assert_eq!(change.unstaged, Some(ChangeKind::Modified));

    let diff = load_file_diff(&context, change).unwrap();
    assert_eq!(diff.added, 1);
    assert_eq!(diff.removed, 1);
    assert!(diff.patch.contains("-staged\n+worktree\n"));
    assert!(!diff.patch.contains("-one\n"));
    assert!(!diff.patch.contains("-two\n"));

    let staged = load_staged_file_diff(&context, change).unwrap();
    assert_eq!(staged.added, 1);
    assert_eq!(staged.removed, 2);
    assert!(staged.patch.contains("-one\n-two\n+staged\n"));
    assert!(!staged.patch.contains("+worktree\n"));
    assert!(diff.rows.iter().any(
        |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "worktree")
    ));
}

#[test]
fn renamed_then_modified_diff_uses_the_new_index_path() {
    let repo = TestRepo::new("renamed-worktree");
    repo.git(&["mv", "tracked.txt", "renamed.txt"]);
    std::fs::write(repo.path.join("renamed.txt"), "worktree\n").unwrap();

    let context = repo.context();
    let git_repo = gix::open(&repo.path).unwrap();
    let changes = crate::status::list_changes(&git_repo).unwrap();
    let change = changes
        .iter()
        .find(|change| change.path == Path::new("renamed.txt"))
        .unwrap();
    assert_eq!(change.old_path, Some(PathBuf::from("tracked.txt")));
    assert!(change.staged.is_some());
    assert!(change.unstaged.is_some());

    let diff = load_file_diff(&context, change).unwrap();
    assert_eq!(diff.old_path, None);
    assert!(diff.patch.contains("-one\n-two\n+worktree\n"));
    assert!(!diff.patch.contains("--- /dev/null"));
    assert!(!diff.patch.contains("new file mode"));

    let staged_diff = load_staged_file_diff(&context, change).unwrap();
    assert_eq!(staged_diff.old_path, Some(PathBuf::from("tracked.txt")));
    assert_eq!(staged_diff.added, 0);
    assert_eq!(staged_diff.removed, 0);
}

#[test]
fn commit_diff_compares_a_merge_to_its_first_parent() {
    let repo = TestRepo::new("merge-first-parent");
    std::fs::write(repo.path.join("tracked.txt"), "one\ntwo\nthree\nfour\n").unwrap();
    repo.git(&["commit", "-qam", "base"]);
    repo.git(&["checkout", "-qb", "side"]);
    std::fs::write(repo.path.join("tracked.txt"), "one\ntwo\nthree\nside\n").unwrap();
    repo.git(&["commit", "-qam", "side"]);
    repo.git(&["checkout", "-q", "main"]);
    std::fs::write(repo.path.join("tracked.txt"), "main\ntwo\nthree\nfour\n").unwrap();
    repo.git(&["commit", "-qam", "main"]);
    repo.git(&["merge", "--no-ff", "-m", "merge", "side"]);

    let diff = load_commit_file_diff(
        &repo.context(),
        &repo.head(),
        &FileChange {
            path: PathBuf::from("tracked.txt"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        },
    )
    .unwrap();
    assert_eq!(diff.added, 1);
    assert_eq!(diff.removed, 1);
    assert!(diff.patch.contains("-four\n+side\n"));
    assert!(!diff.patch.contains("-one\n+main\n"));
}

#[cfg(unix)]
#[test]
fn executable_bit_changes_patch_headers_and_fingerprints() {
    use std::os::unix::fs::PermissionsExt;

    let repo = TestRepo::new("executable-mode");
    let path = repo.path.join("tracked.txt");
    let context = repo.context();
    let change = FileChange {
        path: PathBuf::from("tracked.txt"),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Modified),
    };
    let original = load_file_diff(&context, &change).unwrap();
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&path, permissions).unwrap();

    let unstaged = load_file_diff(&context, &change).unwrap();
    assert_eq!(unstaged.added, 0);
    assert_eq!(unstaged.removed, 0);
    assert!(
        unstaged
            .patch
            .contains("old mode 100644\nnew mode 100755\n")
    );
    assert_ne!(original.fingerprint, unstaged.fingerprint);

    repo.git(&["add", "tracked.txt"]);
    let staged = load_file_diff(
        &context,
        &FileChange {
            path: PathBuf::from("tracked.txt"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        },
    )
    .unwrap();
    assert!(staged.patch.contains("old mode 100644\nnew mode 100755\n"));
    assert_ne!(original.fingerprint, staged.fingerprint);
}

#[test]
fn loads_diffs_for_unicode_paths_with_spaces() {
    let repo = TestRepo::new("unicode-path");
    let path = PathBuf::from("docs/你好 world.txt");
    std::fs::create_dir(repo.path.join("docs")).unwrap();
    std::fs::write(repo.path.join(&path), "before\n").unwrap();
    repo.git(&["add", "."]);
    repo.git(&["commit", "-qm", "add unicode path"]);
    std::fs::write(repo.path.join(&path), "after\n").unwrap();

    let context = repo.context();
    let git_repo = gix::open(&repo.path).unwrap();
    let changes = crate::status::list_changes(&git_repo).unwrap();
    let change = changes.iter().find(|change| change.path == path).unwrap();
    let diff = load_file_diff(&context, change).unwrap();
    assert_eq!(diff.path, path);
    assert!(diff.patch.contains(&format!(
        "diff --git {} {}\n",
        r#""a/docs/\344\275\240\345\245\275 world.txt""#,
        r#""b/docs/\344\275\240\345\245\275 world.txt""#
    )));
    assert!(
        diff.patch
            .contains(r#"--- "a/docs/\344\275\240\345\245\275 world.txt""#)
    );
    assert!(
        diff.patch
            .contains(r#"+++ "b/docs/\344\275\240\345\245\275 world.txt""#)
    );
    assert!(diff.patch.contains("-before\n+after\n"));
}

#[test]
fn rejects_conflicts_before_opening_the_repository() {
    let repo = TestRepo::new("conflict-before-open");
    let context = RepoContext {
        work_dir: repo.path.join("missing"),
        git_dir: repo.path.join("missing").join(".git"),
        common_dir: repo.path.join("missing").join(".git"),
        parent_stack: Vec::new(),
    };
    for (staged, unstaged) in [
        (Some(ChangeKind::Conflict), None),
        (None, Some(ChangeKind::Conflict)),
    ] {
        let change = FileChange {
            path: PathBuf::from("tracked.txt"),
            old_path: None,
            staged,
            unstaged,
        };
        assert!(matches!(
            load_file_diff(&context, &change),
            Err(DiffError::Conflict)
        ));
    }
}

#[test]
fn large_file_fingerprints_include_identity_size_and_mode() {
    fn source(size: u64, identity: u64, mode: u32) -> BlobSource {
        BlobSource::TooLarge {
            size,
            identity,
            mode,
        }
    }

    let before = source(4096, 10, 0o100644);
    let after = source(4096, 20, 0o100644);
    let identical = sources_fingerprint(&before, &source(4096, 10, 0o100644));
    let changed_identity = sources_fingerprint(&before, &after);
    let changed_mode = sources_fingerprint(&before, &source(4096, 10, 0o100755));
    let changed_size = sources_fingerprint(&before, &source(8192, 10, 0o100644));
    assert_eq!(sources_fingerprint(&before, &before), identical);
    assert_ne!(changed_identity, identical);
    assert_ne!(changed_mode, identical);
    assert_ne!(changed_size, identical);
}

#[test]
fn extracts_image_and_markdown_metadata_in_diff_contents() {
    let png = diff_contents(Path::new("assets/logo.png"), b"oldpng", b"newpng").unwrap();
    let image = png.image.expect("image diff metadata");
    assert_eq!(image.before.as_ref().unwrap().format, DiffImageFormat::Png);
    assert_eq!(image.before.as_ref().unwrap().size_bytes, 6);
    assert_eq!(image.after.as_ref().unwrap().bytes.as_slice(), b"newpng");
    assert!(png.markdown_preview.is_none());

    let md = diff_contents(Path::new("README.md"), b"# Old", b"# New\n\nBody").unwrap();
    assert!(md.image.is_none());
    assert_eq!(
        md.markdown_before.as_deref().map(String::as_str),
        Some("# Old")
    );
    assert_eq!(
        md.markdown_preview.as_deref().map(String::as_str),
        Some("# New\n\nBody")
    );
}

#[test]
fn load_repo_file_content_handles_text_markdown_binary_missing_and_traversal() {
    let repo = TestRepo::new("repo-file-preview");
    std::fs::write(repo.path.join("README.md"), "# Title\n\nHello\n").unwrap();
    std::fs::write(repo.path.join("data.bin"), b"\x00\x01\x02\x03").unwrap();
    let context = repo.context();

    let txt = load_repo_file_content(&context, Path::new("tracked.txt")).unwrap();
    assert_eq!(
        txt.content,
        RepoFilePreviewContent::Text {
            text: Arc::new("one\ntwo\n".to_owned()),
            line_count: 2,
            is_markdown: false,
        }
    );

    let md = load_repo_file_content(&context, Path::new("README.md")).unwrap();
    assert_eq!(
        md.content,
        RepoFilePreviewContent::Text {
            text: Arc::new("# Title\n\nHello\n".to_owned()),
            line_count: 3,
            is_markdown: true,
        }
    );

    let bin = load_repo_file_content(&context, Path::new("data.bin")).unwrap();
    assert_eq!(
        bin.content,
        RepoFilePreviewContent::Binary { size_bytes: 4 }
    );

    let missing = load_repo_file_content(&context, Path::new("does-not-exist.txt")).unwrap();
    assert_eq!(missing.content, RepoFilePreviewContent::Missing);

    let escaped = load_repo_file_content(&context, Path::new("../outside.txt"));
    assert!(escaped.is_err(), "parent traversal must be rejected");
}

#[test]
fn load_submodule_conflict_diff_returns_submodule_diff_and_skips_text_conflicts() {
    let repo = TestRepo::new("submodule-conflict");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let module_dir = std::env::temp_dir().join(format!(
        "githunk-diff-submod-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir(&module_dir).unwrap();
    let cli = repo.cli.clone();
    cli.run(&module_dir, &["init", "-q", "-b", "main"]).unwrap();
    cli.run(&module_dir, &["config", "user.name", "GitHunk Tests"])
        .unwrap();
    cli.run(
        &module_dir,
        &["config", "user.email", "githunk@example.invalid"],
    )
    .unwrap();
    std::fs::write(module_dir.join("lib.txt"), "base\n").unwrap();
    cli.run(&module_dir, &["add", "."]).unwrap();
    cli.run(&module_dir, &["commit", "-qm", "base"]).unwrap();

    let module_str = module_dir.to_string_lossy().into_owned();
    repo.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        &module_str,
        "vendor/lib",
    ]);
    repo.git(&["commit", "-qm", "add submodule"]);

    let sub_work = repo.path.join("vendor/lib");
    let commit_in_sub = |content: &str, msg: &str| -> String {
        std::fs::write(sub_work.join("lib.txt"), content).unwrap();
        cli.run(&sub_work, &["add", "lib.txt"]).unwrap();
        cli.run(
            &sub_work,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "commit",
                "-qm",
                msg,
            ],
        )
        .unwrap();
        let out = cli.output(&sub_work, &["rev-parse", "HEAD"], None).unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };

    // Create diverging submodule + text commits on `side` and `main`.
    repo.git(&["checkout", "-qb", "side"]);
    let theirs_oid = commit_in_sub("theirs\n", "theirs sub");
    std::fs::write(repo.path.join("tracked.txt"), "theirs text\n").unwrap();
    repo.git(&["add", "vendor/lib", "tracked.txt"]);
    repo.git(&["commit", "-qm", "side commit"]);

    repo.git(&["checkout", "-q", "main"]);
    repo.git(&["submodule", "update", "--force"]);
    let ours_oid = commit_in_sub("ours\n", "ours sub");
    std::fs::write(repo.path.join("tracked.txt"), "ours text\n").unwrap();
    repo.git(&["add", "vendor/lib", "tracked.txt"]);
    repo.git(&["commit", "-qm", "main commit"]);

    let merge_result = cli.run(&repo.path, &["merge", "side"]);
    assert!(merge_result.is_err(), "merge should fail with conflicts");

    let context = repo.context();
    let sub_diff = load_submodule_conflict_diff(&context, Path::new("vendor/lib"))
        .expect("submodule conflict diff should not error")
        .expect("conflicted submodule should produce SubmoduleDiff");
    assert_eq!(
        sub_diff.submodule,
        Some(SubmoduleDiff {
            before_oid: Some(ours_oid),
            after_oid: Some(theirs_oid),
            dirty: false,
        })
    );

    let text_diff = load_submodule_conflict_diff(&context, Path::new("tracked.txt"))
        .expect("text conflict check should not error");
    assert!(
        text_diff.is_none(),
        "regular text conflict should return None from load_submodule_conflict_diff"
    );

    let _ = std::fs::remove_dir_all(&module_dir);
}

#[test]
fn pairs_staged_rename_with_modification_in_status_and_diff() {
    let repo = TestRepo::new("staged-rename-modify");
    let original = (1..=10).map(|i| format!("line {i}\n")).collect::<String>();
    std::fs::write(repo.path.join("original.txt"), &original).unwrap();
    repo.git(&["add", "original.txt"]);
    repo.git(&["commit", "-qm", "add original"]);

    repo.git(&["mv", "original.txt", "moved.txt"]);
    let modified = original.replace("line 5\n", "line 5 edited\n");
    std::fs::write(repo.path.join("moved.txt"), &modified).unwrap();
    repo.git(&["add", "moved.txt"]);

    let git_repo = gix::open(&repo.path).unwrap();
    let changes = crate::status::list_changes(&git_repo).unwrap();
    let moved = changes
        .iter()
        .find(|c| c.path == Path::new("moved.txt"))
        .expect("staged rename+modify must be paired under new path");
    assert_eq!(moved.old_path.as_deref(), Some(Path::new("original.txt")));
    assert_eq!(moved.staged, Some(ChangeKind::Modified));
    assert!(
        !changes.iter().any(|c| c.path == Path::new("original.txt")),
        "old path must not remain as a separate deleted entry"
    );

    let diff = load_staged_file_diff(&repo.context(), moved).unwrap();
    assert_eq!(diff.old_path, Some(PathBuf::from("original.txt")));
    assert_eq!(diff.added, 1);
    assert_eq!(diff.removed, 1);
    assert!(diff.patch.contains("-line 5"));
    assert!(diff.patch.contains("+line 5 edited"));
}

#[test]
fn reads_staged_and_unstaged_diffs_on_detached_head() {
    let repo = TestRepo::new("detached-head-diff");
    let head_oid = String::from_utf8(
        Command::new("git")
            .current_dir(&repo.path)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    repo.git(&["checkout", "--quiet", "--detach", head_oid.trim()]);

    // Stage one edit, then make another unstaged edit on detached HEAD.
    std::fs::write(repo.path.join("tracked.txt"), "staged on detached\n").unwrap();
    repo.git(&["add", "tracked.txt"]);
    std::fs::write(repo.path.join("tracked.txt"), "unstaged on detached\n").unwrap();

    let git_repo = gix::open(&repo.path).unwrap();
    let changes = crate::status::list_changes(&git_repo).unwrap();
    let tracked = changes
        .iter()
        .find(|c| c.path == Path::new("tracked.txt"))
        .expect("tracked.txt change on detached HEAD");
    assert_eq!(tracked.staged, Some(ChangeKind::Modified));
    assert_eq!(tracked.unstaged, Some(ChangeKind::Modified));

    let ctx = repo.context();
    let staged_diff = load_staged_file_diff(&ctx, tracked).unwrap();
    assert!(staged_diff.patch.contains("-one"));
    assert!(staged_diff.patch.contains("+staged on detached"));

    let unstaged_diff = load_file_diff(&ctx, tracked).unwrap();
    assert!(unstaged_diff.patch.contains("-staged on detached"));
    assert!(unstaged_diff.patch.contains("+unstaged on detached"));

    let preview = load_repo_file_content(&ctx, Path::new("tracked.txt")).unwrap();
    assert!(matches!(
        preview.content,
        RepoFilePreviewContent::Text { ref text, .. } if text.as_str() == "unstaged on detached\n"
    ));
}

#[test]
fn file_diff_is_equivalent_to_detects_identical_and_changed_diffs() {
    let first = diff_contents(Path::new("a.rs"), b"one\n", b"two\n").unwrap();
    let identical = diff_contents(Path::new("a.rs"), b"one\n", b"two\n").unwrap();
    let changed_content = diff_contents(Path::new("a.rs"), b"one\n", b"three\n").unwrap();
    let changed_path = diff_contents(Path::new("b.rs"), b"one\n", b"two\n").unwrap();

    assert!(first.is_equivalent_to(&identical));
    assert!(!first.is_equivalent_to(&changed_content));
    assert!(!first.is_equivalent_to(&changed_path));

    let mut with_conflict = first.clone();
    with_conflict.conflict_stages = Some(ConflictStages {
        base: Some(Arc::new("base".to_owned())),
        current: Some(Arc::new("ours".to_owned())),
        incoming: Some(Arc::new("theirs".to_owned())),
        working: Arc::new("working".to_owned()),
    });
    assert!(!first.is_equivalent_to(&with_conflict));
}
