use super::*;
use crate::context::RepoContextExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_REPO: AtomicUsize = AtomicUsize::new(0);

struct TestRepo(PathBuf);

impl TestRepo {
    fn new(with_head: bool) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The counter keeps concurrently starting tests off the same
        // directory even when the clock resolution is coarse.
        let counter = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "githunk-operations-{}-{nonce}-{counter}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        let cli = GitCli::default();
        cli.run(&path, &["init", "-q", "-b", "main"]).unwrap();
        cli.run(&path, &["config", "user.name", "GitHunk Test"])
            .unwrap();
        cli.run(&path, &["config", "user.email", "test@example.com"])
            .unwrap();
        cli.run(&path, &["config", "commit.gpgsign", "false"])
            .unwrap();
        cli.run(&path, &["config", "core.autocrlf", "false"])
            .unwrap();
        if with_head {
            std::fs::write(path.join("tracked.txt"), "original\n").unwrap();
            cli.run(&path, &["add", "."]).unwrap();
            cli.run(&path, &["commit", "-qm", "initial"]).unwrap();
        }
        Self(path)
    }
}

impl Drop for TestRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn stages_paths_with_spaces_and_leading_dashes() {
    let repo = TestRepo::new(false);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let path = PathBuf::from("-leading and space.txt");
    std::fs::write(repo.0.join(&path), "content\n").unwrap();

    stage_file(&cli, &context, &path).unwrap();
    let staged = cli
        .output(&repo.0, &["diff", "--cached", "--name-only", "-z"], None)
        .unwrap();
    assert_eq!(staged.stdout, b"-leading and space.txt\0");
}

fn staged_paths(cli: &GitCli, repo: &TestRepo) -> Vec<Vec<u8>> {
    let output = cli.output(&repo.0, &["ls-files", "-z"], None).unwrap();
    output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

#[test]
fn treats_pathspec_metacharacters_literally_when_staging_and_unstaging() {
    for with_head in [false, true] {
        let repo = TestRepo::new(with_head);
        let cli = GitCli::default();
        let context = RepoContext::open(&repo.0).unwrap();
        let literal = PathBuf::from("[literal].txt");
        let other = PathBuf::from("other.txt");
        std::fs::write(repo.0.join(&literal), "literal\n").unwrap();
        std::fs::write(repo.0.join(&other), "other\n").unwrap();

        stage_file(&cli, &context, &literal).unwrap();
        stage_file(&cli, &context, &other).unwrap();
        let staged = staged_paths(&cli, &repo);
        assert!(staged.contains(&literal.as_os_str().as_encoded_bytes().to_vec()));
        assert!(staged.contains(&other.as_os_str().as_encoded_bytes().to_vec()));

        unstage_file(&cli, &context, &literal).unwrap();
        let staged = staged_paths(&cli, &repo);
        assert!(!staged.contains(&literal.as_os_str().as_encoded_bytes().to_vec()));
        assert!(staged.contains(&other.as_os_str().as_encoded_bytes().to_vec()));
        assert_eq!(
            std::fs::read_to_string(repo.0.join(&literal)).unwrap(),
            "literal\n"
        );
    }
}

#[cfg(unix)]
#[test]
fn preserves_non_utf8_paths_when_staging_and_unstaging() {
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    for with_head in [false, true] {
        let repo = TestRepo::new(with_head);
        let cli = GitCli::default();
        let context = RepoContext::open(&repo.0).unwrap();
        let path_bytes = b"non-utf8-\xff.txt".to_vec();
        let path = PathBuf::from(OsString::from_vec(path_bytes.clone()));
        let blob = cli
            .output(
                &repo.0,
                &["hash-object", "-w", "--stdin"],
                Some(b"content\n"),
            )
            .unwrap();
        let oid = String::from_utf8(blob.stdout).unwrap();
        let oid = oid.trim();
        let mut cache_info = format!("100644,{oid},").into_bytes();
        cache_info.extend_from_slice(&path_bytes);
        cli.run(
            &repo.0,
            &[
                OsStr::new("update-index"),
                OsStr::new("--add"),
                OsStr::new("--cacheinfo"),
                OsStr::from_bytes(&cache_info),
            ],
        )
        .unwrap();
        if with_head {
            cli.run(&repo.0, &["commit", "-qm", "non-UTF-8 path"])
                .unwrap();
        }
        assert!(staged_paths(&cli, &repo).contains(&path_bytes));

        if with_head {
            stage_file(&cli, &context, &path).unwrap();
            let staged = cli
                .output(&repo.0, &["diff", "--cached", "--name-only", "-z"], None)
                .unwrap();
            assert_eq!(staged.stdout, [path_bytes.as_slice(), b"\0"].concat());
        }

        unstage_file(&cli, &context, &path).unwrap();
        let staged = cli
            .output(&repo.0, &["diff", "--cached", "--name-only", "-z"], None)
            .unwrap();
        assert!(staged.stdout.is_empty());
        assert_eq!(staged_paths(&cli, &repo).contains(&path_bytes), with_head);
    }
}

#[test]
fn unstages_with_or_without_head_and_preserves_worktree_content() {
    for with_head in [false, true] {
        let repo = TestRepo::new(with_head);
        let cli = GitCli::default();
        let context = RepoContext::open(&repo.0).unwrap();
        let path = PathBuf::from("tracked.txt");
        std::fs::write(repo.0.join(&path), "changed\n").unwrap();
        stage_file(&cli, &context, &path).unwrap();

        unstage_file(&cli, &context, &path).unwrap();
        let staged = cli
            .output(&repo.0, &["diff", "--cached", "--name-only", "-z"], None)
            .unwrap();
        assert!(staged.stdout.is_empty());
        assert_eq!(
            std::fs::read_to_string(repo.0.join(&path)).unwrap(),
            "changed\n"
        );
    }
}

#[test]
fn stages_deletions() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let path = PathBuf::from("tracked.txt");
    std::fs::remove_file(repo.0.join(&path)).unwrap();

    stage_file(&cli, &context, &path).unwrap();
    let staged = cli
        .output(&repo.0, &["diff", "--cached", "--name-status"], None)
        .unwrap();
    assert_eq!(
        String::from_utf8(staged.stdout).unwrap().trim(),
        "D\ttracked.txt"
    );
}

#[test]
fn commits_the_supplied_message() {
    let repo = TestRepo::new(false);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    std::fs::write(repo.0.join("new.txt"), "new\n").unwrap();
    stage_file(&cli, &context, Path::new("new.txt")).unwrap();

    commit(&cli, &context, "Add new file", false, false).unwrap();
    let subject = cli
        .output(&repo.0, &["log", "-1", "--format=%s"], None)
        .unwrap();
    assert_eq!(
        String::from_utf8(subject.stdout).unwrap().trim(),
        "Add new file"
    );
}

#[cfg(unix)]
#[test]
fn no_verify_bypasses_a_failing_commit_hook() {
    use std::os::unix::fs::PermissionsExt;

    let repo = TestRepo::new(false);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    std::fs::write(repo.0.join("new.txt"), "new\n").unwrap();
    stage_file(&cli, &context, Path::new("new.txt")).unwrap();
    let hook = repo.0.join(".git/hooks/pre-commit");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert!(matches!(
        commit(&cli, &context, "Blocked", false, false),
        Err(CliError::Failed { .. })
    ));
    commit(&cli, &context, "Allowed", true, false).unwrap();
    let subject = cli
        .output(&repo.0, &["log", "-1", "--format=%s"], None)
        .unwrap();
    assert_eq!(String::from_utf8(subject.stdout).unwrap().trim(), "Allowed");
}

#[test]
fn commit_arguments_combine_amend_and_no_verify() {
    assert_eq!(
        commit_args("message", false, false),
        ["commit", "-m", "message"]
    );
    assert_eq!(
        commit_args("message", true, false),
        ["commit", "--no-verify", "-m", "message"]
    );
    assert_eq!(
        commit_args("message", false, true),
        ["commit", "--amend", "-m", "message"]
    );
    assert_eq!(
        commit_args("message", true, true),
        ["commit", "--amend", "--no-verify", "-m", "message"]
    );
}

#[test]
fn amend_updates_head_message_without_staged_changes() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    std::fs::write(repo.0.join("second.txt"), "second\n").unwrap();
    stage_file(&cli, &context, Path::new("second.txt")).unwrap();
    cli.run(&repo.0, &["commit", "-qm", "second"]).unwrap();
    let before = cli.output(&repo.0, &["rev-parse", "HEAD^"], None).unwrap();

    commit(&cli, &context, "updated message", false, true).unwrap();

    let after = cli.output(&repo.0, &["rev-parse", "HEAD^"], None).unwrap();
    let subject = cli
        .output(&repo.0, &["log", "-1", "--format=%s"], None)
        .unwrap();
    assert_eq!(before.stdout, after.stdout);
    assert_eq!(
        String::from_utf8(subject.stdout).unwrap().trim(),
        "updated message"
    );
}

#[cfg(unix)]
#[test]
fn amend_respects_no_verify_with_a_failing_commit_hook() {
    use std::os::unix::fs::PermissionsExt;

    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let hook = repo.0.join(".git/hooks/pre-commit");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert!(matches!(
        commit(&cli, &context, "blocked amend", false, true),
        Err(CliError::Failed { .. })
    ));
    commit(&cli, &context, "allowed amend", true, true).unwrap();
    let subject = cli
        .output(&repo.0, &["log", "-1", "--format=%s"], None)
        .unwrap();
    assert_eq!(
        String::from_utf8(subject.stdout).unwrap().trim(),
        "allowed amend"
    );
}

#[test]
fn head_commit_message_returns_the_full_message_and_none_for_an_unborn_head() {
    let repo = TestRepo::new(false);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    assert_eq!(head_commit_message(&cli, &context).unwrap(), None);

    std::fs::write(repo.0.join("new.txt"), "new\n").unwrap();
    stage_file(&cli, &context, Path::new("new.txt")).unwrap();
    cli.run(&repo.0, &["commit", "-qm", "subject", "-m", "body line"])
        .unwrap();

    assert_eq!(
        head_commit_message(&cli, &context).unwrap().as_deref(),
        Some("subject\n\nbody line")
    );
}

#[test]
fn load_commit_template_reads_configured_file_and_strips_comments() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    assert_eq!(load_commit_template(&cli, &context).unwrap(), None);

    let tpl_path = repo.0.join(".gitmessage");
    std::fs::write(
        &tpl_path,
        "# Leading comment\nfeat(scope): summary\n\n# Body hint\nWhy this change:\n",
    )
    .unwrap();
    cli.run(
        &repo.0,
        &["config", "commit.template", tpl_path.to_str().unwrap()],
    )
    .unwrap();

    assert_eq!(
        load_commit_template(&cli, &context).unwrap().as_deref(),
        Some("feat(scope): summary\n\nWhy this change:")
    );
}

fn head(repo: &TestRepo, cli: &GitCli) -> String {
    String::from_utf8(
        cli.output(&repo.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned()
}

fn append_commit(repo: &TestRepo, cli: &GitCli, name: &str, content: &str) -> String {
    std::fs::write(repo.0.join(name), content).unwrap();
    cli.run(&repo.0, &["add", "--", name]).unwrap();
    cli.run(&repo.0, &["commit", "-qm", "second"]).unwrap();
    head(repo, cli)
}

#[test]
fn checks_out_a_historical_commit_in_detached_head_state() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let initial = head(&repo, &cli);
    append_commit(&repo, &cli, "second.txt", "second\n");

    checkout_commit(&cli, &context, &initial).unwrap();

    assert_eq!(head(&repo, &cli), initial);
    assert!(
        !cli.output_unchecked(&repo.0, &["symbolic-ref", "HEAD"], None)
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn creates_a_branch_at_the_requested_commit_without_switching() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let initial = head(&repo, &cli);
    let second = append_commit(&repo, &cli, "second.txt", "second\n");

    create_branch(&cli, &context, "feature/history", &initial).unwrap();

    let branch = String::from_utf8(
        cli.output(&repo.0, &["rev-parse", "refs/heads/feature/history"], None)
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert_eq!(branch.trim(), initial);
    assert_eq!(head(&repo, &cli), second);
    assert!(create_branch(&cli, &context, "bad..name", &initial).is_err());
}

#[test]
fn deletes_a_branch_by_name() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let head_before = head(&repo, &cli);
    cli.run(&repo.0, &["branch", "feature/remove"])
        .expect("create branch to delete");

    delete_branch(&cli, &context, "feature/remove").unwrap();

    let listed = cli
        .output(&repo.0, &["branch", "--list", "feature/remove"], None)
        .unwrap();
    assert!(listed.stdout.is_empty(), "the branch is gone");
    assert_eq!(head(&repo, &cli), head_before, "deleting stays put");
}

#[test]
fn creates_lightweight_and_annotated_tags_at_the_requested_commit() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let initial = head(&repo, &cli);
    append_commit(&repo, &cli, "second.txt", "second\n");

    create_tag(&cli, &context, "v1", &initial, None).unwrap();
    create_tag(
        &cli,
        &context,
        "v1-annotated",
        &initial,
        Some("Release one"),
    )
    .unwrap();

    for (name, expected_type) in [("v1", "commit"), ("v1-annotated", "tag")] {
        let object_type = String::from_utf8(
            cli.output(
                &repo.0,
                &["cat-file", "-t", &format!("refs/tags/{name}")],
                None,
            )
            .unwrap()
            .stdout,
        )
        .unwrap();
        assert_eq!(object_type.trim(), expected_type);
    }
    let tagged_commit = String::from_utf8(
        cli.output(
            &repo.0,
            &["rev-parse", "refs/tags/v1-annotated^{commit}"],
            None,
        )
        .unwrap()
        .stdout,
    )
    .unwrap();
    assert_eq!(tagged_commit.trim(), initial);
    assert!(create_tag(&cli, &context, "bad..tag", &initial, None).is_err());
}

#[test]
fn resets_the_branch_and_worktree_according_to_the_selected_mode() {
    for mode in [ResetMode::Soft, ResetMode::Mixed, ResetMode::Hard] {
        let repo = TestRepo::new(true);
        let cli = GitCli::default();
        let context = RepoContext::open(&repo.0).unwrap();
        let initial = head(&repo, &cli);
        append_commit(&repo, &cli, "tracked.txt", "second\n");

        reset_commit(&cli, &context, &initial, mode).unwrap();

        assert_eq!(head(&repo, &cli), initial);
        let expected_content = if mode == ResetMode::Hard {
            "original\n"
        } else {
            "second\n"
        };
        assert_eq!(
            std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
            expected_content
        );
        let staged = cli
            .output(&repo.0, &["diff", "--cached", "--name-only"], None)
            .unwrap();
        assert_eq!(
            staged.stdout.is_empty(),
            matches!(mode, ResetMode::Mixed | ResetMode::Hard)
        );
    }
}

#[test]
fn cherry_picks_and_reverts_a_commit_without_opening_an_editor() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let initial = head(&repo, &cli);
    let second = append_commit(&repo, &cli, "tracked.txt", "second\n");
    checkout_commit(&cli, &context, &initial).unwrap();

    cherry_pick_commit(&cli, &context, &second).unwrap();

    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "second\n"
    );
    let picked = head(&repo, &cli);
    revert_commit(&cli, &context, &picked).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "original\n"
    );
    let subject = String::from_utf8(
        cli.output(&repo.0, &["log", "-1", "--format=%s"], None)
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert!(subject.trim().starts_with("Revert \""));
}

