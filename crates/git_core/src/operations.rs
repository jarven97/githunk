use std::ffi::OsStr;
use std::path::Path;

use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;

pub fn stage_file(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("--literal-pathspecs"),
            OsStr::new("add"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )
}

pub fn unstage_file(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    let has_head = cli
        .output_unchecked(&context.work_dir, &["rev-parse", "--verify", "HEAD"], None)?
        .status
        .success();
    if has_head {
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("--literal-pathspecs"),
                OsStr::new("reset"),
                OsStr::new("--quiet"),
                OsStr::new("HEAD"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
        )
    } else {
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("--literal-pathspecs"),
                OsStr::new("rm"),
                OsStr::new("--cached"),
                OsStr::new("--quiet"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
        )
    }
}

pub fn head_commit_message(
    cli: &GitCli,
    context: &RepoContext,
) -> Result<Option<String>, CliError> {
    let head = cli.output_unchecked(
        &context.work_dir,
        &["rev-parse", "--verify", "--quiet", "HEAD"],
        None,
    )?;
    if !head.status.success() {
        return Ok(None);
    }
    let output = cli.output(
        &context.work_dir,
        &["log", "-1", "--format=%B", "HEAD"],
        None,
    )?;
    Ok(Some(
        String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_owned(),
    ))
}

fn commit_args(message: &str, no_verify: bool, amend: bool) -> Vec<&str> {
    let mut args = vec!["commit"];
    if amend {
        args.push("--amend");
    }
    if no_verify {
        args.push("--no-verify");
    }
    args.extend(["-m", message]);
    args
}

pub fn commit(
    cli: &GitCli,
    context: &RepoContext,
    message: &str,
    no_verify: bool,
    amend: bool,
) -> Result<(), CliError> {
    cli.run(&context.work_dir, &commit_args(message, no_verify, amend))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

pub fn checkout_commit(cli: &GitCli, context: &RepoContext, oid: &str) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["switch", "--detach", "--", oid])
}

pub fn create_branch(
    cli: &GitCli,
    context: &RepoContext,
    name: &str,
    oid: &str,
) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["check-ref-format", "--branch", name])?;
    cli.run(&context.work_dir, &["branch", "--", name, oid])
}

pub fn create_tag(
    cli: &GitCli,
    context: &RepoContext,
    name: &str,
    oid: &str,
    message: Option<&str>,
) -> Result<(), CliError> {
    let reference = format!("refs/tags/{name}");
    cli.run(&context.work_dir, &["check-ref-format", reference.as_str()])?;
    if let Some(message) = message {
        cli.run(
            &context.work_dir,
            &["tag", "-a", "-m", message, "--", name, oid],
        )
    } else {
        cli.run(&context.work_dir, &["tag", "--", name, oid])
    }
}

pub fn cherry_pick_commit(cli: &GitCli, context: &RepoContext, oid: &str) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["cherry-pick", "--", oid])
}

pub fn reset_commit(
    cli: &GitCli,
    context: &RepoContext,
    oid: &str,
    mode: ResetMode,
) -> Result<(), CliError> {
    let mode = match mode {
        ResetMode::Soft => "--soft",
        ResetMode::Mixed => "--mixed",
        ResetMode::Hard => "--hard",
    };
    cli.run(&context.work_dir, &["reset", mode, oid])
}

pub fn revert_commit(cli: &GitCli, context: &RepoContext, oid: &str) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["revert", "--no-edit", "--", oid])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestRepo(PathBuf);

    impl TestRepo {
        fn new(with_head: bool) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("githunk-operations-{}-{nonce}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            let cli = GitCli::default();
            cli.run(&path, &["init", "-q"]).unwrap();
            cli.run(&path, &["config", "user.name", "GitHunk Test"])
                .unwrap();
            cli.run(&path, &["config", "user.email", "test@example.com"])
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
}
