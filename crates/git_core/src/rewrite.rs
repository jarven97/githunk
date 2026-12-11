//! History rewriting: editing, dropping and reordering commits.
//!
//! All three operations are one `git rebase -i` whose todo list GitHunk writes
//! itself. Driving the sequence view directly (instead of opening an editor)
//! keeps the operation reproducible and lets the log record exactly what was
//! asked for. A rebase that stops on a conflict leaves the repository mid-way;
//! [`abort_rebase`] is the escape hatch the UI offers in that state.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rewrite {
    /// Replaces the commit message, keeping the tree and the parents.
    Message,
    /// Removes the commit from the history.
    Drop,
    /// Swaps the commit with its parent, so it moves one step away from HEAD.
    MoveDown,
}

#[derive(Debug, thiserror::Error)]
pub enum RewriteError {
    #[error(transparent)]
    Cli(#[from] CliError),
    #[error("cannot rewrite a merge commit")]
    MergeCommit,
    #[error("this commit has no parent to move past")]
    RootCommit,
    #[error("this commit is not part of the checked out history")]
    Unreachable,
    #[error("history rewriting failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Rewrites the history that contains `oid`, which must be reachable from HEAD.
pub fn rewrite(
    cli: &GitCli,
    context: &RepoContext,
    oid: &str,
    operation: Rewrite,
    message: Option<&str>,
) -> Result<(), RewriteError> {
    if !is_merge_free(cli, context, oid)? {
        return Err(RewriteError::MergeCommit);
    }
    let parent = first_parent(cli, context, oid)?;
    // The todo has to start at the commit before the earliest one touched: for a
    // move that is the grandparent, because the parent takes part in the swap.
    // No grandparent means the parent is the root commit, so the rebase has to
    // cover the whole history.
    let base = match operation {
        Rewrite::MoveDown => {
            let parent = parent.ok_or(RewriteError::RootCommit)?;
            first_parent(cli, context, &parent)?
        }
        Rewrite::Message | Rewrite::Drop => parent,
    };
    let range = match &base {
        Some(base) => Some((resolve(cli, context, base)?, format!("{base}..HEAD"))),
        None => None,
    };
    let commits = commits_in(
        cli,
        context,
        range.as_ref().map(|(_, range)| range.as_str()),
    )?;
    if !commits.iter().any(|commit| commit.as_str() == oid) {
        // The commit sits on a branch that is not part of the checked out
        // history; rebasing HEAD cannot reach it.
        return Err(RewriteError::Unreachable);
    }
    if has_merges(
        cli,
        context,
        range.as_ref().map(|(_, range)| range.as_str()),
    )? {
        return Err(RewriteError::MergeCommit);
    }
    let todo = todo_for(&commits, oid, operation);
    let directory = scratch_dir()?;
    let todo_path = directory.join("todo");
    std::fs::write(&todo_path, todo.join("\n") + "\n")?;
    let message_path = directory.join("message");
    if let Some(message) = message {
        std::fs::write(&message_path, message)?;
    }
    let sequence_editor = script(&directory, "sequence-editor", &todo_path)?;
    let commit_editor = script(&directory, "commit-editor", &message_path)?;
    let to_env = |path: &Path| path.to_string_lossy().replace('\\', "/");
    let mut args = vec!["rebase".to_string(), "-i".into(), "--autostash".into()];
    match &range {
        Some((base, _)) => args.push(base.clone()),
        None => args.push("--root".into()),
    }
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let result = cli.run_with_environment(
        &context.work_dir,
        &args,
        &[
            ("GIT_SEQUENCE_EDITOR", to_env(&sequence_editor).as_str()),
            ("GIT_EDITOR", to_env(&commit_editor).as_str()),
        ],
    );
    let _ = std::fs::remove_dir_all(&directory);
    result.map_err(RewriteError::Cli)
}

/// Rewrites the todo list Git prepared so it matches what the user asked for.
fn todo_for(commits: &[String], oid: &str, operation: Rewrite) -> Vec<String> {
    let mut lines = commits
        .iter()
        .map(|commit| {
            let verb = match operation {
                Rewrite::Message if commit.as_str() == oid => "reword",
                Rewrite::Drop if commit.as_str() == oid => "drop",
                _ => "pick",
            };
            format!("{verb} {commit}")
        })
        .collect::<Vec<_>>();
    if operation == Rewrite::MoveDown
        && let Some(index) = commits.iter().position(|commit| commit.as_str() == oid)
        && index > 0
    {
        lines.swap(index, index - 1);
    }
    lines
}

fn is_merge_free(cli: &GitCli, context: &RepoContext, oid: &str) -> Result<bool, CliError> {
    let output = cli.output(
        &context.work_dir,
        &["rev-list", "--parents", "-n", "1", oid],
        None,
    )?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .skip(1)
        .count()
        <= 1)
}

fn first_parent(
    cli: &GitCli,
    context: &RepoContext,
    oid: &str,
) -> Result<Option<String>, CliError> {
    let output = cli.output(
        &context.work_dir,
        &["rev-list", "--parents", "-n", "1", oid],
        None,
    )?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .nth(1)
        .map(str::to_owned))
}

fn resolve(cli: &GitCli, context: &RepoContext, reference: &str) -> Result<String, CliError> {
    let output = cli.output(
        &context.work_dir,
        &["rev-parse", "--verify", reference],
        None,
    )?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn commits_in(
    cli: &GitCli,
    context: &RepoContext,
    range: Option<&str>,
) -> Result<Vec<String>, CliError> {
    let output = cli.output(
        &context.work_dir,
        &match range {
            Some(range) => vec!["rev-list", "--reverse", "--topo-order", range],
            None => vec!["rev-list", "--reverse", "--topo-order", "HEAD"],
        },
        None,
    )?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect())
}