/// Adds a bare repository next to `repo` and returns its path together with
/// the working directory it should be removed from when the test ends.
fn add_bare_remote(repo: &TestRepo, name: &str) -> PathBuf {
    let path = repo.0.with_file_name(format!(
        "{}-{name}.git",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    let cli = GitCli::default();
    cli.run(
        &repo.0,
        &["init", "-q", "--bare", "-b", "main", path.to_str().unwrap()],
    )
    .unwrap();
    cli.run(
        &repo.0,
        &["remote", "add", "origin", path.to_str().unwrap()],
    )
    .unwrap();
    path
}

#[test]
fn switches_to_an_existing_branch() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    create_branch(&cli, &context, "feature/switch", &head(&repo, &cli)).unwrap();

    checkout_branch(&cli, &context, "feature/switch").unwrap();

    let current = cli
        .output(&repo.0, &["rev-parse", "--abbrev-ref", "HEAD"], None)
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&current.stdout).trim(),
        "feature/switch"
    );
}

#[test]
fn pushes_and_pulls_the_checked_out_branch() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let remote = add_bare_remote(&repo, "push-pull");
    cli.run(&repo.0, &["push", "origin", "main"]).unwrap();
    set_upstream(&cli, &context(&repo), "origin/main", "main").unwrap();

    let second = append_commit(&repo, &cli, "tracked.txt", "second\n");
    push(&cli, &context(&repo)).unwrap();
    let published = cli
        .output(&remote, &["rev-parse", "refs/heads/main"], None)
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&published.stdout).trim(), second);

    // A commit made in another clone is what `pull` has to bring back.
    let clone = repo.0.with_file_name(format!(
        "{}-clone",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &repo.0,
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(&clone, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&clone, &["config", "user.email", "test@example.com"])
        .unwrap();
    std::fs::write(clone.join("remote.txt"), "from elsewhere\n").unwrap();
    cli.run(&clone, &["add", "remote.txt"]).unwrap();
    cli.run(&clone, &["commit", "-qm", "remote commit"])
        .unwrap();
    cli.run(&clone, &["push", "origin", "main"]).unwrap();

    pull(&cli, &context(&repo)).unwrap();

    assert!(repo.0.join("remote.txt").exists());
    let _ = std::fs::remove_dir_all(&clone);
    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn sets_the_tracking_branch() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let remote = add_bare_remote(&repo, "upstream");
    cli.run(&repo.0, &["push", "origin", "main"]).unwrap();

    set_upstream(&cli, &context(&repo), "origin/main", "main").unwrap();

    let upstream = cli
        .output(
            &repo.0,
            &["rev-parse", "--abbrev-ref", "main@{upstream}"],
            None,
        )
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&upstream.stdout).trim(),
        "origin/main"
    );
    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn renames_a_branch_and_rejects_an_invalid_name() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    create_branch(&cli, &context, "feature/old", &head(&repo, &cli)).unwrap();

    rename_branch(&cli, &context, "feature/old", "feature/new").unwrap();

    assert!(!branch_exists(&cli, &repo, "feature/old"));
    assert!(branch_exists(&cli, &repo, "feature/new"));
    assert!(rename_branch(&cli, &context, "feature/new", "bad..name").is_err());
}

#[test]
fn deletes_a_branch_on_the_remote() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let remote = add_bare_remote(&repo, "delete");
    cli.run(&repo.0, &["push", "origin", "main"]).unwrap();
    create_branch(&cli, &context, "gone", &head(&repo, &cli)).unwrap();
    cli.run(&repo.0, &["push", "origin", "gone"]).unwrap();

    delete_remote_branch(&cli, &context, "origin", "gone").unwrap();

    let heads = cli
        .output(&remote, &["for-each-ref", "refs/heads"], None)
        .unwrap();
    assert!(!String::from_utf8_lossy(&heads.stdout).contains("gone"));
    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn deletes_a_tag_on_the_remote() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let remote = add_bare_remote(&repo, "delete-tag");
    let target = head(&repo, &cli);
    create_tag(&cli, &context, "v1.2.3", &target, None).unwrap();
    cli.run(&repo.0, &["push", "origin", "refs/tags/v1.2.3"])
        .unwrap();

    delete_remote_tag(&cli, &context, "origin", "v1.2.3").unwrap();

    let tags = cli
        .output(&remote, &["for-each-ref", "refs/tags"], None)
        .unwrap();
    assert!(!String::from_utf8_lossy(&tags.stdout).contains("v1.2.3"));
    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn pushes_annotates_and_rebases_onto_a_tag() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let remote = add_bare_remote(&repo, "push-annotate-tag");
    let first = head(&repo, &cli);

    create_tag(&cli, &context, "v0.1.0", &first, None).unwrap();
    assert_eq!(tag_annotation(&cli, &context, "v0.1.0").unwrap(), None);

    push_tag(&cli, &context, "origin", "v0.1.0").unwrap();
    let remote_tags = cli
        .output(&remote, &["for-each-ref", "refs/tags"], None)
        .unwrap();
    assert!(String::from_utf8_lossy(&remote_tags.stdout).contains("v0.1.0"));

    annotate_tag(&cli, &context, "v0.1.0", "First beta release").unwrap();
    assert_eq!(
        tag_annotation(&cli, &context, "v0.1.0").unwrap().as_deref(),
        Some("First beta release")
    );
    let tagged_commit = String::from_utf8(
        cli.output(&repo.0, &["rev-parse", "refs/tags/v0.1.0^{commit}"], None)
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert_eq!(tagged_commit.trim(), first);

    cli.run(&repo.0, &["switch", "-q", "-c", "feature"])
        .unwrap();
    append_commit(&repo, &cli, "feature.txt", "feature\n");
    cli.run(&repo.0, &["switch", "-q", "main"]).unwrap();
    let second = append_commit(&repo, &cli, "main2.txt", "main2\n");
    create_tag(&cli, &context, "v0.2.0", &second, None).unwrap();

    cli.run(&repo.0, &["switch", "-q", "feature"]).unwrap();
    rebase_onto(&cli, &context, "v0.2.0").unwrap();
    assert!(repo.0.join("main2.txt").exists());
    assert!(repo.0.join("feature.txt").exists());

    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn adds_a_worktree_on_a_new_branch_and_one_detached() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let start = head(&repo, &cli);
    let branched = repo.0.with_file_name(format!(
        "{}-worktree-branch",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    let detached = repo.0.with_file_name(format!(
        "{}-worktree-detached",
        repo.0.file_name().unwrap().to_string_lossy()
    ));

    add_worktree(&cli, &context, &branched, Some("wt/branch"), &start).unwrap();
    add_worktree(&cli, &context, &detached, None, &start).unwrap();

    assert!(branched.join("tracked.txt").exists());
    assert!(detached.join("tracked.txt").exists());
    assert!(branch_exists(&cli, &repo, "wt/branch"));
    let _ = std::fs::remove_dir_all(&branched);
    let _ = std::fs::remove_dir_all(&detached);
}

#[test]
fn applies_a_patch_from_stdin() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let patch = b"diff --git a/tracked.txt b/tracked.txt\n\
--- a/tracked.txt\n\
+++ b/tracked.txt\n\
@@ -1 +1 @@\n\
-original\n\
+patched\n";

    apply_patch(&cli, &context, patch).unwrap();

    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "patched\n"
    );
}

