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

/// Deletes a local branch.
///
/// `-D` rather than `-d`: the user picks the branch from the commit it points
/// at, and GitHunk has already excluded the checked out branch, so a branch
/// that is merely unmerged is still what was asked for.
pub fn delete_branch(cli: &GitCli, context: &RepoContext, name: &str) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["branch", "-D", "--", name])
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

/// Checks out an existing branch by name, as opposed to detaching at a commit.
pub fn checkout_branch(cli: &GitCli, context: &RepoContext, branch: &str) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["switch", "--", branch])
}

/// Checks out a local branch corresponding to `remote_branch`, creating and
/// tracking it first when `create_tracking` is set.
pub fn checkout_remote_branch(
    cli: &GitCli,
    context: &RepoContext,
    remote_branch: &str,
    local_branch: &str,
    create_tracking: bool,
) -> Result<(), CliError> {
    if !create_tracking {
        return checkout_branch(cli, context, local_branch);
    }
    cli.run(
        &context.work_dir,
        &["check-ref-format", "--branch", local_branch],
    )?;
    let remote_ref = format!("refs/remotes/{remote_branch}");
    cli.run(
        &context.work_dir,
        &["switch", "-c", local_branch, "--track", &remote_ref],
    )
}

/// Fast-forward only: a branch the user did not ask to merge must never grow a
/// merge commit behind their back.
pub fn pull(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["pull", "--ff-only"])
}

pub fn push(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["push"])
}

pub fn set_upstream(
    cli: &GitCli,
    context: &RepoContext,
    tracking: &str,
    branch: &str,
) -> Result<(), CliError> {
    cli.run(
        &context.work_dir,
        &[
            "branch",
            format!("--set-upstream-to={tracking}").as_str(),
            branch,
        ],
    )
}

pub fn rename_branch(
    cli: &GitCli,
    context: &RepoContext,
    from: &str,
    to: &str,
) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["check-ref-format", "--branch", to])?;
    cli.run(&context.work_dir, &["branch", "-m", from, to])
}

/// Deletes the branch on the remote. Separators are refused by
/// `check-ref-format`, so a branch name cannot smuggle in another argument.
pub fn delete_remote_branch(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    branch: &str,
) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["check-ref-format", "--branch", branch])?;
    cli.run(&context.work_dir, &["push", remote, "--delete", branch])
}

/// Adds a linked worktree at `path`. Without a branch name the new worktree is
/// detached at `start`, which is what "from this commit" means.
pub fn add_worktree(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
    branch: Option<&str>,
    start: &str,
) -> Result<(), CliError> {
    let path = path.as_os_str();
    match branch {
        Some(branch) => {
            cli.run(&context.work_dir, &["check-ref-format", "--branch", branch])?;
            cli.run(
                &context.work_dir,
                &[
                    OsStr::new("worktree"),
                    OsStr::new("add"),
                    OsStr::new("-b"),
                    OsStr::new(branch),
                    path,
                    OsStr::new(start),
                ],
            )
        }
        None => cli.run(
            &context.work_dir,
            &[
                OsStr::new("worktree"),
                OsStr::new("add"),
                OsStr::new("--detach"),
                path,
                OsStr::new(start),
            ],
        ),
    }
}

/// Applies a patch to the working tree without touching the index or HEAD.
pub fn apply_patch(cli: &GitCli, context: &RepoContext, patch: &[u8]) -> Result<(), CliError> {
    cli.output(&context.work_dir, &["apply", "-"], Some(patch))
        .map(|_| ())
}

fn invalid_remote_input(message: &str) -> CliError {
    CliError::Output {
        program: "git remote".to_owned(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidInput, message),
    }
}

fn validate_remote_name(cli: &GitCli, context: &RepoContext, name: &str) -> Result<(), CliError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed != name {
        return Err(invalid_remote_input(
            "remote name cannot be empty or have leading/trailing whitespace",
        ));
    }
    if name.starts_with('-') || name.chars().any(char::is_whitespace) {
        return Err(invalid_remote_input(
            "remote name cannot start with '-' or contain whitespace",
        ));
    }
    let synthetic_ref = format!("refs/remotes/{name}/HEAD");
    cli.run(
        &context.work_dir,
        &["check-ref-format", synthetic_ref.as_str()],
    )
}

fn validate_remote_url(url: &str) -> Result<(), CliError> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(invalid_remote_input("remote URL cannot be empty"));
    }
    if trimmed.starts_with('-') {
        return Err(invalid_remote_input("remote URL cannot start with '-'"));
    }
    Ok(())
}