fn has_merges(cli: &GitCli, context: &RepoContext, range: Option<&str>) -> Result<bool, CliError> {
    let output = cli.output(
        &context.work_dir,
        &match range {
            Some(range) => vec!["rev-list", "--merges", range],
            None => vec!["rev-list", "--merges", "HEAD"],
        },
        None,
    )?;
    Ok(!String::from_utf8_lossy(&output.stdout).trim().is_empty())
}

/// Whether a rewrite stopped part-way and is waiting for the user.
pub fn rebase_in_progress(context: &RepoContext) -> bool {
    ["rebase-merge", "rebase-apply"]
        .iter()
        .any(|name| context.git_dir.join(name).exists())
}

pub fn abort_rebase(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["rebase", "--abort"])
}

fn scratch_dir() -> std::io::Result<PathBuf> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("githunk-rewrite-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

/// A sequence editor that replaces Git's todo list with `source` verbatim, so
/// no interactive editor has to run.
fn script(directory: &Path, name: &str, source: &Path) -> std::io::Result<PathBuf> {
    let contents = source.to_string_lossy().replace('\\', "/");
    #[cfg(target_os = "windows")]
    {
        let path = directory.join(format!("{name}.cmd"));
        let mut file = std::fs::File::create(&path)?;
        writeln!(file, "@echo off")?;
        writeln!(file, "copy /y \"{contents}\" \"%~1\" >nul")?;
        return Ok(path);
    }
    #[cfg(not(target_os = "windows"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = directory.join(name);
        let mut file = std::fs::File::create(&path)?;
        writeln!(file, "#!/bin/sh")?;
        writeln!(file, "cat \"{contents}\" > \"$1\"")?;
        drop(file);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestRepo(PathBuf);

    impl TestRepo {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "githunk-rewrite-test-{}-{nonce}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            let cli = GitCli::default();
            cli.run(&path, &["init", "-q", "-b", "main"]).unwrap();
            cli.run(&path, &["config", "user.name", "Test"]).unwrap();
            cli.run(&path, &["config", "user.email", "test@example.com"])
                .unwrap();
            cli.run(&path, &["config", "commit.gpgsign", "false"])
                .unwrap();
            Self(path)
        }

        fn commit(&self, name: &str, contents: &str) -> String {
            let cli = GitCli::default();
            std::fs::write(self.0.join(name), contents).unwrap();
            cli.run(&self.0, &["add", name]).unwrap();
            cli.run(&self.0, &["commit", "-qm", contents]).unwrap();
            cli.output(&self.0, &["rev-parse", "HEAD"], None)
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                .unwrap()
        }

        fn subject(&self, reference: &str) -> String {
            GitCli::default()
                .output(&self.0, &["log", "-1", "--format=%s", reference], None)
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                .unwrap()
        }

        fn context(&self) -> RepoContext {
            RepoContext::open(&self.0).unwrap()
        }
    }

    impl Drop for TestRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn edits_the_message_of_an_older_commit_and_replays_its_descendants() {
        let repo = TestRepo::new();
        let target = repo.commit("a.txt", "first");
        repo.commit("b.txt", "second");
        let context = repo.context();
        let cli = GitCli::default();

        rewrite(&cli, &context, &target, Rewrite::Message, Some("rewritten")).unwrap();

        assert_eq!(repo.subject("HEAD~1"), "rewritten");
        assert_eq!(repo.subject("HEAD"), "second");
        assert!(repo.0.join("b.txt").exists());
    }

    #[test]
    fn drops_a_commit_without_losing_the_ones_after_it() {
        let repo = TestRepo::new();
        repo.commit("a.txt", "first");
        let target = repo.commit("b.txt", "second");
        repo.commit("c.txt", "third");
        let context = repo.context();
        let cli = GitCli::default();

        rewrite(&cli, &context, &target, Rewrite::Drop, None).unwrap();

        assert_eq!(repo.subject("HEAD~1"), "first");
        assert_eq!(repo.subject("HEAD"), "third");
        assert!(!repo.0.join("b.txt").exists());
        assert!(repo.0.join("c.txt").exists());
    }

    #[test]
    fn moves_a_commit_one_step_away_from_head() {
        let repo = TestRepo::new();
        repo.commit("a.txt", "first");
        repo.commit("b.txt", "second");
        let target = repo.commit("c.txt", "third");
        let context = repo.context();
        let cli = GitCli::default();

        rewrite(&cli, &context, &target, Rewrite::MoveDown, None).unwrap();

        assert_eq!(repo.subject("HEAD~1"), "third");
        assert_eq!(repo.subject("HEAD"), "second");
    }

    #[test]
    fn refuses_to_move_the_root_commit() {
        let repo = TestRepo::new();
        let target = repo.commit("a.txt", "first");
        let context = repo.context();
        let error = rewrite(
            &GitCli::default(),
            &context,
            &target,
            Rewrite::MoveDown,
            None,
        )
        .unwrap_err();
        assert!(matches!(error, RewriteError::RootCommit));
    }

    #[test]
    fn builds_a_todo_that_swaps_the_commit_with_its_parent() {
        let commits = ["a", "b", "c"].map(str::to_owned);
        assert_eq!(
            todo_for(&commits, "c", Rewrite::MoveDown),
            ["pick a", "pick c", "pick b"]
        );
        assert_eq!(
            todo_for(&commits, "b", Rewrite::Drop),
            ["pick a", "drop b", "pick c"]
        );
        assert_eq!(
            todo_for(&commits, "a", Rewrite::Message),
            ["reword a", "pick b", "pick c"]
        );
    }
}