#[test]
fn adds_fetches_edits_and_removes_remotes() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = context(&repo);

    let bare_path = repo.0.with_file_name(format!(
        "{}-remote-ops.git",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    let second_bare = repo.0.with_file_name(format!(
        "{}-remote-ops-2.git",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &repo.0,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            bare_path.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(
        &repo.0,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            second_bare.to_str().unwrap(),
        ],
    )
    .unwrap();

    let bare_url = bare_path.to_str().unwrap();
    let second_url = second_bare.to_str().unwrap();

    assert!(add_remote(&cli, &context, "-bad", bare_url, None).is_err());
    assert!(add_remote(&cli, &context, "origin", "--upload-pack=bad", None).is_err());

    add_remote(&cli, &context, "origin", bare_url, Some(second_url)).unwrap();
    let snapshot = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert_eq!(snapshot.remotes.len(), 1);
    assert_eq!(snapshot.remotes[0].name, "origin");
    assert_eq!(snapshot.remotes[0].fetch_url, bare_url);
    assert_eq!(snapshot.remotes[0].push_url.as_deref(), Some(second_url));

    // Seed bare remote from repo so fetch has something to update.
    cli.run(&repo.0, &["push", bare_url, "main"]).unwrap();
    fetch_remote(&cli, &context, "origin").unwrap();
    let fetched = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert_eq!(
        fetched
            .remote_branches
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["origin/main"]
    );

    // Rename remote, update fetch URL, and clear push URL.
    edit_remote(&cli, &context, "origin", "upstream", second_url, None).unwrap();
    let edited = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert_eq!(edited.remotes.len(), 1);
    assert_eq!(edited.remotes[0].name, "upstream");
    assert_eq!(edited.remotes[0].fetch_url, second_url);
    assert_eq!(edited.remotes[0].push_url, None);
    assert_eq!(
        edited
            .remote_branches
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["upstream/main"]
    );

    remove_remote(&cli, &context, "upstream").unwrap();
    let removed = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(removed.remotes.is_empty());
    assert!(removed.remote_branches.is_empty());

    let _ = std::fs::remove_dir_all(&bare_path);
    let _ = std::fs::remove_dir_all(&second_bare);
}

#[test]
fn checkout_remote_branch_creates_tracking_local_or_switches_existing() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = context(&repo);

    let bare_path = repo.0.with_file_name(format!(
        "{}-checkout-remote.git",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &repo.0,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            bare_path.to_str().unwrap(),
        ],
    )
    .unwrap();
    let bare_url = bare_path.to_str().unwrap();
    cli.run(&repo.0, &["remote", "add", "origin", bare_url])
        .unwrap();
    cli.run(
        &repo.0,
        &["checkout", "-q", "-b", "feature/fix-dialog-tooltip"],
    )
    .unwrap();
    cli.run(
        &repo.0,
        &["push", "-q", "origin", "feature/fix-dialog-tooltip"],
    )
    .unwrap();
    cli.run(&repo.0, &["checkout", "-q", "main"]).unwrap();
    cli.run(&repo.0, &["branch", "-D", "feature/fix-dialog-tooltip"])
        .unwrap();
    fetch_remote(&cli, &context, "origin").unwrap();

    checkout_remote_branch(
        &cli,
        &context,
        "origin/feature/fix-dialog-tooltip",
        "feature/fix-dialog-tooltip",
        true,
    )
    .unwrap();
    let current = String::from_utf8_lossy(
        &cli.output(&repo.0, &["branch", "--show-current"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    assert_eq!(current, "feature/fix-dialog-tooltip");
    let snapshot = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snapshot.branch_upstreams.iter().any(|(b, u)| {
        b.as_ref() == "feature/fix-dialog-tooltip"
            && u.as_ref() == "origin/feature/fix-dialog-tooltip"
    }));

    checkout_remote_branch(&cli, &context, "origin/main", "main", false).unwrap();
    let current = String::from_utf8_lossy(
        &cli.output(&repo.0, &["branch", "--show-current"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    assert_eq!(current, "main");

    let _ = std::fs::remove_dir_all(&bare_path);
}

fn context(repo: &TestRepo) -> RepoContext {
    RepoContext::open(&repo.0).unwrap()
}

fn branch_exists(cli: &GitCli, repo: &TestRepo, branch: &str) -> bool {
    let output = cli
        .output(&repo.0, &["branch", "--list", branch], None)
        .unwrap();
    !String::from_utf8_lossy(&output.stdout).trim().is_empty()
}

#[test]
fn discard_stash_ignore_and_delete_worktree_file_operations() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = context(&repo);

    std::fs::write(repo.0.join("tracked.txt"), "v1\n").unwrap();
    cli.run(&repo.0, &["add", "tracked.txt"]).unwrap();
    cli.run(&repo.0, &["commit", "-m", "initial"]).unwrap();

    // Modify tracked file and discard it.
    std::fs::write(repo.0.join("tracked.txt"), "v2\n").unwrap();
    discard_file_changes(&cli, &context, Path::new("tracked.txt"), false).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "v1\n"
    );

    // Untracked file: stash_file and delete_worktree_file.
    std::fs::create_dir_all(repo.0.join("src/nested")).unwrap();
    std::fs::write(repo.0.join("src/nested/tmp.ts"), "export {};\n").unwrap();
    stash_file(&cli, &context, Path::new("src/nested/tmp.ts")).unwrap();
    assert!(!repo.0.join("src/nested/tmp.ts").exists());

    // Ignore patterns helper and .gitignore append.
    let (exact, ext, dir) = ignore_patterns_for_path(Path::new("src/nested/tmp.ts"));
    assert_eq!(exact, "src/nested/tmp.ts");
    assert_eq!(ext.as_deref(), Some("*.ts"));
    assert_eq!(dir.as_deref(), Some("src/nested/"));
    ignore_pattern(&context, "*.ts").unwrap();
    ignore_pattern(&context, "*.ts").unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join(".gitignore")).unwrap(),
        "*.ts\n"
    );

    // Discard all changes.
    std::fs::write(repo.0.join("tracked.txt"), "dirty\n").unwrap();
    discard_all_changes(&cli, &context).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "v1\n"
    );
    assert!(!repo.0.join(".gitignore").exists());

    // Delete file directly.
    std::fs::write(repo.0.join("extra.txt"), "bye\n").unwrap();
    delete_worktree_file(&context, Path::new("extra.txt")).unwrap();
    assert!(!repo.0.join("extra.txt").exists());
}

#[test]
fn rejects_unsafe_paths_gitignore_injection_and_remote_helper_urls() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = context(&repo);

    let outside_file = repo.0.with_file_name(format!(
        "{}-outside.txt",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    std::fs::write(&outside_file, "keep me").unwrap();
    assert!(delete_worktree_file(&context, Path::new("../outside.txt")).is_err());
    assert!(delete_worktree_file(&context, &outside_file).is_err());
    assert!(delete_worktree_file(&context, Path::new(".git/config")).is_err());
    assert!(discard_file_changes(&cli, &context, Path::new("../outside.txt"), true).is_err());
    assert!(outside_file.exists());
    assert!(repo.0.join(".git/config").exists());

    assert!(ignore_pattern(&context, "*.log\n!*").is_err());
    assert!(ignore_pattern(&context, "*.log\r!*").is_err());
    assert!(ignore_pattern(&context, "*.log\0").is_err());

    assert!(add_remote(&cli, &context, "evil", "ext::sh -c touch /tmp/pwned%", None).is_err());
    assert!(add_remote(&cli, &context, "evil", "EXT::id", None).is_err());
    assert!(add_remote(&cli, &context, "evil", "fd::1,2", None).is_err());
    assert!(
        add_remote(
            &cli,
            &context,
            "evil",
            "https://example.com/repo.git\n",
            None
        )
        .is_err()
    );

    assert!(reset_commit(&cli, &context, "--hard", ResetMode::Soft).is_err());
    assert!(rename_branch(&cli, &context, "-D", "main").is_err());

    let _ = std::fs::remove_file(&outside_file);
}

#[cfg(unix)]
#[test]
fn rejects_gitignore_symlink_and_repo_preview_symlink_escape() {
    use std::os::unix::fs::symlink;

    let repo = TestRepo::new(true);
    let context = context(&repo);
    let outside = repo.0.with_file_name(format!(
        "{}-outside-secret.txt",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    std::fs::write(&outside, "secret").unwrap();

    symlink(&outside, repo.0.join(".gitignore")).unwrap();
    assert!(ignore_pattern(&context, "*.tmp").is_err());
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "secret");

    let outside_dir = repo.0.with_file_name(format!(
        "{}-outside-dir",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::write(outside_dir.join("leak.txt"), "top secret").unwrap();
    symlink(&outside_dir, repo.0.join("linked_dir")).unwrap();
    assert!(crate::load_repo_file_preview(&context, Path::new("linked_dir/leak.txt")).is_err());
    assert!(crate::load_repo_file_preview(&context, Path::new("../outside-secret.txt")).is_err());

    let _ = std::fs::remove_file(&outside);
    let _ = std::fs::remove_dir_all(&outside_dir);
}

#[test]
fn checkout_branch_and_commit_recurse_into_submodules() {
    let parent = TestRepo::new(true);
    let sub_origin = TestRepo::new(true);
    let cli = GitCli::default();

    // Add sub_origin as a submodule on main.
    let sub_url = sub_origin.0.to_str().unwrap();
    cli.run(
        &parent.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub_url,
            "vendor/lib",
        ],
    )
    .unwrap();
    cli.run(
        &parent.0.join("vendor/lib"),
        &["config", "core.autocrlf", "false"],
    )
    .unwrap();
    cli.run(
        &parent.0.join("vendor/lib"),
        &["config", "commit.gpgsign", "false"],
    )
    .unwrap();
    cli.run(&parent.0, &["commit", "-qm", "add submodule"])
        .unwrap();
    let main_commit = head(&parent, &cli);
    let sub_v1 = String::from_utf8(
        cli.output(&parent.0.join("vendor/lib"), &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    // Create a feature branch where the submodule advances to a second commit.
    cli.run(&parent.0, &["switch", "-c", "feature/sub"])
        .unwrap();
    std::fs::write(parent.0.join("vendor/lib/tracked.txt"), "v2\n").unwrap();
    cli.run(&parent.0.join("vendor/lib"), &["add", "tracked.txt"])
        .unwrap();
    cli.run(
        &parent.0.join("vendor/lib"),
        &[
            "-c",
            "user.name=GitHunk Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "sub v2",
        ],
    )
    .unwrap();
    let sub_v2 = String::from_utf8(
        cli.output(&parent.0.join("vendor/lib"), &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    assert_ne!(sub_v1, sub_v2);
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "bump submodule"])
        .unwrap();

    let ctx = context(&parent);
    let sub_head = || {
        String::from_utf8(
            cli.output(&parent.0.join("vendor/lib"), &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned()
    };

    // Switching back to main must also move the submodule back to sub_v1.
    checkout_branch(&cli, &ctx, "main").unwrap();
    assert_eq!(sub_head(), sub_v1);
    assert_eq!(
        std::fs::read_to_string(parent.0.join("vendor/lib/tracked.txt")).unwrap(),
        "original\n"
    );

    // Switching back to feature/sub must move the submodule to sub_v2.
    checkout_branch(&cli, &ctx, "feature/sub").unwrap();
    assert_eq!(sub_head(), sub_v2);
    assert_eq!(
        std::fs::read_to_string(parent.0.join("vendor/lib/tracked.txt")).unwrap(),
        "v2\n"
    );

    // Detaching at main_commit must also move the submodule to sub_v1.
    checkout_commit(&cli, &ctx, &main_commit).unwrap();
    assert_eq!(sub_head(), sub_v1);
}

#[test]
fn pull_updates_initialized_submodule_without_leaving_wip() {
    let cli = GitCli::default();
    let seed = TestRepo::new(true);
    let sub_seed = TestRepo::new(true);

    // Create a bare remote for the submodule so `git submodule update` can fetch new commits.
    let sub_bare = sub_seed.0.with_file_name(format!(
        "{}-sub.git",
        sub_seed.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &sub_seed.0,
        &[
            "clone",
            "--bare",
            sub_seed.0.to_str().unwrap(),
            sub_bare.to_str().unwrap(),
        ],
    )
    .unwrap();

    // Add the submodule to seed repo and push seed to a bare parent remote.
    cli.run(
        &seed.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub_bare.to_str().unwrap(),
            "vendor/lib",
        ],
    )
    .unwrap();
    cli.run(&seed.0, &["commit", "-qm", "add submodule"])
        .unwrap();
    let parent_bare = add_bare_remote(&seed, "pull-sub-parent");
    cli.run(&seed.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();

    // Clone a local working copy with initialized submodule.
    let local_dir = seed.0.with_file_name(format!(
        "{}-local-copy",
        seed.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &seed.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "clone",
            "--recurse-submodules",
            parent_bare.to_str().unwrap(),
            local_dir.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(&local_dir, &["config", "protocol.file.allow", "always"])
        .unwrap();

    // Advance the submodule in seed, push submodule, bump gitlink in seed, and push parent.
    let sub_dir = seed.0.join("vendor/lib");
    std::fs::write(sub_dir.join("tracked.txt"), "v2 from remote\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(
        &sub_dir,
        &[
            "-c",
            "user.name=GitHunk Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "sub v2",
        ],
    )
    .unwrap();
    let sub_v2 = String::from_utf8(
        cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    cli.run(&sub_dir, &["push", "-q", "origin", "HEAD"])
        .unwrap();
    cli.run(&seed.0, &["add", "vendor/lib"]).unwrap();
    cli.run(
        &seed.0,
        &[
            "-c",
            "user.name=GitHunk Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "bump submodule",
        ],
    )
    .unwrap();
    cli.run(&seed.0, &["push", "-q", "origin", "main"]).unwrap();

    // Pull in local_dir: submodule must advance to sub_v2 and leave zero WIP changes.
    let local_ctx = RepoContext::open(&local_dir).unwrap();
    pull(&cli, &local_ctx).unwrap();

    let local_sub_head = String::from_utf8(
        cli.output(&local_dir.join("vendor/lib"), &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    assert_eq!(local_sub_head, sub_v2);

    let snap = crate::load_snapshot(&local_dir, &cli).unwrap();
    assert!(
        snap.changes.is_empty(),
        "pull must update initialized submodule so no WIP change remains: {:?}",
        snap.changes
    );

    let _ = std::fs::remove_dir_all(&sub_bare);
    let _ = std::fs::remove_dir_all(&parent_bare);
    let _ = std::fs::remove_dir_all(&local_dir);
}

#[test]
fn discard_submodule_changes_resets_dirty_files_and_pointer() {
    let parent = TestRepo::new(true);
    let sub_origin = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&parent);

    cli.run(
        &parent.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub_origin.0.to_str().unwrap(),
            "vendor/lib",
        ],
    )
    .unwrap();
    cli.run(&parent.0, &["commit", "-qm", "add submodule"])
        .unwrap();

    let sub_dir = parent.0.join("vendor/lib");
    let expected_head = String::from_utf8(
        cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    // Dirty the submodule working tree, add an untracked file, and commit inside submodule so pointer moves.
    std::fs::write(sub_dir.join("tracked.txt"), "dirty\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(
        &sub_dir,
        &[
            "-c",
            "user.name=GitHunk Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "advance sub",
        ],
    )
    .unwrap();
    std::fs::write(sub_dir.join("untracked.txt"), "temp\n").unwrap();
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();

    discard_submodule_changes(&cli, &ctx, Path::new("vendor/lib")).unwrap();

    let restored_head = String::from_utf8(
        cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    assert_eq!(restored_head, expected_head);
    assert!(!sub_dir.join("untracked.txt").exists());
    let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
    assert!(
        snap.changes.is_empty(),
        "expected clean parent repo, got {:?}",
        snap.changes
    );
}

#[test]
fn reset_branch_to_remote_resets_both_other_and_current_local_branch() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);

    let bare_path = repo.0.with_file_name(format!(
        "{}-reset-remote.git",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &repo.0,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            bare_path.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(
        &repo.0,
        &["remote", "add", "origin", bare_path.to_str().unwrap()],
    )
    .unwrap();
    let initial = head(&repo, &cli);
    cli.run(&repo.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();

    // Advance local main so it diverges from origin/main.
    let local_ahead = append_commit(&repo, &cli, "local.txt", "local only\n");
    assert_ne!(initial, local_ahead);

    // Case 1: Reset currently checked-out local branch `main` to `origin/main`.
    reset_branch_to_remote(&cli, &ctx, "origin/main", "main").unwrap();
    assert_eq!(head(&repo, &cli), initial);
    assert!(!repo.0.join("local.txt").exists());

    // Case 2: Switch to a side branch, advance `main` again, then reset `main` from `side`.
    cli.run(&repo.0, &["switch", "-c", "side"]).unwrap();
    cli.run(&repo.0, &["branch", "-f", "main", &local_ahead])
        .unwrap();
    reset_branch_to_remote(&cli, &ctx, "origin/main", "main").unwrap();
    assert_eq!(head(&repo, &cli), initial);
    let current = String::from_utf8_lossy(
        &cli.output(&repo.0, &["branch", "--show-current"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    assert_eq!(current, "main");

    let _ = std::fs::remove_dir_all(&bare_path);
}

#[test]
fn stages_and_unstages_all_changes_with_and_without_head() {
    for with_head in [false, true] {
        let repo = TestRepo::new(with_head);
        let cli = GitCli::default();
        let ctx = context(&repo);
        std::fs::write(repo.0.join("a.txt"), "a\n").unwrap();
        std::fs::write(repo.0.join("b.txt"), "b\n").unwrap();

        stage_all_changes(&cli, &ctx).unwrap();
        let staged = staged_paths(&cli, &repo);
        assert!(staged.contains(&b"a.txt".to_vec()));
        assert!(staged.contains(&b"b.txt".to_vec()));

        unstage_all_changes(&cli, &ctx).unwrap();
        let diff_cached = cli
            .output(&repo.0, &["diff", "--cached", "--name-only"], None)
            .unwrap();
        assert!(diff_cached.stdout.is_empty());
    }
}

#[test]
fn stashes_applies_pops_and_drops_changes() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);

    std::fs::write(repo.0.join("tracked.txt"), "draft 1\n").unwrap();
    stash_push(&cli, &ctx, Some("first draft")).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "original\n"
    );

    stash_apply(&cli, &ctx, "stash@{0}").unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "draft 1\n"
    );

    discard_all_changes(&cli, &ctx).unwrap();
    stash_drop(&cli, &ctx, "stash@{0}").unwrap();
    let list = cli.output(&repo.0, &["stash", "list"], None).unwrap();
    assert!(list.stdout.is_empty());

    std::fs::write(repo.0.join("tracked.txt"), "draft 2\n").unwrap();
    stash_push(&cli, &ctx, None).unwrap();
    stash_pop(&cli, &ctx, None).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "draft 2\n"
    );
}

#[test]
fn checks_out_and_deletes_tags_and_removes_worktrees() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let first = head(&repo, &cli);
    append_commit(&repo, &cli, "second.txt", "second\n");

    create_tag(&cli, &ctx, "v1.0", &first, None).unwrap();
    checkout_tag(&cli, &ctx, "v1.0").unwrap();
    assert_eq!(head(&repo, &cli), first);

    checkout_branch(&cli, &ctx, "main").unwrap();
    delete_tag(&cli, &ctx, "v1.0").unwrap();
    let tags = cli
        .output(&repo.0, &["tag", "--list", "v1.0"], None)
        .unwrap();
    assert!(tags.stdout.is_empty());

    let wt_path = repo.0.with_file_name(format!(
        "{}-rm-wt",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    add_worktree(&cli, &ctx, &wt_path, None, &first).unwrap();
    assert!(wt_path.exists());
    remove_worktree(&cli, &ctx, &wt_path).unwrap();
    assert!(!wt_path.exists());
}

#[test]
fn pull_with_mode_handles_fetch_ff_only_ff_and_rebase_on_diverged_branches() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let remote = add_bare_remote(&repo, "pull-modes");
    cli.run(&repo.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();

    // Clone and push a remote commit.
    let clone = repo.0.with_file_name(format!(
        "{}-pull-modes-clone",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &repo.0,
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(&clone, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&clone, &["config", "user.email", "test@example.com"])
        .unwrap();
    std::fs::write(clone.join("remote.txt"), "remote\n").unwrap();
    cli.run(&clone, &["add", "remote.txt"]).unwrap();
    cli.run(&clone, &["commit", "-qm", "remote commit"])
        .unwrap();
    cli.run(&clone, &["push", "-q", "origin", "main"]).unwrap();

    // Diverge locally.
    append_commit(&repo, &cli, "local.txt", "local\n");

    // FetchAll updates remote-tracking ref without touching worktree.
    pull_with_mode(&cli, &ctx, PullMode::FetchAll).unwrap();
    assert!(!repo.0.join("remote.txt").exists());

    // FastForwardOnly refuses diverged branches.
    assert!(pull_with_mode(&cli, &ctx, PullMode::FastForwardOnly).is_err());

    // Rebase replays local commit cleanly on top of origin/main.
    pull_with_mode(&cli, &ctx, PullMode::Rebase).unwrap();
    assert!(repo.0.join("remote.txt").exists());
    assert!(repo.0.join("local.txt").exists());

    // Push another remote commit and test FastForwardIfPossible (merges on divergence).
    std::fs::write(clone.join("remote2.txt"), "remote2\n").unwrap();
    cli.run(&clone, &["add", "remote2.txt"]).unwrap();
    cli.run(&clone, &["commit", "-qm", "remote commit 2"])
        .unwrap();
    cli.run(&clone, &["push", "-q", "origin", "main"]).unwrap();
    pull_with_mode(&cli, &ctx, PullMode::FastForwardIfPossible).unwrap();
    assert!(repo.0.join("remote2.txt").exists());

    let _ = std::fs::remove_dir_all(&clone);
    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn fetch_all_syncs_new_and_pruned_remote_branches_without_pruning_local_tags() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let remote = add_bare_remote(&repo, "fetch-all-prune");
    cli.run(&repo.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();
    // Local-only tag that must survive `--prune --no-prune-tags`.
    cli.run(&repo.0, &["tag", "local-only-tag"]).unwrap();

    // Clone, create a new remote branch, then delete another remote branch.
    let clone = repo.0.with_file_name(format!(
        "{}-fetch-all-clone",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &repo.0,
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(&clone, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&clone, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&clone, &["switch", "-q", "-c", "feature/stale"])
        .unwrap();
    cli.run(&clone, &["push", "-q", "origin", "feature/stale"])
        .unwrap();

    // First fetch picks up `origin/feature/stale`.
    fetch_all(&cli, &ctx).unwrap();
    let snap1 = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(
        snap1
            .remote_branches
            .iter()
            .any(|b| b.as_ref() == "origin/feature/stale")
    );

    // Now delete `feature/stale` on remote and push a new `feature/fresh` branch.
    cli.run(
        &clone,
        &["push", "-q", "--delete", "origin", "feature/stale"],
    )
    .unwrap();
    cli.run(&clone, &["switch", "-q", "-c", "feature/fresh"])
        .unwrap();
    std::fs::write(clone.join("fresh.txt"), "fresh\n").unwrap();
    cli.run(&clone, &["add", "fresh.txt"]).unwrap();
    cli.run(&clone, &["commit", "-qm", "fresh commit"]).unwrap();
    cli.run(&clone, &["push", "-q", "origin", "feature/fresh"])
        .unwrap();

    // Second fetch prunes `origin/feature/stale`, adds `origin/feature/fresh`, and keeps `local-only-tag`.
    fetch_all(&cli, &ctx).unwrap();
    let snap2 = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(
        !snap2
            .remote_branches
            .iter()
            .any(|b| b.as_ref() == "origin/feature/stale")
    );
    assert!(
        snap2
            .remote_branches
            .iter()
            .any(|b| b.as_ref() == "origin/feature/fresh")
    );
    assert!(snap2.tags.iter().any(|t| t.as_ref() == "local-only-tag"));

    let _ = std::fs::remove_dir_all(&clone);
    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn detects_pull_no_tracking_information_error() {
    use std::process::ExitStatus;
    #[cfg(unix)]
    let status = {
        use std::os::unix::process::ExitStatusExt;
        ExitStatus::from_raw(1 << 8)
    };
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::ExitStatusExt;
        ExitStatus::from_raw(1)
    };

    let err = CliError::Failed {
        program: "git pull --ff --progress".to_owned(),
        status,
        stderr: "There is no tracking information for the current branch.\nPlease specify which branch you want to merge with.\n".to_owned(),
    };
    assert!(is_pull_no_tracking_information(&err));

    let unrelated = CliError::Failed {
        program: "git pull".to_owned(),
        status,
        stderr: "fatal: could not read from remote repository.\n".to_owned(),
    };
    assert!(!is_pull_no_tracking_information(&unrelated));
}

#[test]
fn pull_from_remote_branch_and_track_pulls_and_sets_upstream() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let remote = add_bare_remote(&repo, "pull-no-tracking");
    cli.run(&repo.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();

    // Clone into another repo, create `dev` with a new commit, and push `dev` to `origin`.
    let clone = repo.0.with_file_name(format!(
        "{}-pull-track-clone",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&clone);
    cli.run(
        &repo.0,
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(&clone, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&clone, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&clone, &["switch", "-q", "-c", "dev"]).unwrap();
    std::fs::write(clone.join("dev.txt"), "from remote dev\n").unwrap();
    cli.run(&clone, &["add", "dev.txt"]).unwrap();
    cli.run(&clone, &["commit", "-qm", "remote dev commit"])
        .unwrap();
    cli.run(&clone, &["push", "-q", "origin", "dev"]).unwrap();

    // Locally create `dev` without tracking info and verify plain `pull` fails with no tracking info.
    cli.run(&repo.0, &["switch", "-q", "-c", "dev"]).unwrap();
    let err = pull_with_mode(&cli, &ctx, PullMode::FastForwardIfPossible).unwrap_err();
    assert!(is_pull_no_tracking_information(&err));

    // Now pull from origin/dev and set upstream.
    pull_from_remote_branch_and_track(
        &cli,
        &ctx,
        PullMode::FastForwardIfPossible,
        "origin",
        "dev",
        Some("dev"),
    )
    .unwrap();

    assert_eq!(
        std::fs::read_to_string(repo.0.join("dev.txt")).unwrap(),
        "from remote dev\n"
    );
    let snap = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(
        snap.branch_upstreams
            .iter()
            .any(|(b, u)| b.as_ref() == "dev" && u.as_ref() == "origin/dev")
    );
    // Subsequent plain `pull` succeeds without error.
    pull_with_mode(&cli, &ctx, PullMode::FastForwardIfPossible).unwrap();

    let _ = std::fs::remove_dir_all(&clone);
    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn detects_push_no_upstream_branch_error() {
    use std::process::ExitStatus;
    #[cfg(unix)]
    let status = {
        use std::os::unix::process::ExitStatusExt;
        ExitStatus::from_raw(128 << 8)
    };
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::ExitStatusExt;
        ExitStatus::from_raw(128)
    };

    let err = CliError::Failed {
        program: "git push --progress".to_owned(),
        status,
        stderr: "fatal: The current branch dev has no upstream branch.\nTo push the current branch and set the remote as upstream, use\n\n    git push --set-upstream origin dev\n".to_owned(),
    };
    assert!(is_push_no_upstream_branch(&err));

    let unrelated = CliError::Failed {
        program: "git push".to_owned(),
        status,
        stderr: "fatal: could not read from remote repository.\n".to_owned(),
    };
    assert!(!is_push_no_upstream_branch(&unrelated));
    assert!(!is_push_upstream_branch_mismatch(&unrelated));

    let mismatch = CliError::Failed {
        program: "git push".to_owned(),
        status,
        stderr: "fatal: The upstream branch of your current branch does not match\nthe name of your current branch.\n".to_owned(),
    };
    assert!(is_push_upstream_branch_mismatch(&mismatch));
    assert!(!is_push_no_upstream_branch(&mismatch));
}

#[test]
fn push_to_remote_branch_and_track_pushes_and_sets_upstream() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let remote = add_bare_remote(&repo, "push-no-upstream");
    cli.run(&repo.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();

    // Create local branch `dev` without upstream and verify plain `push` fails with no upstream branch.
    cli.run(&repo.0, &["switch", "-q", "-c", "dev"]).unwrap();
    std::fs::write(repo.0.join("dev.txt"), "local dev\n").unwrap();
    cli.run(&repo.0, &["add", "dev.txt"]).unwrap();
    cli.run(&repo.0, &["commit", "-qm", "local dev commit"])
        .unwrap();
    let err = push(&cli, &ctx).unwrap_err();
    assert!(is_push_no_upstream_branch(&err));

    // Push `dev` to `origin/dev` and set upstream.
    push_to_remote_branch_and_track(&cli, &ctx, "origin", "dev", "dev").unwrap();

    let snap = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(
        snap.branch_upstreams
            .iter()
            .any(|(b, u)| b.as_ref() == "dev" && u.as_ref() == "origin/dev")
    );
    assert!(
        snap.remote_branches
            .iter()
            .any(|b| b.as_ref() == "origin/dev")
    );

    // Subsequent plain `push` succeeds without error.
    std::fs::write(repo.0.join("dev2.txt"), "second\n").unwrap();
    cli.run(&repo.0, &["add", "dev2.txt"]).unwrap();
    cli.run(&repo.0, &["commit", "-qm", "second dev commit"])
        .unwrap();
    push(&cli, &ctx).unwrap();

    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn submodule_checkout_branch_from_detached_head_attaches_head_and_clears_detached_ref() {
    let parent = TestRepo::new(true);
    let sub_origin = TestRepo::new(true);
    let cli = GitCli::default();

    let sub_url = sub_origin.0.to_str().unwrap();
    cli.run(
        &parent.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub_url,
            "vendor/lib",
        ],
    )
    .unwrap();
    let sub_dir = parent.0.join("vendor/lib");
    let sub_ctx = RepoContext::open(&sub_dir).unwrap();

    // Put the submodule in detached HEAD at the exact commit pointed to by `main`
    // (same state `git switch --recurse-submodules` or `git submodule update` leaves).
    let head_sha = String::from_utf8(
        cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    checkout_commit(&cli, &sub_ctx, &head_sha).unwrap();

    let detached_snap = crate::load_snapshot(&sub_dir, &cli).unwrap();
    assert_eq!(detached_snap.branch, "HEAD");
    let detached_history = crate::load_history(&sub_ctx, &cli).unwrap();
    assert!(
        detached_history.commits[0].refs.iter().any(|r| r == "HEAD"),
        "detached submodule HEAD must carry standalone HEAD ref"
    );

    // Switching the submodule to `main` attaches HEAD and clears standalone `HEAD`.
    checkout_branch(&cli, &sub_ctx, "main").unwrap();
    let attached_snap = crate::load_snapshot(&sub_dir, &cli).unwrap();
    assert_eq!(attached_snap.branch, "main");
    let attached_history = crate::load_history(&sub_ctx, &cli).unwrap();
    assert!(
        attached_history.commits[0]
            .refs
            .iter()
            .any(|r| r == "HEAD -> main"),
        "attached submodule must report HEAD -> main, got {:?}",
        attached_history.commits[0].refs
    );
    assert!(
        !attached_history.commits[0].refs.iter().any(|r| r == "HEAD"),
        "attached submodule must not keep standalone HEAD ref, got {:?}",
        attached_history.commits[0].refs
    );
}

#[test]
fn resolve_submodule_conflict_handles_current_incoming_working_tree_and_modify_delete() {
    let cli = GitCli::default();

    let setup_conflict = || {
        let parent = TestRepo::new(true);
        let sub_origin = TestRepo::new(true);
        cli.run(
            &parent.0,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                sub_origin.0.to_str().unwrap(),
                "vendor/lib",
            ],
        )
        .unwrap();
        cli.run(&parent.0, &["commit", "-qm", "add submodule"])
            .unwrap();

        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&sub_dir, &["config", "user.name", "GitHunk Test"])
            .unwrap();
        cli.run(&sub_dir, &["config", "user.email", "test@example.com"])
            .unwrap();
        cli.run(&sub_dir, &["config", "commit.gpgsign", "false"])
            .unwrap();
        let base_oid = String::from_utf8(
            cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();

        // Create branch `theirs` advancing submodule.
        cli.run(&parent.0, &["switch", "-q", "-c", "theirs"])
            .unwrap();
        std::fs::write(sub_dir.join("tracked.txt"), "theirs\n").unwrap();
        cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
        cli.run(&sub_dir, &["commit", "-qm", "sub theirs"]).unwrap();
        let theirs_oid = String::from_utf8(
            cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
        cli.run(&parent.0, &["commit", "-qm", "bump theirs"])
            .unwrap();

        // Switch back to `main`, reset submodule to base, and create an `ours` commit.
        cli.run(&parent.0, &["switch", "-q", "main"]).unwrap();
        cli.run(&sub_dir, &["checkout", "--force", "--detach", &base_oid])
            .unwrap();
        std::fs::write(sub_dir.join("tracked.txt"), "ours\n").unwrap();
        cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
        cli.run(&sub_dir, &["commit", "-qm", "sub ours"]).unwrap();
        let ours_oid = String::from_utf8(
            cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
        cli.run(&parent.0, &["commit", "-qm", "bump ours"]).unwrap();

        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success(), "expected submodule merge conflict");

        (parent, sub_origin, base_oid, ours_oid, theirs_oid)
    };

    // 1. Accept Current (Ours)
    {
        let (parent, _sub, _base, ours_oid, _theirs) = setup_conflict();
        let ctx = context(&parent);
        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Current,
        )
        .unwrap();
        let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
        assert!(!snap.changes.iter().any(|c| c.is_conflict()));
        let sub_head = String::from_utf8(
            cli.output(&parent.0.join("vendor/lib"), &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap();
        assert_eq!(sub_head.trim(), ours_oid);
    }

    // 2. Accept Incoming (Theirs)
    {
        let (parent, _sub, _base, _ours, theirs_oid) = setup_conflict();
        let ctx = context(&parent);
        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
        assert!(!snap.changes.iter().any(|c| c.is_conflict()));
        let sub_head = String::from_utf8(
            cli.output(&parent.0.join("vendor/lib"), &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap();
        assert_eq!(sub_head.trim(), theirs_oid);
    }

    // 3. Stage Working Tree (base_oid checked out manually in working tree)
    {
        let (parent, _sub, base_oid, _ours, _theirs) = setup_conflict();
        let ctx = context(&parent);
        cli.run(
            &parent.0.join("vendor/lib"),
            &["checkout", "--force", "--detach", &base_oid],
        )
        .unwrap();
        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::WorkingTree,
        )
        .unwrap();
        let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
        assert!(!snap.changes.iter().any(|c| c.is_conflict()));
        let ls = String::from_utf8(
            cli.output(&parent.0, &["ls-files", "--stage", "vendor/lib"], None)
                .unwrap()
                .stdout,
        )
        .unwrap();
        assert!(ls.contains(&base_oid), "expected staged base_oid, got {ls}");
    }

    // 4. Modify/Delete conflict: Incoming removed submodule, accepting Incoming removes it cleanly
    {
        let parent = TestRepo::new(true);
        let sub_origin = TestRepo::new(true);
        cli.run(
            &parent.0,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                sub_origin.0.to_str().unwrap(),
                "vendor/lib",
            ],
        )
        .unwrap();
        cli.run(&parent.0, &["commit", "-qm", "add submodule"])
            .unwrap();

        cli.run(&parent.0, &["switch", "-q", "-c", "remove-sub"])
            .unwrap();
        cli.run(&parent.0, &["rm", "-f", "vendor/lib"]).unwrap();
        cli.run(&parent.0, &["commit", "-qm", "remove submodule"])
            .unwrap();

        cli.run(&parent.0, &["switch", "-q", "main"]).unwrap();
        cli.run(
            &parent.0,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "update",
                "--init",
                "--",
                "vendor/lib",
            ],
        )
        .unwrap();
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&sub_dir, &["config", "user.name", "GitHunk Test"])
            .unwrap();
        cli.run(&sub_dir, &["config", "user.email", "test@example.com"])
            .unwrap();
        cli.run(&sub_dir, &["config", "commit.gpgsign", "false"])
            .unwrap();
        std::fs::write(sub_dir.join("tracked.txt"), "ours\n").unwrap();
        cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
        cli.run(&sub_dir, &["commit", "-qm", "sub ours"]).unwrap();
        cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
        cli.run(&parent.0, &["commit", "-qm", "bump ours"]).unwrap();

        let merge = cli
            .output_unchecked(&parent.0, &["merge", "remove-sub"], None)
            .unwrap();
        assert!(!merge.status.success(), "expected modify/delete conflict");

        let ctx = context(&parent);
        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
        assert!(!snap.changes.iter().any(|c| c.is_conflict()));
        assert!(!parent.0.join("vendor/lib").exists());
    }
}

#[test]
fn checkout_branch_attaches_submodule_to_matching_local_branch() {
    let parent = TestRepo::new(true);
    let sub_origin = TestRepo::new(true);
    let cli = GitCli::default();

    cli.run(
        &parent.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub_origin.0.to_str().unwrap(),
            "vendor/lib",
        ],
    )
    .unwrap();
    let sub_dir = parent.0.join("vendor/lib");
    cli.run(&sub_dir, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&sub_dir, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&sub_dir, &["config", "commit.gpgsign", "false"])
        .unwrap();
    cli.run(&parent.0, &["commit", "-qm", "add submodule"])
        .unwrap();

    // On parent branch `feature/sub`, advance submodule on its own `feature/sub`
    // branch AND also create an extra branch `other` at the same commit so
    // matching by parent branch name is tested.
    cli.run(&parent.0, &["switch", "-q", "-c", "feature/sub"])
        .unwrap();
    cli.run(&sub_dir, &["switch", "-q", "-c", "feature/sub"])
        .unwrap();
    std::fs::write(sub_dir.join("tracked.txt"), "feature sub\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(&sub_dir, &["commit", "-qm", "sub feature"])
        .unwrap();
    cli.run(&sub_dir, &["branch", "other"]).unwrap();
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "bump submodule"])
        .unwrap();

    // On parent branch `detached-sub`, point submodule at a commit with no local branch.
    cli.run(&parent.0, &["switch", "-q", "-c", "detached-sub"])
        .unwrap();
    cli.run(&sub_dir, &["checkout", "--quiet", "--detach"])
        .unwrap();
    std::fs::write(sub_dir.join("tracked.txt"), "detached sub\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(&sub_dir, &["commit", "-qm", "sub detached"])
        .unwrap();
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "bump detached"])
        .unwrap();

    let ctx = context(&parent);
    let sub_branch = || crate::load_snapshot(&sub_dir, &cli).unwrap().branch;

    // Switching parent to `main` must attach submodule to `main` (not detached HEAD).
    checkout_branch(&cli, &ctx, "main").unwrap();
    assert_eq!(sub_branch(), "main");

    // Switching parent to `feature/sub` must attach submodule to `feature/sub`
    // rather than `other` or detached HEAD.
    checkout_branch(&cli, &ctx, "feature/sub").unwrap();
    assert_eq!(sub_branch(), "feature/sub");

    // Switching parent to `detached-sub` (no local branch at that OID) leaves submodule detached.
    checkout_branch(&cli, &ctx, "detached-sub").unwrap();
    assert_eq!(sub_branch(), "HEAD");
}

#[cfg(unix)]
#[test]
fn detects_signal_termination_and_checks_lock_files_for_sequential_retry() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    let repo = TestRepo::new(true);
    let ctx = context(&repo);

    let sigsegv = CliError::Failed {
        program: "git merge".to_owned(),
        status: ExitStatus::from_raw(11),
        stderr: "terminated by signal 11".to_owned(),
    };
    let normal_exit = CliError::Failed {
        program: "git merge".to_owned(),
        status: ExitStatus::from_raw(1 << 8),
        stderr: "CONFLICT".to_owned(),
    };
    assert!(is_signal_termination(&sigsegv));
    assert!(!is_signal_termination(&normal_exit));
    assert!(can_retry_without_parallel_checkout(&ctx));

    std::fs::write(ctx.git_dir.join("MERGE_HEAD"), "deadbeef\n").unwrap();
    assert!(!can_retry_without_parallel_checkout(&ctx));
    std::fs::remove_file(ctx.git_dir.join("MERGE_HEAD")).unwrap();

    std::fs::write(ctx.git_dir.join("index.lock"), "").unwrap();
    assert!(!can_retry_without_parallel_checkout(&ctx));
    std::fs::remove_file(ctx.git_dir.join("index.lock")).unwrap();
}

#[test]
fn merge_ort_args_disables_commit_graph_when_submodules_present() {
    assert_eq!(
        merge_ort_args(false, &["merge", "--no-stat", "--", "main"]),
        vec!["merge", "--no-stat", "--", "main"]
    );
    assert_eq!(
        merge_ort_args(true, &["merge", "--no-stat", "--", "main"]),
        vec![
            "-c",
            "core.commitGraph=false",
            "merge",
            "--no-stat",
            "--",
            "main",
        ]
    );
}

#[test]
fn merge_branch_with_submodule_criss_cross_and_commit_graph_completes_without_signal() {
    let cli = GitCli::default();
    let sub_origin = TestRepo::new(true);
    let parent = TestRepo::new(true);
    cli.run(
        &parent.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--quiet",
            sub_origin.0.to_str().unwrap(),
            "vendor/sub",
        ],
    )
    .unwrap();
    let sub_work = parent.0.join("vendor/sub");
    cli.run(&sub_work, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&sub_work, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&sub_work, &["config", "commit.gpgsign", "false"])
        .unwrap();
    cli.run(&parent.0, &["commit", "-qm", "base with submodule"])
        .unwrap();

    // Diverge on independent files so criss-cross base merges succeed cleanly,
    // creating two distinct common ancestors plus commit-graph metadata.
    cli.run(&parent.0, &["switch", "-q", "-c", "branch-a"])
        .unwrap();
    std::fs::write(parent.0.join("a.txt"), "a1\n").unwrap();
    cli.run(&parent.0, &["add", "a.txt"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "a1"]).unwrap();
    let a1_oid = String::from_utf8(
        cli.output(&parent.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    cli.run(&parent.0, &["switch", "-q", "-c", "branch-b", "main"])
        .unwrap();
    std::fs::write(parent.0.join("b.txt"), "b1\n").unwrap();
    cli.run(&parent.0, &["add", "b.txt"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "b1"]).unwrap();
    let b1_oid = String::from_utf8(
        cli.output(&parent.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    cli.run(&parent.0, &["switch", "-q", "branch-a"]).unwrap();
    cli.run(&parent.0, &["merge", "--no-stat", "--no-edit", &b1_oid])
        .unwrap();
    std::fs::write(sub_work.join("tracked.txt"), "sub-a\n").unwrap();
    cli.run(&sub_work, &["commit", "-qam", "sub a"]).unwrap();
    cli.run(&parent.0, &["add", "vendor/sub"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "cross-a"]).unwrap();

    cli.run(&parent.0, &["switch", "-q", "branch-b"]).unwrap();
    cli.run(&parent.0, &["merge", "--no-stat", "--no-edit", &a1_oid])
        .unwrap();
    std::fs::write(sub_work.join("tracked.txt"), "sub-b\n").unwrap();
    cli.run(&sub_work, &["commit", "-qam", "sub b"]).unwrap();
    cli.run(&parent.0, &["add", "vendor/sub"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "cross-b"]).unwrap();

    cli.run(&parent.0, &["commit-graph", "write", "--reachable"])
        .unwrap();

    let ctx = context(&parent);
    let result = merge_branch(&cli, &ctx, "branch-a");
    if let Err(err) = result {
        assert!(
            !is_signal_termination(&err),
            "merge_branch must never terminate by signal: {err}"
        );
    }
    assert!(
        !ctx.git_dir.join("index.lock").exists(),
        "clean merge or conflict must not leave stale index.lock"
    );
}

fn setup_divergent_submodule_repo(cli: &GitCli) -> (TestRepo, TestRepo, String, String) {
    let parent = TestRepo::new(true);
    let sub_origin = TestRepo::new(true);
    cli.run(
        &parent.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--quiet",
            sub_origin.0.to_str().unwrap(),
            "vendor/lib",
        ],
    )
    .unwrap();
    cli.run(&parent.0, &["commit", "-qm", "add submodule"])
        .unwrap();

    let sub_dir = parent.0.join("vendor/lib");
    cli.run(&sub_dir, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&sub_dir, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&sub_dir, &["config", "commit.gpgsign", "false"])
        .unwrap();
    let rev_parse_head = |dir: &Path| -> String {
        String::from_utf8(
            cli.output(dir, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned()
    };
    let base_oid = rev_parse_head(&sub_dir);

    cli.run(&parent.0, &["switch", "-q", "-c", "theirs"])
        .unwrap();
    cli.run(&sub_dir, &["checkout", "--detach", &base_oid])
        .unwrap();
    std::fs::write(sub_dir.join("tracked.txt"), "theirs\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(&sub_dir, &["commit", "-qm", "sub theirs"]).unwrap();
    let theirs_oid = rev_parse_head(&sub_dir);
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "bump theirs"])
        .unwrap();

    cli.run(&parent.0, &["switch", "-q", "main"]).unwrap();
    cli.run(&sub_dir, &["switch", "-q", "-c", "feature/sub", &base_oid])
        .unwrap();
    std::fs::write(sub_dir.join("tracked.txt"), "ours\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(&sub_dir, &["commit", "-qm", "sub ours"]).unwrap();
    let ours_oid = rev_parse_head(&sub_dir);
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "bump ours"]).unwrap();

    (parent, sub_origin, ours_oid, theirs_oid)
}

fn submodule_head_branch(cli: &GitCli, sub_dir: &Path) -> Option<String> {
    let out = cli
        .output_unchecked(sub_dir, &["symbolic-ref", "--short", "HEAD"], None)
        .unwrap();
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        None
    }
}

fn submodule_head_oid(cli: &GitCli, sub_dir: &Path) -> String {
    String::from_utf8(
        cli.output(sub_dir, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned()
}

#[test]
fn merge_branch_submodule_conflict_error_includes_stdout_and_stderr() {
    let cli = GitCli::default();
    let (parent, _sub, _ours_oid, _theirs_oid) = setup_divergent_submodule_repo(&cli);
    let ctx = context(&parent);

    let err = merge_branch(&cli, &ctx, "theirs").unwrap_err();
    match err {
        CliError::Failed { stderr, .. } => {
            assert!(
                stderr.contains("CONFLICT (submodule)")
                    || stderr.contains("Automatic merge failed"),
                "expected stdout conflict summary to be preserved, got: {stderr}"
            );
            assert!(
                stderr.contains("hint:"),
                "expected stderr submodule merge hint to be preserved alongside stdout, got: {stderr}"
            );
        }
        other => panic!("expected CliError::Failed, got {other:?}"),
    }
}

#[test]
fn resolve_submodule_conflict_preserves_and_reattaches_submodule_branches() {
    let cli = GitCli::default();

    // 1. Submodule already on `feature/sub` at `ours_oid`: Current must keep it attached.
    {
        let (parent, _sub, ours_oid, _theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("feature/sub")
        );
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Current,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), ours_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("feature/sub")
        );
    }

    // 2. Submodule detached at `ours_oid`: Current re-attaches it to `feature/sub`.
    {
        let (parent, _sub, ours_oid, _theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&sub_dir, &["checkout", "--detach", &ours_oid])
            .unwrap();
        assert_eq!(submodule_head_branch(&cli, &sub_dir), None);
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Current,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), ours_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("feature/sub")
        );
    }

    // 3. Incoming commit has local branch `theirs-sub`: Incoming attaches directly onto it.
    {
        let (parent, _sub, _ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&sub_dir, &["branch", "theirs-sub", &theirs_oid])
            .unwrap();
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("theirs-sub")
        );
    }

    // 4. Multiple local branches point to `theirs_oid`: Incoming attaches to `master` instead of detaching.
    {
        let (parent, _sub, _ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&sub_dir, &["branch", "master", &theirs_oid])
            .unwrap();
        cli.run(&sub_dir, &["branch", "release", &theirs_oid])
            .unwrap();
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("master")
        );
    }

    // 5. Only remote-tracking `origin/incoming-sub` points to `theirs_oid`: Incoming creates & attaches local tracking branch.
    {
        let (parent, _sub, _ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(
            &sub_dir,
            &[
                "update-ref",
                "refs/remotes/origin/incoming-sub",
                &theirs_oid,
            ],
        )
        .unwrap();
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("incoming-sub")
        );
    }

    // 6. Remote-tracking `origin/main` is at `theirs_oid` while local `main` is behind (ancestor): Incoming fast-forwards `main`.
    {
        let (parent, _sub, _ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        // In setup_divergent_submodule_repo, `main` is still at `base_oid` (ancestor of `theirs_oid`).
        cli.run(
            &sub_dir,
            &["update-ref", "refs/remotes/origin/main", &theirs_oid],
        )
        .unwrap();
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("main")
        );
    }
}

#[test]
fn abort_merge_reattaches_submodule_branch_and_restores_incoming_resolution() {
    let cli = GitCli::default();

    // A. Detached at `ours_oid` with `submodule.recurse=true`: aborting re-attaches `feature/sub`.
    {
        let (parent, _sub, ours_oid, _theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&parent.0, &["config", "submodule.recurse", "true"])
            .unwrap();
        cli.run(&sub_dir, &["checkout", "--detach", &ours_oid])
            .unwrap();
        assert_eq!(submodule_head_branch(&cli, &sub_dir), None);

        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        abort_merge(&cli, &ctx).unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), ours_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("feature/sub")
        );
    }

    // B. Resolved via Incoming (detached `theirs_oid`, clean), then aborted: moves back to `ours_oid` on `feature/sub`.
    {
        let (parent, _sub, ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(submodule_head_branch(&cli, &sub_dir), None);

        abort_merge(&cli, &ctx).unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), ours_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("feature/sub")
        );
        let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
        assert!(
            snap.changes.is_empty(),
            "expected clean superproject after abort_merge, got: {:?}",
            snap.changes
        );
    }

    // C. Safety: detached at `theirs_oid` with dirty tracked worktree edit: abort_merge must not overwrite it.
    {
        let (parent, _sub, _ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        std::fs::write(sub_dir.join("tracked.txt"), "uncommitted local work\n").unwrap();

        abort_merge(&cli, &ctx).unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(
            std::fs::read_to_string(sub_dir.join("tracked.txt")).unwrap(),
            "uncommitted local work\n"
        );
    }
}

#[test]
fn gix_resolve_head_and_ref_hex_matches_cli() {
    let dir = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&dir);

    let cli_head = String::from_utf8_lossy(
        &cli.output(&dir.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    assert_eq!(resolve_head_hex(&ctx).as_deref(), Some(cli_head.as_str()));

    let branch = String::from_utf8_lossy(
        &cli.output(&dir.0, &["symbolic-ref", "--short", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    let ref_name = format!("refs/heads/{branch}");
    assert_eq!(
        resolve_ref_hex(&ctx, &ref_name).as_deref(),
        Some(cli_head.as_str())
    );
    assert_eq!(resolve_ref_hex(&ctx, "refs/heads/does-not-exist"), None);
}

#[test]
fn gix_tag_annotation_reads_annotated_and_skips_lightweight() {
    let dir = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&dir);

    let head = resolve_head_hex(&ctx).unwrap();
    create_tag(
        &cli,
        &ctx,
        "v1.0-annotated",
        &head,
        Some("Release 1.0\n\nNotes"),
    )
    .unwrap();
    create_tag(&cli, &ctx, "v1.0-lightweight", &head, None).unwrap();

    assert_eq!(
        tag_annotation(&cli, &ctx, "v1.0-annotated").unwrap(),
        Some("Release 1.0\n\nNotes".to_owned())
    );
    assert_eq!(
        tag_annotation(&cli, &ctx, "v1.0-lightweight").unwrap(),
        None
    );
    assert_eq!(tag_annotation(&cli, &ctx, "v1.0-missing").unwrap(), None);
}

#[test]
fn gix_load_commit_template_reads_configured_file_and_strips_comments() {
    let dir = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&dir);

    assert_eq!(load_commit_template(&cli, &ctx).unwrap(), None);

    let template_path = dir.0.join(".gitmessage");
    std::fs::write(
        &template_path,
        "# Comment line\nfeat: \n\n# Another comment\nRefs: #123\n",
    )
    .unwrap();
    cli.run(
        &dir.0,
        &["config", "commit.template", template_path.to_str().unwrap()],
    )
    .unwrap();

    assert_eq!(
        load_commit_template(&cli, &ctx).unwrap(),
        Some("feat: \n\nRefs: #123".to_owned())
    );
}

#[test]
fn pull_with_mode_fetches_only_current_upstream_branch_and_supports_renamed_upstream() {
    let cli = GitCli::default();
    let bare = TestRepo::new(false);
    std::fs::remove_dir_all(&bare.0).unwrap();
    std::fs::create_dir_all(&bare.0).unwrap();
    cli.run(&bare.0, &["init", "--bare", "-q", "-b", "main"])
        .unwrap();

    // Seed upstream repo with `main`, `other`, and `remote-feat`.
    let seed = TestRepo::new(true);
    let default_branch = String::from_utf8_lossy(
        &cli.output(&seed.0, &["symbolic-ref", "--short", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    cli.run(
        &seed.0,
        &["remote", "add", "origin", bare.0.to_str().unwrap()],
    )
    .unwrap();
    cli.run(&seed.0, &["push", "-u", "origin", &default_branch])
        .unwrap();
    cli.run(&seed.0, &["checkout", "-b", "other"]).unwrap();
    std::fs::write(seed.0.join("other.txt"), "other-1\n").unwrap();
    cli.run(&seed.0, &["add", "other.txt"]).unwrap();
    cli.run(&seed.0, &["commit", "-qm", "other 1"]).unwrap();
    cli.run(&seed.0, &["push", "-u", "origin", "other"])
        .unwrap();

    cli.run(&seed.0, &["checkout", "-b", "remote-feat", &default_branch])
        .unwrap();
    std::fs::write(seed.0.join("feat.txt"), "feat-1\n").unwrap();
    cli.run(&seed.0, &["add", "feat.txt"]).unwrap();
    cli.run(&seed.0, &["commit", "-qm", "feat 1"]).unwrap();
    cli.run(&seed.0, &["push", "-u", "origin", "remote-feat"])
        .unwrap();

    // Clone into local working repo.
    let local = TestRepo::new(false);
    let _ = std::fs::remove_dir_all(&local.0);
    cli.run(
        local.0.parent().unwrap(),
        &[
            "clone",
            "-q",
            "-b",
            &default_branch,
            bare.0.to_str().unwrap(),
            local.0.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(&local.0, &["config", "user.name", "Test"]).unwrap();
    cli.run(&local.0, &["config", "user.email", "test@example.com"])
        .unwrap();
    let local_ctx = context(&local);

    let other_ref = "refs/remotes/origin/other";
    let initial_other_oid = resolve_ref_hex(&local_ctx, other_ref).unwrap();

    // Advance BOTH `default_branch` and `other` on remote.
    cli.run(&seed.0, &["checkout", &default_branch]).unwrap();
    std::fs::write(seed.0.join("main.txt"), "main-2\n").unwrap();
    cli.run(&seed.0, &["add", "main.txt"]).unwrap();
    cli.run(&seed.0, &["commit", "-qm", "main 2"]).unwrap();
    cli.run(&seed.0, &["push", "origin", &default_branch])
        .unwrap();
    let expected_main_oid = resolve_head_hex(&context(&seed)).unwrap();

    cli.run(&seed.0, &["checkout", "other"]).unwrap();
    std::fs::write(seed.0.join("other.txt"), "other-2\n").unwrap();
    cli.run(&seed.0, &["add", "other.txt"]).unwrap();
    cli.run(&seed.0, &["commit", "-qm", "other 2"]).unwrap();
    cli.run(&seed.0, &["push", "origin", "other"]).unwrap();
    let remote_other_oid = resolve_head_hex(&context(&seed)).unwrap();
    assert_ne!(initial_other_oid, remote_other_oid);

    // Pull on default_branch: must update local + origin/<default_branch>, NOT origin/other.
    pull_with_mode(&cli, &local_ctx, PullMode::FastForwardIfPossible).unwrap();
    assert_eq!(
        resolve_head_hex(&local_ctx).as_deref(),
        Some(expected_main_oid.as_str())
    );
    assert_eq!(
        resolve_ref_hex(&local_ctx, &format!("refs/remotes/origin/{default_branch}")).as_deref(),
        Some(expected_main_oid.as_str())
    );
    assert_eq!(
        resolve_ref_hex(&local_ctx, other_ref).as_deref(),
        Some(initial_other_oid.as_str()),
        "pull on current branch must not fetch unrelated remote branches"
    );

    // Renamed upstream: local `local-feat` tracks `origin/remote-feat`.
    cli.run(
        &local.0,
        &[
            "checkout",
            "-b",
            "local-feat",
            "--track",
            "origin/remote-feat",
        ],
    )
    .unwrap();
    cli.run(&seed.0, &["checkout", "remote-feat"]).unwrap();
    std::fs::write(seed.0.join("feat.txt"), "feat-2\n").unwrap();
    cli.run(&seed.0, &["add", "feat.txt"]).unwrap();
    cli.run(&seed.0, &["commit", "-qm", "feat 2"]).unwrap();
    cli.run(&seed.0, &["push", "origin", "remote-feat"])
        .unwrap();
    let expected_feat_oid = resolve_head_hex(&context(&seed)).unwrap();

    pull_with_mode(&cli, &local_ctx, PullMode::FastForwardOnly).unwrap();
    assert_eq!(
        resolve_head_hex(&local_ctx).as_deref(),
        Some(expected_feat_oid.as_str())
    );
    assert_eq!(
        resolve_ref_hex(&local_ctx, "refs/remotes/origin/remote-feat").as_deref(),
        Some(expected_feat_oid.as_str())
    );
    assert_eq!(
        resolve_ref_hex(&local_ctx, other_ref).as_deref(),
        Some(initial_other_oid.as_str()),
        "renamed-upstream pull must still skip unrelated remote branches"
    );
}

#[test]
fn directory_stage_unstage_and_partial_stash_scope_to_target_directory() {
    let dir = TestRepo::new(false);
    let cli = GitCli::default();
    let stdout_str = |args: &[&str]| -> String {
        let out = cli.output(&dir.0, args, None).unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    // Unborn HEAD: stage & unstage directory via `git rm --cached -r`
    std::fs::create_dir_all(dir.0.join("src/sub")).unwrap();
    std::fs::create_dir_all(dir.0.join("docs")).unwrap();
    std::fs::write(dir.0.join("src/a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(dir.0.join("src/sub/b.rs"), "fn b() {}\n").unwrap();
    std::fs::write(dir.0.join("docs/readme.md"), "# hi\n").unwrap();

    let ctx = context(&dir);
    stage_directory(&cli, &ctx, Path::new("src")).unwrap();
    stage_directory(&cli, &ctx, Path::new("docs")).unwrap();
    let staged_out = stdout_str(&["diff", "--cached", "--name-only"]);
    assert!(staged_out.contains("src/a.rs"));
    assert!(staged_out.contains("src/sub/b.rs"));
    assert!(staged_out.contains("docs/readme.md"));

    unstage_directory(&cli, &ctx, Path::new("src")).unwrap();
    let staged_after_unborn = stdout_str(&["diff", "--cached", "--name-only"]);
    assert!(!staged_after_unborn.contains("src/"));
    assert!(staged_after_unborn.contains("docs/readme.md"));

    // Create initial commit, then test normal HEAD stage/unstage/stash_directory
    stage_directory(&cli, &ctx, Path::new("src")).unwrap();
    cli.run(&dir.0, &["commit", "-qm", "initial"]).unwrap();

    std::fs::write(dir.0.join("src/a.rs"), "fn a() { 1 }\n").unwrap();
    std::fs::write(dir.0.join("src/new.rs"), "fn n() {}\n").unwrap();
    std::fs::write(dir.0.join("docs/readme.md"), "# updated\n").unwrap();

    stage_directory(&cli, &ctx, Path::new("src")).unwrap();
    let staged_with_head = stdout_str(&["diff", "--cached", "--name-only"]);
    assert!(staged_with_head.contains("src/a.rs"));
    assert!(staged_with_head.contains("src/new.rs"));
    assert!(!staged_with_head.contains("docs/readme.md"));

    unstage_directory(&cli, &ctx, Path::new("src")).unwrap();
    let staged_cleared = stdout_str(&["diff", "--cached", "--name-only"]);
    assert!(staged_cleared.trim().is_empty());

    // Partial stash only `src` (including untracked `src/new.rs`), leaving `docs/readme.md` dirty
    stash_directory(&cli, &ctx, Path::new("src"), Some("stash src only"), true).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.0.join("src/a.rs")).unwrap(),
        "fn a() {}\n"
    );
    assert!(!dir.0.join("src/new.rs").exists());
    assert_eq!(
        std::fs::read_to_string(dir.0.join("docs/readme.md")).unwrap(),
        "# updated\n"
    );
    let stash_list = stdout_str(&["stash", "list"]);
    assert!(stash_list.contains("stash src only"));
}

#[test]
fn batch_pull_repository_fast_forwards_skips_dirty_and_preserves_diverged() {
    let dir = TestRepo::new(false);
    let origin = dir.0.join("origin.git");
    let local = dir.0.join("local");
    let peer = dir.0.join("peer");
    std::fs::create_dir_all(&origin).unwrap();
    std::fs::create_dir_all(&local).unwrap();
    let cli = GitCli::default();

    cli.run(&origin, &["init", "--bare", "-b", "main"]).unwrap();
    cli.run(&local, &["init", "-b", "main"]).unwrap();
    cli.run(&local, &["config", "user.name", "Tester"]).unwrap();
    cli.run(&local, &["config", "user.email", "tester@example.com"])
        .unwrap();
    std::fs::write(local.join("README.md"), "v1\n").unwrap();
    cli.run(&local, &["add", "README.md"]).unwrap();
    cli.run(&local, &["commit", "-qm", "initial"]).unwrap();

    // No upstream yet -> SkippedNoUpstream
    let (outcome, _) = batch_pull_repository(&cli, &local, BatchPullStrategy::FastForwardOnly);
    assert_eq!(outcome, BatchPullOutcome::SkippedNoUpstream);

    cli.run(
        &local,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    )
    .unwrap();
    cli.run(&local, &["push", "-u", "origin", "main"]).unwrap();

    // Already up to date -> UpToDate
    let (outcome, _) = batch_pull_repository(&cli, &local, BatchPullStrategy::FastForwardOnly);
    assert_eq!(outcome, BatchPullOutcome::UpToDate);

    // Clone peer and push a remote commit
    cli.run(
        &dir.0,
        &["clone", origin.to_str().unwrap(), peer.to_str().unwrap()],
    )
    .unwrap();
    cli.run(&peer, &["config", "user.name", "Peer"]).unwrap();
    cli.run(&peer, &["config", "user.email", "peer@example.com"])
        .unwrap();
    std::fs::write(peer.join("remote.txt"), "remote1\n").unwrap();
    cli.run(&peer, &["add", "remote.txt"]).unwrap();
    cli.run(&peer, &["commit", "-qm", "remote 1"]).unwrap();
    cli.run(&peer, &["push", "origin", "main"]).unwrap();

    // Dirty local working tree -> FastForwardOnly skips without losing edits
    std::fs::write(local.join("README.md"), "dirty edit\n").unwrap();
    let (outcome, _) = batch_pull_repository(&cli, &local, BatchPullStrategy::FastForwardOnly);
    assert_eq!(outcome, BatchPullOutcome::SkippedDirty);
    assert_eq!(
        std::fs::read_to_string(local.join("README.md")).unwrap(),
        "dirty edit\n"
    );

    // Clean local -> FastForwardOnly updates cleanly
    std::fs::write(local.join("README.md"), "v1\n").unwrap();
    let (outcome, after) = batch_pull_repository(&cli, &local, BatchPullStrategy::FastForwardOnly);
    assert_eq!(outcome, BatchPullOutcome::Updated);
    assert_eq!(after.behind, 0);
    assert!(local.join("remote.txt").exists());

    // Diverge local and remote
    std::fs::write(local.join("local_only.txt"), "local\n").unwrap();
    cli.run(&local, &["add", "local_only.txt"]).unwrap();
    cli.run(&local, &["commit", "-qm", "local diverge"])
        .unwrap();

    std::fs::write(peer.join("remote2.txt"), "remote2\n").unwrap();
    cli.run(&peer, &["add", "remote2.txt"]).unwrap();
    cli.run(&peer, &["commit", "-qm", "remote 2"]).unwrap();
    cli.run(&peer, &["push", "origin", "main"]).unwrap();

    // FastForwardOnly detects divergence without mutating local commits
    let (outcome, _) = batch_pull_repository(&cli, &local, BatchPullStrategy::FastForwardOnly);
    assert!(
        matches!(outcome, BatchPullOutcome::Diverged(_)),
        "expected Diverged, got {outcome:?}"
    );
    assert!(local.join("local_only.txt").exists());

    // RebaseAutostash rebases diverged branch while preserving dirty edits
    std::fs::write(local.join("README.md"), "keep me\n").unwrap();
    let (outcome, after) = batch_pull_repository(&cli, &local, BatchPullStrategy::RebaseAutostash);
    assert_eq!(outcome, BatchPullOutcome::Updated);
    assert_eq!(after.behind, 0);
    assert!(local.join("local_only.txt").exists());
    assert!(local.join("remote2.txt").exists());
    assert_eq!(
        std::fs::read_to_string(local.join("README.md")).unwrap(),
        "keep me\n"
    );
}

#[test]
fn delete_worktree_file_refuses_directory_containing_nested_git_repository() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let nested_repo = repo.0.join("vendor").join("embedded");
    std::fs::create_dir_all(nested_repo.join(".git")).unwrap();
    std::fs::write(nested_repo.join("keep.txt"), "precious\n").unwrap();

    // Discarding either the nested repo directly or a parent folder containing it must fail.
    let err = discard_file_changes(&cli, &context, Path::new("vendor"), true)
        .expect_err("must refuse discarding directory containing nested .git");
    assert!(
        err.to_string().contains("nested Git repository"),
        "unexpected error: {err}"
    );
    assert!(nested_repo.join("keep.txt").exists());

    // A nested `.git` file (such as a linked worktree/submodule gitdir pointer) must also be protected.
    let linked = repo.0.join("linked_wt");
    std::fs::create_dir_all(&linked).unwrap();
    std::fs::write(linked.join(".git"), "gitdir: /tmp/somewhere\n").unwrap();
    let err = delete_worktree_file(&context, Path::new("linked_wt"))
        .expect_err("must refuse discarding directory containing nested .git file");
    assert!(err.to_string().contains("nested Git repository"));
    assert!(linked.join(".git").exists());

    // Plain untracked directory without `.git` is still removed normally.
    let plain = repo.0.join("scratch_dir");
    std::fs::create_dir_all(plain.join("sub")).unwrap();
    std::fs::write(plain.join("sub").join("tmp.txt"), "temp\n").unwrap();
    discard_file_changes(&cli, &context, Path::new("scratch_dir"), true)
        .expect("plain untracked directory should be discarded cleanly");
    assert!(!plain.exists());
}

#[cfg(unix)]
#[test]
fn fetch_all_background_times_out_slow_remote_and_kills_child() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    let cli = GitCli::default();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "githunk-bg-fetch-timeout-{}-{nonce}",
        std::process::id()
    ));
    let remote_bare = root.join("remote.git");
    let local = root.join("local");
    let slow_upload_pack = root.join("slow-upload-pack.sh");
    std::fs::create_dir_all(&remote_bare).unwrap();
    cli.run(&remote_bare, &["init", "--bare", "-q"]).unwrap();
    cli.run(
        &root,
        &[
            "clone",
            "-q",
            remote_bare.to_str().unwrap(),
            local.to_str().unwrap(),
        ],
    )
    .unwrap();

    // Simulate a stalled remote by wrapping `git-upload-pack` with a sleep.
    std::fs::write(&slow_upload_pack, "#!/bin/sh\nsleep 15\n").unwrap();
    std::fs::set_permissions(&slow_upload_pack, std::fs::Permissions::from_mode(0o755)).unwrap();
    cli.run(
        &local,
        &[
            "config",
            "remote.origin.uploadpack",
            slow_upload_pack.to_str().unwrap(),
        ],
    )
    .unwrap();

    let context = RepoContext::open(&local).unwrap();
    let started = Instant::now();
    let err = fetch_all_background_with_timeout(&cli, &context, Duration::from_millis(250), None)
        .expect_err("slow background fetch must time out");
    let elapsed = started.elapsed();

    match err {
        CliError::TimedOut { timeout, .. } => {
            assert_eq!(timeout, Duration::from_millis(250));
        }
        other => panic!("expected CliError::TimedOut, got {other:?}"),
    }
    assert!(
        elapsed < Duration::from_secs(3),
        "timed-out background fetch should kill child promptly, took {elapsed:?}"
    );

    // Cancellation token also aborts promptly before timeout expires.
    let cancel = crate::CancellationToken::new();
    let canceller = cancel.clone();
    let cancel_thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        canceller.cancel();
    });
    let cancel_started = Instant::now();
    let cancel_err =
        fetch_all_background_with_timeout(&cli, &context, Duration::from_secs(10), Some(&cancel))
            .expect_err("cancelled background fetch must abort");
    cancel_thread.join().unwrap();
    assert!(
        matches!(cancel_err, CliError::Cancelled { .. }),
        "expected CliError::Cancelled, got {cancel_err:?}"
    );
    assert!(
        cancel_started.elapsed() < Duration::from_secs(3),
        "cancelled background fetch should abort promptly, took {:?}",
        cancel_started.elapsed()
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn cherry_pick_conflict_detects_head_and_supports_continue_and_abort() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();

    cli.run(&repo.0, &["checkout", "-qb", "feature"]).unwrap();
    std::fs::write(repo.0.join("tracked.txt"), "feature change\n").unwrap();
    cli.run(&repo.0, &["commit", "-qam", "feature commit"])
        .unwrap();
    let feature_oid = String::from_utf8(
        cli.output(&repo.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    cli.run(&repo.0, &["checkout", "-q", "main"]).unwrap();
    std::fs::write(repo.0.join("tracked.txt"), "main change\n").unwrap();
    cli.run(&repo.0, &["commit", "-qam", "main commit"])
        .unwrap();

    // Conflict on cherry-pick -> snapshot detects cherry_pick_head, abort clears it.
    assert!(cherry_pick_commit(&cli, &context, &feature_oid).is_err());
    let snap = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap.cherry_pick_head.is_some());
    assert!(snap.merge_head.is_none());
    assert!(snap.revert_head.is_none());
    assert!(snap.changes.iter().any(|c| c.is_conflict()));

    abort_cherry_pick(&cli, &context).unwrap();
    let snap_aborted = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_aborted.cherry_pick_head.is_none());
    assert!(snap_aborted.changes.is_empty());

    // Conflict again -> resolve & stage -> continue_cherry_pick completes cleanly.
    assert!(cherry_pick_commit(&cli, &context, &feature_oid).is_err());
    write_resolved_file(
        &cli,
        &context,
        std::path::Path::new("tracked.txt"),
        "resolved cherry-pick\n",
    )
    .unwrap();
    let snap_resolved = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_resolved.cherry_pick_head.is_some());
    assert!(!snap_resolved.changes.iter().any(|c| c.is_conflict()));

    continue_cherry_pick(&cli, &context).unwrap();
    let snap_done = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_done.cherry_pick_head.is_none());
    assert!(snap_done.changes.is_empty());
}

#[test]
fn revert_conflict_detects_head_and_supports_continue_and_abort() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();

    std::fs::write(repo.0.join("tracked.txt"), "second version\n").unwrap();
    cli.run(&repo.0, &["commit", "-qam", "second commit"])
        .unwrap();
    let second_oid = String::from_utf8(
        cli.output(&repo.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    std::fs::write(repo.0.join("tracked.txt"), "third version\n").unwrap();
    cli.run(&repo.0, &["commit", "-qam", "third commit"])
        .unwrap();

    // Reverting second_oid conflicts with third_oid -> snapshot detects revert_head.
    assert!(revert_commit(&cli, &context, &second_oid).is_err());
    let snap = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap.revert_head.is_some());
    assert!(snap.merge_head.is_none());
    assert!(snap.cherry_pick_head.is_none());
    assert!(snap.changes.iter().any(|c| c.is_conflict()));

    abort_revert(&cli, &context).unwrap();
    let snap_aborted = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_aborted.revert_head.is_none());
    assert!(snap_aborted.changes.is_empty());

    // Conflict again -> resolve & stage -> continue_revert completes cleanly.
    assert!(revert_commit(&cli, &context, &second_oid).is_err());
    write_resolved_file(
        &cli,
        &context,
        std::path::Path::new("tracked.txt"),
        "resolved revert\n",
    )
    .unwrap();
    let snap_resolved = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_resolved.revert_head.is_some());
    assert!(!snap_resolved.changes.iter().any(|c| c.is_conflict()));

    continue_revert(&cli, &context).unwrap();
    let snap_done = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_done.revert_head.is_none());
    assert!(snap_done.changes.is_empty());
}

#[test]
fn error_mentions_git_lfs_detects_filter_process_and_command_not_found() {
    let err = CliError::Failed {
        program: "git reset --hard HEAD".into(),
        status: std::process::ExitStatus::default(),
        stderr: "git-lfs filter-process: git-lfs: command not found\nfatal: the remote end hung up unexpectedly".into(),
    };
    assert!(error_mentions_git_lfs(&err));

    let not_git_cmd = CliError::Failed {
        program: "git lfs pull".into(),
        status: std::process::ExitStatus::default(),
        stderr: "git: 'lfs' is not a git command. See 'git --help'.".into(),
    };
    assert!(error_mentions_git_lfs(&not_git_cmd));

    let unrelated = CliError::Failed {
        program: "git reset --hard HEAD".into(),
        status: std::process::ExitStatus::default(),
        stderr: "fatal: ambiguous argument 'HEAD': unknown revision".into(),
    };
    assert!(!error_mentions_git_lfs(&unrelated));
}

#[test]
fn repo_uses_git_lfs_detects_gitattributes_info_attributes_and_lfs_dir() {
    let repo = TestRepo::new(false);
    let ctx = RepoContext::open(&repo.0).unwrap();

    // Plain repo does not use Git LFS.
    assert!(!repo_uses_git_lfs(&ctx.work_dir));

    // Commented out filter=lfs in .gitattributes should not trigger.
    std::fs::write(
        ctx.work_dir.join(".gitattributes"),
        "# *.bin filter=lfs diff=lfs merge=lfs -text\n*.txt text=auto\n",
    )
    .unwrap();
    assert!(!repo_uses_git_lfs(&ctx.work_dir));

    // Active filter=lfs in .gitattributes triggers detection.
    std::fs::write(
        ctx.work_dir.join(".gitattributes"),
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    assert!(repo_uses_git_lfs(&ctx.work_dir));

    // Removing .gitattributes clears it; .git/info/attributes triggers it.
    std::fs::remove_file(ctx.work_dir.join(".gitattributes")).unwrap();
    assert!(!repo_uses_git_lfs(&ctx.work_dir));
    std::fs::create_dir_all(ctx.git_dir.join("info")).unwrap();
    std::fs::write(ctx.git_dir.join("info/attributes"), "*.psd filter=lfs\n").unwrap();
    assert!(repo_uses_git_lfs(&ctx.work_dir));

    // Removing info/attributes clears it; .git/lfs directory triggers it.
    std::fs::remove_file(ctx.git_dir.join("info/attributes")).unwrap();
    assert!(!repo_uses_git_lfs(&ctx.work_dir));
    std::fs::create_dir_all(ctx.git_dir.join("lfs")).unwrap();
    assert!(repo_uses_git_lfs(&ctx.work_dir));
}

#[test]
fn fetch_all_and_background_fetch_sync_initialized_submodules_in_main_and_linked_worktrees() {
    let cli = GitCli::default();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "githunk-worktree-sub-fetch-{}-{nonce}",
        std::process::id()
    ));
    let sub_seed = root.join("sub-seed");
    let sub_bare = root.join("sub.git");
    let parent_seed = root.join("parent-seed");
    let parent_bare = root.join("parent.git");
    let local_main = root.join("local-main");
    let linked_wt = root.join("local-wt");
    std::fs::create_dir_all(&sub_seed).unwrap();
    std::fs::create_dir_all(&parent_seed).unwrap();

    // 1. Create submodule bare remote and seed commit.
    cli.run(&sub_seed, &["init", "-q", "-b", "main"]).unwrap();
    cli.run(&sub_seed, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&sub_seed, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&sub_seed, &["config", "commit.gpgsign", "false"])
        .unwrap();
    std::fs::write(sub_seed.join("lib.txt"), "v1\n").unwrap();
    cli.run(&sub_seed, &["add", "lib.txt"]).unwrap();
    cli.run(&sub_seed, &["commit", "-qm", "sub v1"]).unwrap();
    cli.run(
        &root,
        &[
            "clone",
            "--bare",
            "-q",
            sub_seed.to_str().unwrap(),
            sub_bare.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(
        &sub_seed,
        &["remote", "add", "origin", sub_bare.to_str().unwrap()],
    )
    .unwrap();

    // 2. Create parent repo with an initialized submodule (`vendor/lib`) and push to bare parent.
    cli.run(&parent_seed, &["init", "-q", "-b", "main"])
        .unwrap();
    cli.run(&parent_seed, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&parent_seed, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&parent_seed, &["config", "commit.gpgsign", "false"])
        .unwrap();
    std::fs::write(parent_seed.join("README.md"), "parent\n").unwrap();
    cli.run(&parent_seed, &["add", "README.md"]).unwrap();
    cli.run(&parent_seed, &["commit", "-qm", "parent init"])
        .unwrap();
    cli.run(
        &parent_seed,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub_bare.to_str().unwrap(),
            "vendor/lib",
        ],
    )
    .unwrap();
    cli.run(&parent_seed, &["commit", "-qm", "add submodule"])
        .unwrap();
    cli.run(
        &root,
        &[
            "clone",
            "--bare",
            "-q",
            parent_seed.to_str().unwrap(),
            parent_bare.to_str().unwrap(),
        ],
    )
    .unwrap();

    // 3. Clone main worktree with submodules, then create a linked worktree and init its submodule.
    cli.run(
        &root,
        &[
            "-c",
            "protocol.file.allow=always",
            "clone",
            "--recurse-submodules",
            "-q",
            parent_bare.to_str().unwrap(),
            local_main.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(
        &local_main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feat/wt",
            linked_wt.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(
        &linked_wt,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "--init",
            "--",
            "vendor/lib",
        ],
    )
    .unwrap();

    // Also add an uninitialized `.gitmodules` entry in linked_wt to verify it is safely skipped.
    let uninit_sub = linked_wt.join("vendor/uninit");
    std::fs::create_dir_all(&uninit_sub).unwrap();
    let existing_gm = std::fs::read_to_string(linked_wt.join(".gitmodules")).unwrap();
    std::fs::write(
        linked_wt.join(".gitmodules"),
        format!(
            "{existing_gm}\n[submodule \"vendor/uninit\"]\n\tpath = vendor/uninit\n\turl = {}\n",
            sub_bare.to_str().unwrap()
        ),
    )
    .unwrap();

    let main_ctx = RepoContext::open(&local_main).unwrap();
    let linked_ctx = RepoContext::open(&linked_wt).unwrap();
    assert!(repo_has_fetchable_submodules(&main_ctx));
    assert!(repo_has_fetchable_submodules(&linked_ctx));

    // 4. Advance submodule remote to v2 and run `fetch_all` from the linked worktree.
    std::fs::write(sub_seed.join("lib.txt"), "v2\n").unwrap();
    cli.run(&sub_seed, &["add", "lib.txt"]).unwrap();
    cli.run(&sub_seed, &["commit", "-qm", "sub v2"]).unwrap();
    cli.run(&sub_seed, &["push", "-q", "origin", "main"])
        .unwrap();
    let sub_v2 = String::from_utf8(
        cli.output(&sub_seed, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    fetch_all(&cli, &linked_ctx).unwrap();
    let linked_sub_remote_head = String::from_utf8(
        cli.output(
            &linked_wt.join("vendor/lib"),
            &["rev-parse", "refs/remotes/origin/main"],
            None,
        )
        .unwrap()
        .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    assert_eq!(linked_sub_remote_head, sub_v2);

    // 5. Advance submodule remote to v3 and remove parent's `origin` remote in `local_main`
    //    to verify `fetch_all_background` still fetches the initialized submodule.
    std::fs::write(sub_seed.join("lib.txt"), "v3\n").unwrap();
    cli.run(&sub_seed, &["add", "lib.txt"]).unwrap();
    cli.run(&sub_seed, &["commit", "-qm", "sub v3"]).unwrap();
    cli.run(&sub_seed, &["push", "-q", "origin", "main"])
        .unwrap();
    let sub_v3 = String::from_utf8(
        cli.output(&sub_seed, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    cli.run(&local_main, &["remote", "remove", "origin"])
        .unwrap();
    assert!(!repo_has_remotes(&main_ctx));
    assert!(repo_has_fetchable_submodules(&main_ctx));
    fetch_all_background(&cli, &main_ctx).unwrap();
    let main_sub_remote_head = String::from_utf8(
        cli.output(
            &local_main.join("vendor/lib"),
            &["rev-parse", "refs/remotes/origin/main"],
            None,
        )
        .unwrap()
        .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    assert_eq!(main_sub_remote_head, sub_v3);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn classify_worktree_removal_blocker_recognizes_changes_and_submodules() {
    let dirty_err = CliError::Failed {
        program: "git".to_string(),
        status: std::process::ExitStatus::default(),
        stderr: "fatal: '/tmp/wt' contains modified or untracked files, use --force to delete it"
            .to_string(),
    };
    assert_eq!(
        classify_worktree_removal_blocker(&dirty_err),
        Some(WorktreeRemovalBlocker::Changes)
    );

    let submodule_err = CliError::Failed {
        program: "git".to_string(),
        status: std::process::ExitStatus::default(),
        stderr: "fatal: working trees containing submodules cannot be moved or removed".to_string(),
    };
    assert_eq!(
        classify_worktree_removal_blocker(&submodule_err),
        Some(WorktreeRemovalBlocker::Submodules)
    );

    let other_err = CliError::Failed {
        program: "git".to_string(),
        status: std::process::ExitStatus::default(),
        stderr: "fatal: '/tmp/wt' is not a working tree".to_string(),
    };
    assert_eq!(classify_worktree_removal_blocker(&other_err), None);
}

#[test]
fn remove_worktree_requires_force_when_dirty_and_force_removes_it() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = context(&repo);
    let head_oid = head(&repo, &cli);

    let worktree_path = repo.0.parent().unwrap().join("wt-dirty-remove");
    add_worktree(
        &cli,
        &context,
        &worktree_path,
        Some("feature/dirty"),
        &head_oid,
    )
    .unwrap();
    assert!(worktree_path.exists());

    std::fs::write(worktree_path.join("untracked.txt"), "dirty\n").unwrap();

    let err = remove_worktree(&cli, &context, &worktree_path).unwrap_err();
    assert_eq!(
        classify_worktree_removal_blocker(&err),
        Some(WorktreeRemovalBlocker::Changes)
    );
    assert!(worktree_path.exists());

    remove_worktree_force(&cli, &context, &worktree_path).unwrap();
    assert!(!worktree_path.exists());

    let _ = std::fs::remove_dir_all(&worktree_path);
}

#[test]
fn merge_branch_always_creates_merge_commit_without_fast_forward() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let base_branch = String::from_utf8_lossy(
        &cli.output(&repo.0, &["rev-parse", "--abbrev-ref", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();
    let base_oid = head(&repo, &cli);

    cli.run(&repo.0, &["checkout", "-b", "feature/no-ff"])
        .unwrap();
    std::fs::write(repo.0.join("feature.txt"), "hello\n").unwrap();
    cli.run(&repo.0, &["add", "feature.txt"]).unwrap();
    cli.run(&repo.0, &["commit", "-m", "feat: add feature"])
        .unwrap();
    let feature_oid = head(&repo, &cli);

    cli.run(&repo.0, &["checkout", &base_branch]).unwrap();
    assert_eq!(head(&repo, &cli), base_oid);

    merge_branch(&cli, &ctx, "feature/no-ff").unwrap();

    let merged_oid = head(&repo, &cli);
    assert_ne!(merged_oid, base_oid);
    assert_ne!(
        merged_oid, feature_oid,
        "merge_branch must create a merge commit instead of fast-forwarding"
    );
    let parents_out = cli
        .output(&repo.0, &["rev-list", "--parents", "-n", "1", "HEAD"], None)
        .unwrap();
    let parents: Vec<String> = String::from_utf8_lossy(&parents_out.stdout)
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect();
    assert_eq!(parents, vec![base_oid, feature_oid]);
}

#[cfg(unix)]
struct TempDirGuard(PathBuf);

#[cfg(unix)]
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn setup_parent_with_submodules(
    cli: &GitCli,
    root: &Path,
    count: usize,
    upload_pack_for_idx: impl Fn(usize) -> PathBuf,
) -> (PathBuf, Vec<(String, String)>) {
    let parent = root.join("parent");
    std::fs::create_dir_all(&parent).unwrap();
    cli.run(&parent, &["init", "-q", "-b", "main"]).unwrap();
    cli.run(&parent, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&parent, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&parent, &["config", "commit.gpgsign", "false"])
        .unwrap();
    std::fs::write(parent.join("README.md"), "parent\n").unwrap();
    cli.run(&parent, &["add", "README.md"]).unwrap();
    cli.run(&parent, &["commit", "-qm", "parent init"]).unwrap();

    let mut sub_seeds = Vec::new();
    for idx in 0..count {
        let seed = root.join(format!("sub-seed-{idx}"));
        let bare = root.join(format!("sub-{idx}.git"));
        std::fs::create_dir_all(&seed).unwrap();
        cli.run(&seed, &["init", "-q", "-b", "main"]).unwrap();
        cli.run(&seed, &["config", "user.name", "GitHunk Test"])
            .unwrap();
        cli.run(&seed, &["config", "user.email", "test@example.com"])
            .unwrap();
        cli.run(&seed, &["config", "commit.gpgsign", "false"])
            .unwrap();
        std::fs::write(seed.join("lib.txt"), format!("v1-{idx}\n")).unwrap();
        cli.run(&seed, &["add", "lib.txt"]).unwrap();
        cli.run(&seed, &["commit", "-qm", "sub v1"]).unwrap();
        cli.run(
            root,
            &[
                "clone",
                "--bare",
                "-q",
                seed.to_str().unwrap(),
                bare.to_str().unwrap(),
            ],
        )
        .unwrap();
        cli.run(&seed, &["remote", "add", "origin", bare.to_str().unwrap()])
            .unwrap();

        let rel_path = format!("vendor/sub-{idx}");
        cli.run(
            &parent,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "-q",
                bare.to_str().unwrap(),
                &rel_path,
            ],
        )
        .unwrap();
        let wrapper = upload_pack_for_idx(idx);
        cli.run(
            &parent.join(&rel_path),
            &[
                "config",
                "remote.origin.uploadpack",
                wrapper.to_str().unwrap(),
            ],
        )
        .unwrap();
        sub_seeds.push((seed, rel_path));
    }
    cli.run(&parent, &["commit", "-qm", "add submodules"])
        .unwrap();

    let mut expected_v2 = Vec::new();
    for (idx, (seed, rel_path)) in sub_seeds.iter().enumerate() {
        std::fs::write(seed.join("lib.txt"), format!("v2-{idx}\n")).unwrap();
        cli.run(seed, &["add", "lib.txt"]).unwrap();
        cli.run(seed, &["commit", "-qm", "sub v2"]).unwrap();
        cli.run(seed, &["push", "-q", "origin", "main"]).unwrap();
        let oid = String::from_utf8(
            cli.output(seed, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        expected_v2.push((rel_path.clone(), oid));
    }

    (parent, expected_v2)
}

#[cfg(unix)]
#[test]
fn fetch_all_background_fetches_multiple_submodules_in_parallel() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    let cli = GitCli::default();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = TempDirGuard(std::env::temp_dir().join(format!(
        "githunk-parallel-sub-fetch-{}-{nonce}",
        std::process::id()
    )));
    std::fs::create_dir_all(&root.0).unwrap();

    let active_dir = root.0.join("active");
    let max_file = root.0.join("max_concurrent");
    let lock_dir = root.0.join("counter.lock");
    std::fs::create_dir_all(&active_dir).unwrap();
    std::fs::write(&max_file, "0\n").unwrap();

    // Wrapper that records actual observed peak concurrency via an atomic
    // lock directory instead of asserting against a fragile wall-clock bound.
    let delayed_upload_pack = root.0.join("delayed-upload-pack.sh");
    let script = format!(
        r#"#!/bin/sh
MARKER="{active}/$$"
touch "$MARKER"
while ! mkdir "{lock}" 2>/dev/null; do sleep 0.01; done
CUR=$(ls -1 "{active}" | wc -l | tr -d ' ')
PREV=$(cat "{max}")
if [ "$CUR" -gt "$PREV" ]; then
    echo "$CUR" > "{max}"
fi
rmdir "{lock}"
sleep 0.3
rm -f "$MARKER"
exec git-upload-pack "$@"
"#,
        active = active_dir.display(),
        lock = lock_dir.display(),
        max = max_file.display(),
    );
    std::fs::write(&delayed_upload_pack, script).unwrap();
    std::fs::set_permissions(
        &delayed_upload_pack,
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();

    let (parent, expected_v2) =
        setup_parent_with_submodules(&cli, &root.0, 3, |_| delayed_upload_pack.clone());

    let parent_ctx = RepoContext::open(&parent).unwrap();
    fetch_all_background_with_timeout(&cli, &parent_ctx, Duration::from_secs(10), None).unwrap();

    for (rel_path, expected_oid) in expected_v2 {
        let fetched_oid = String::from_utf8(
            cli.output(
                &parent.join(&rel_path),
                &["rev-parse", "refs/remotes/origin/main"],
                None,
            )
            .unwrap()
            .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        assert_eq!(
            fetched_oid, expected_oid,
            "submodule {rel_path} should have fetched v2"
        );
    }

    let max_concurrent: usize = std::fs::read_to_string(&max_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        max_concurrent >= 2,
        "expected concurrent submodule background fetches (peak >= 2), observed peak={max_concurrent}"
    );
}

#[cfg(unix)]
#[test]
fn fetch_all_fetches_multiple_submodules_in_parallel_without_straggler_blocking() {
    use std::os::unix::fs::PermissionsExt;

    let cli = GitCli::default();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = TempDirGuard(std::env::temp_dir().join(format!(
        "githunk-parallel-fg-sub-fetch-{}-{nonce}",
        std::process::id()
    )));
    std::fs::create_dir_all(&root.0).unwrap();

    let sub0_done = root.0.join("sub0.done");
    let sub3_started_before_sub0_done = root.0.join("sub3.before_sub0_done");

    let slow_sub0 = root.0.join("slow-sub0.sh");
    std::fs::write(
        &slow_sub0,
        format!(
            r#"#!/bin/sh
i=0
while [ ! -f "{gate}" ] && [ "$i" -lt 250 ]; do
    sleep 0.02
    i=$((i + 1))
done
touch "{done}"
exec git-upload-pack "$@"
"#,
            gate = sub3_started_before_sub0_done.display(),
            done = sub0_done.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&slow_sub0, std::fs::Permissions::from_mode(0o755)).unwrap();

    let fast_sub = root.0.join("fast-sub.sh");
    std::fs::write(&fast_sub, "#!/bin/sh\nexec git-upload-pack \"$@\"\n").unwrap();
    std::fs::set_permissions(&fast_sub, std::fs::Permissions::from_mode(0o755)).unwrap();

    let sub3_probe = root.0.join("sub3-probe.sh");
    std::fs::write(
        &sub3_probe,
        format!(
            "#!/bin/sh\nif [ ! -f \"{}\" ]; then\n  touch \"{}\"\nfi\nexec git-upload-pack \"$@\"\n",
            sub0_done.display(),
            sub3_started_before_sub0_done.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&sub3_probe, std::fs::Permissions::from_mode(0o755)).unwrap();

    // 4 submodules: sub-0 is a slow straggler; sub-1 & sub-2 finish quickly so a
    // freed worker slot must immediately pick up sub-3 before sub-0 completes.
    let (parent, expected_v2) = setup_parent_with_submodules(&cli, &root.0, 4, |idx| match idx {
        0 => slow_sub0.clone(),
        3 => sub3_probe.clone(),
        _ => fast_sub.clone(),
    });

    let parent_ctx = RepoContext::open(&parent).unwrap();
    fetch_all(&cli, &parent_ctx).unwrap();

    for (rel_path, expected_oid) in expected_v2 {
        let fetched_oid = String::from_utf8(
            cli.output(
                &parent.join(&rel_path),
                &["rev-parse", "refs/remotes/origin/main"],
                None,
            )
            .unwrap()
            .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        assert_eq!(
            fetched_oid, expected_oid,
            "submodule {rel_path} should have fetched v2"
        );
    }

    assert!(
        sub3_started_before_sub0_done.exists(),
        "expected sub-3 to start on a freed worker slot before slow sub-0 finished"
    );
}