pub fn fetch_remote(cli: &GitCli, context: &RepoContext, name: &str) -> Result<(), CliError> {
    validate_remote_name(cli, context, name)?;
    cli.run(&context.work_dir, &["fetch", "--prune", "--", name])
}

pub fn add_remote(
    cli: &GitCli,
    context: &RepoContext,
    name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
) -> Result<(), CliError> {
    validate_remote_name(cli, context, name)?;
    validate_remote_url(fetch_url)?;
    let fetch_url = fetch_url.trim();
    let push_url = push_url.map(str::trim).filter(|value| !value.is_empty());
    if let Some(push_url) = push_url {
        validate_remote_url(push_url)?;
    }
    cli.run(&context.work_dir, &["remote", "add", name, fetch_url])?;
    if let Some(push_url) = push_url
        && push_url != fetch_url
    {
        cli.run(
            &context.work_dir,
            &["remote", "set-url", "--push", name, push_url],
        )?;
    }
    Ok(())
}

pub fn edit_remote(
    cli: &GitCli,
    context: &RepoContext,
    current_name: &str,
    new_name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
) -> Result<(), CliError> {
    validate_remote_name(cli, context, current_name)?;
    validate_remote_name(cli, context, new_name)?;
    validate_remote_url(fetch_url)?;
    let fetch_url = fetch_url.trim();
    let push_url = push_url.map(str::trim).filter(|value| !value.is_empty());
    if let Some(push_url) = push_url {
        validate_remote_url(push_url)?;
    }
    if current_name != new_name {
        cli.run(
            &context.work_dir,
            &["remote", "rename", current_name, new_name],
        )?;
    }
    cli.run(
        &context.work_dir,
        &["remote", "set-url", new_name, fetch_url],
    )?;
    if let Some(push_url) = push_url
        && push_url != fetch_url
    {
        cli.run(
            &context.work_dir,
            &["remote", "set-url", "--push", new_name, push_url],
        )?;
    } else {
        let key = format!("remote.{new_name}.pushurl");
        let unset = cli.output_unchecked(
            &context.work_dir,
            &["config", "--unset-all", key.as_str()],
            None,
        )?;
        // `git config --unset-all` exits with 5 when the key does not exist.
        if !unset.status.success() && unset.status.code() != Some(5) {
            return Err(CliError::Failed {
                program: format!("git config --unset-all {key}"),
                status: unset.status,
                stderr: String::from_utf8_lossy(&unset.stderr).into_owned(),
            });
        }
    }
    Ok(())
}

pub fn remove_remote(cli: &GitCli, context: &RepoContext, name: &str) -> Result<(), CliError> {
    validate_remote_name(cli, context, name)?;
    cli.run(&context.work_dir, &["remote", "remove", name])
}

#[cfg(test)]
mod tests {
    use super::*;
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
        cli.run(&repo.0, &["init", "-q", "--bare", path.to_str().unwrap()])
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
            &["init", "-q", "--bare", bare_path.to_str().unwrap()],
        )
        .unwrap();
        cli.run(
            &repo.0,
            &["init", "-q", "--bare", second_bare.to_str().unwrap()],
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
        assert_eq!(fetched.remote_branches, ["origin/main"]);

        // Rename remote, update fetch URL, and clear push URL.
        edit_remote(&cli, &context, "origin", "upstream", second_url, None).unwrap();
        let edited = crate::load_snapshot(&repo.0, &cli).unwrap();
        assert_eq!(edited.remotes.len(), 1);
        assert_eq!(edited.remotes[0].name, "upstream");
        assert_eq!(edited.remotes[0].fetch_url, second_url);
        assert_eq!(edited.remotes[0].push_url, None);
        assert_eq!(edited.remote_branches, ["upstream/main"]);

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
            &["init", "-q", "--bare", bare_path.to_str().unwrap()],
        )
        .unwrap();
        let bare_url = bare_path.to_str().unwrap();
        cli.run(&repo.0, &["remote", "add", "origin", bare_url])
            .unwrap();
        cli.run(&repo.0, &["checkout", "-q", "-b", "feature/fix-dialog-tooltip"])
            .unwrap();
        cli.run(&repo.0, &["push", "-q", "origin", "feature/fix-dialog-tooltip"])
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
        assert!(snapshot.branch_upstreams.contains(&(
            "feature/fix-dialog-tooltip".to_owned(),
            "origin/feature/fix-dialog-tooltip".to_owned()
        )));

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
}
