//! History rewriting: editing, dropping and reordering commits.
//!
//! All three operations are one `git rebase -i` whose todo list GitHunk writes
//! itself. Driving the sequence view directly (instead of opening an editor)
//! keeps the operation reproducible and lets the log record exactly what was
//! asked for. A rebase that stops on a conflict leaves the repository mid-way;
//! [`abort_rebase`] is the escape hatch the UI offers in that state.

pub use crate::error::RewriteError;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;

pub use githunk_core::ops::{RebaseAction, RebasePlanItem, Rewrite};

/// Loads the chronological commit list for an interactive rebase starting after
/// `base_oid` (`base_oid..HEAD`).
pub fn load_rebase_plan(
    cli: &GitCli,
    context: &RepoContext,
    base_oid: &str,
) -> Result<Vec<RebasePlanItem>, RewriteError> {
    validate_rev_arg(base_oid)?;
    let resolved_base = resolve(cli, context, base_oid)?;
    let range = format!("{resolved_base}..HEAD");
    if has_merges(cli, context, Some(&range))? {
        return Err(RewriteError::MergeCommit);
    }
    let output = cli.output(
        &context.work_dir,
        &[
            "log",
            "--reverse",
            "--topo-order",
            "--format=%H%x1f%h%x1f%an%x1f%s",
            &range,
        ],
        None,
    )?;
    let items: Vec<RebasePlanItem> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\x1f');
            let oid = parts.next()?.trim().to_owned();
            let short_oid = parts.next()?.trim().to_owned();
            let author = parts.next()?.trim().to_owned();
            let summary = parts.next()?.trim().to_owned();
            if oid.len() != 40 {
                return None;
            }
            Some(RebasePlanItem {
                oid,
                short_oid,
                summary,
                author,
                action: RebaseAction::Pick,
                new_message: None,
            })
        })
        .collect();
    if items.is_empty() {
        return Err(RewriteError::Unreachable);
    }
    Ok(items)
}

fn is_valid_rebase_oid(oid: &str) -> bool {
    (4..=40).contains(&oid.len()) && oid.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Executes a full interactive rebase plan (supporting reorder, pick, reword,
/// squash, fixup, and drop) without spawning an external interactive editor.
pub fn execute_interactive_rebase(
    cli: &GitCli,
    context: &RepoContext,
    base_oid: Option<&str>,
    plan: &[RebasePlanItem],
) -> Result<(), RewriteError> {
    if plan.is_empty() {
        return Err(RewriteError::Unreachable);
    }
    for item in plan {
        if !is_valid_rebase_oid(&item.oid) {
            return Err(RewriteError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("invalid rebase commit oid: {}", item.oid),
            )));
        }
    }
    let resolved_base = match base_oid {
        Some(base) => Some(resolve(cli, context, base)?),
        None => None,
    };
    let range = resolved_base.as_ref().map(|b| format!("{b}..HEAD"));
    if has_merges(cli, context, range.as_deref())? {
        return Err(RewriteError::MergeCommit);
    }

    let todo_lines: Vec<String> = plan
        .iter()
        .map(|item| format!("{} {}", item.action.todo_verb(), item.oid))
        .collect();

    let directory = scratch_dir()?;
    let todo_path = directory.path().join("todo");
    std::fs::write(&todo_path, todo_lines.join("\n") + "\n")?;
    let sequence_editor = script(directory.path(), "sequence-editor", &todo_path)?;

    let mut editor_messages: Vec<Option<String>> = Vec::new();
    let mut i = 0;
    while i < plan.len() {
        match plan[i].action {
            RebaseAction::Reword => {
                editor_messages.push(plan[i].new_message.clone());
                i += 1;
            }
            RebaseAction::Squash => {
                let mut group_msg = plan[i].new_message.clone();
                while i + 1 < plan.len()
                    && matches!(
                        plan[i + 1].action,
                        RebaseAction::Squash | RebaseAction::Fixup
                    )
                {
                    i += 1;
                    if plan[i].action == RebaseAction::Squash && plan[i].new_message.is_some() {
                        group_msg = plan[i].new_message.clone();
                    }
                }
                editor_messages.push(group_msg);
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    let commit_editor = sequential_message_editor(directory.path(), &editor_messages)?;

    let seq_env = format_git_editor_env_path(&sequence_editor);
    let commit_env = format_git_editor_env_path(&commit_editor);
    let mut args = vec!["rebase".to_string(), "-i".into(), "--autostash".into()];
    match &resolved_base {
        Some(base) => args.push(base.clone()),
        None => args.push("--root".into()),
    }
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    cli.run_with_rewrite_editor_env(
        &context.work_dir,
        &args,
        &[
            ("GIT_SEQUENCE_EDITOR", seq_env.as_str()),
            ("GIT_EDITOR", commit_env.as_str()),
        ],
    )
    .map_err(RewriteError::Cli)
}

pub fn continue_rebase(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run_with_rewrite_editor_env(
        &context.work_dir,
        &["rebase", "--continue"],
        &[("GIT_EDITOR", "true")],
    )
}

pub fn skip_rebase(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["rebase", "--skip"])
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
        Rewrite::Message | Rewrite::Drop | Rewrite::MoveUp => parent,
    };
    let range = match &base {
        Some(base) => Some((resolve(cli, context, base)?, format!("{base}..HEAD"))),
        None => None,
    };
    let resolved_oid = resolve(cli, context, oid)?;
    let commits = commits_in(
        cli,
        context,
        range.as_ref().map(|(_, range)| range.as_str()),
    )?;
    if !commits.iter().any(|commit| commit == &resolved_oid) {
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
    if operation == Rewrite::MoveUp {
        let index = commits
            .iter()
            .position(|commit| commit == &resolved_oid)
            .ok_or(RewriteError::Unreachable)?;
        if index + 1 >= commits.len() {
            return Err(RewriteError::HeadCommit);
        }
    }
    let todo = todo_for(&commits, &resolved_oid, operation);
    let directory = scratch_dir()?;
    let todo_path = directory.path().join("todo");
    std::fs::write(&todo_path, todo.join("\n") + "\n")?;
    let message_path = directory.path().join("message");
    if let Some(message) = message {
        std::fs::write(&message_path, message)?;
    }
    let sequence_editor = script(directory.path(), "sequence-editor", &todo_path)?;
    let commit_editor = script(directory.path(), "commit-editor", &message_path)?;
    let seq_env = format_git_editor_env_path(&sequence_editor);
    let commit_env = format_git_editor_env_path(&commit_editor);
    let mut args = vec!["rebase".to_string(), "-i".into(), "--autostash".into()];
    match &range {
        Some((base, _)) => args.push(base.clone()),
        None => args.push("--root".into()),
    }
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    cli.run_with_rewrite_editor_env(
        &context.work_dir,
        &args,
        &[
            ("GIT_SEQUENCE_EDITOR", seq_env.as_str()),
            ("GIT_EDITOR", commit_env.as_str()),
        ],
    )
    .map_err(RewriteError::Cli)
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
    if let Some(index) = commits.iter().position(|commit| commit.as_str() == oid) {
        match operation {
            Rewrite::MoveDown if index > 0 => lines.swap(index, index - 1),
            Rewrite::MoveUp if index + 1 < commits.len() => lines.swap(index, index + 1),
            _ => {}
        }
    }
    lines
}

fn validate_rev_arg(reference: &str) -> Result<(), RewriteError> {
    if reference.is_empty() || reference.starts_with('-') {
        return Err(RewriteError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("invalid git revision argument: {reference}"),
        )));
    }
    Ok(())
}

fn is_merge_free(cli: &GitCli, context: &RepoContext, oid: &str) -> Result<bool, CliError> {
    if oid.is_empty() || oid.starts_with('-') {
        return Err(CliError::Output {
            program: "git".to_owned(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("invalid git revision argument: {oid}"),
            ),
        });
    }
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir)
        && let Ok(spec) = repo.rev_parse_single(oid)
        && let Ok(commit) = spec.object().and_then(|obj| obj.peel_to_commit())
    {
        return Ok(commit.parent_ids().count() <= 1);
    }
    let output = cli.output(
        &context.work_dir,
        &["rev-list", "--parents", "-n", "1", oid, "--"],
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
    if oid.is_empty() || oid.starts_with('-') {
        return Err(CliError::Output {
            program: "git".to_owned(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("invalid git revision argument: {oid}"),
            ),
        });
    }
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir)
        && let Ok(spec) = repo.rev_parse_single(oid)
        && let Ok(commit) = spec.object().and_then(|obj| obj.peel_to_commit())
    {
        return Ok(commit.parent_ids().next().map(|id| id.to_string()));
    }
    let output = cli.output(
        &context.work_dir,
        &["rev-list", "--parents", "-n", "1", oid, "--"],
        None,
    )?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .nth(1)
        .map(str::to_owned))
}

fn resolve(cli: &GitCli, context: &RepoContext, reference: &str) -> Result<String, CliError> {
    if reference.is_empty() || reference.starts_with('-') {
        return Err(CliError::Output {
            program: "git".to_owned(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("invalid git revision argument: {reference}"),
            ),
        });
    }
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir)
        && let Ok(spec) = repo.rev_parse_single(reference)
    {
        return Ok(spec.detach().to_string());
    }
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
    let prev_branches = crate::operations::snapshot_submodule_branches(context);
    cli.run(&context.work_dir, &["rebase", "--abort"])?;
    let current_branch = crate::operations::current_local_branch(&context.work_dir);
    crate::operations::attach_submodules_to_branches_with_previous(
        cli,
        context,
        current_branch.as_deref(),
        &prev_branches,
    );
    Ok(())
}

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch_dir() -> std::io::Result<ScratchDir> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    for attempt in 0..32u32 {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = base.join(format!("githunk-rewrite-{pid}-{nonce}-{attempt}"));
        let res = {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt as _;
                std::fs::DirBuilder::new().mode(0o700).create(&path)
            }
            #[cfg(not(unix))]
            {
                std::fs::create_dir(&path)
            }
        };
        match res {
            Ok(()) => return Ok(ScratchDir(path)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate unique scratch directory",
    ))
}

/// Formats a helper script path for `GIT_SEQUENCE_EDITOR` / `GIT_EDITOR` so
/// Git's `sh -c` invocation preserves spaces and never sees Windows `\\?\`.
fn format_git_editor_env_path(path: &Path) -> String {
    let clean = githunk_util::path::strip_windows_verbatim_prefix(path);
    let posix = githunk_util::path::to_posix_path_string(&clean);
    format!("'{}'", posix.replace('\'', "'\\''"))
}

/// A sequence editor that replaces Git's todo list with `source` verbatim, so
/// no interactive editor has to run.
fn script(directory: &Path, name: &str, source: &Path) -> std::io::Result<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let contents = githunk_util::path::format_windows_shell_path_str(&source.to_string_lossy());
        let path = directory.join(format!("{name}.cmd"));
        let mut file = std::fs::File::create(&path)?;
        writeln!(file, "@echo off")?;
        writeln!(file, "set \"DST=%~1\"")?;
        writeln!(file, "set \"DST=%DST:/=\\%\"")?;
        writeln!(file, "copy /y \"{contents}\" \"%DST%\" >nul")?;
        Ok(path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let contents = source.to_string_lossy().replace('\\', "/");
        let path = directory.join(name);
        let mut file = std::fs::File::create(&path)?;
        writeln!(file, "#!/bin/sh")?;
        writeln!(file, "cat \"{contents}\" > \"$1\"")?;
        drop(file);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        Ok(path)
    }
}

/// Creates a `GIT_EDITOR` helper script that applies each custom commit message
/// in sequence (keeping Git's generated message when an entry is `None`).
fn sequential_message_editor(
    directory: &Path,
    messages: &[Option<String>],
) -> std::io::Result<PathBuf> {
    let counter_path = directory.join("msg_idx");
    std::fs::write(&counter_path, "0")?;
    for (idx, msg) in messages.iter().enumerate() {
        if let Some(text) = msg
            && !text.trim().is_empty()
        {
            std::fs::write(directory.join(format!("msg_{idx}")), text)?;
        }
    }
    #[cfg(target_os = "windows")]
    {
        let dir_str =
            githunk_util::path::format_windows_shell_path_str(&directory.to_string_lossy());
        let counter_str =
            githunk_util::path::format_windows_shell_path_str(&counter_path.to_string_lossy());
        let path = directory.join("seq-editor.cmd");
        let mut file = std::fs::File::create(&path)?;
        writeln!(file, "@echo off")?;
        writeln!(file, "set /p IDX=<\"{counter_str}\"")?;
        writeln!(file, "set /a NEXT=IDX+1")?;
        writeln!(file, ">\"{counter_str}\" echo %NEXT%")?;
        writeln!(file, "set \"DST=%~1\"")?;
        writeln!(file, "set \"DST=%DST:/=\\%\"")?;
        writeln!(
            file,
            "if exist \"{dir_str}\\msg_%IDX%\" copy /y \"{dir_str}\\msg_%IDX%\" \"%DST%\" >nul"
        )?;
        Ok(path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_str = directory.to_string_lossy().replace('\\', "/");
        let counter_str = counter_path.to_string_lossy().replace('\\', "/");
        let path = directory.join("seq-editor");
        let mut file = std::fs::File::create(&path)?;
        writeln!(file, "#!/bin/sh")?;
        writeln!(file, "IDX=$(cat \"{counter_str}\")")?;
        writeln!(file, "echo $((IDX + 1)) > \"{counter_str}\"")?;
        writeln!(
            file,
            "if [ -f \"{dir_str}/msg_$IDX\" ]; then cat \"{dir_str}/msg_$IDX\" > \"$1\"; fi"
        )?;
        drop(file);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::RepoContextExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEST_REPO_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TestRepo(PathBuf);

    impl TestRepo {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let seq = TEST_REPO_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "githunk-rewrite-test-{}-{nonce}-{seq}",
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
            cli.run(&path, &["config", "core.autocrlf", "false"])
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
    fn moves_a_commit_one_step_closer_to_head() {
        let repo = TestRepo::new();
        repo.commit("a.txt", "first");
        let target = repo.commit("b.txt", "second");
        repo.commit("c.txt", "third");
        let context = repo.context();
        let cli = GitCli::default();

        rewrite(&cli, &context, &target, Rewrite::MoveUp, None).unwrap();

        assert_eq!(repo.subject("HEAD~2"), "first");
        assert_eq!(repo.subject("HEAD~1"), "third");
        assert_eq!(repo.subject("HEAD"), "second");
    }

    #[test]
    fn refuses_to_move_head_commit_up() {
        let repo = TestRepo::new();
        repo.commit("a.txt", "first");
        let target = repo.commit("b.txt", "second");
        let context = repo.context();
        let error =
            rewrite(&GitCli::default(), &context, &target, Rewrite::MoveUp, None).unwrap_err();
        assert!(matches!(error, RewriteError::HeadCommit));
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
            todo_for(&commits, "a", Rewrite::MoveUp),
            ["pick b", "pick a", "pick c"]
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

    #[test]
    fn interactive_rebase_plan_reorders_fixups_rewords_and_drops() {
        let repo = TestRepo::new();
        let base = repo.commit("base.txt", "base");
        repo.commit("a.txt", "commit a");
        repo.commit("b.txt", "commit b");
        repo.commit("c.txt", "commit c");
        repo.commit("d.txt", "commit d");

        let ctx = repo.context();
        let cli = GitCli::default();
        let mut plan = load_rebase_plan(&cli, &ctx, &base).unwrap();
        assert_eq!(plan.len(), 4);
        assert_eq!(plan[0].summary, "commit a");
        assert_eq!(plan[3].summary, "commit d");

        plan[0].action = RebaseAction::Reword;
        plan[0].new_message = Some("feat: combined a and b".to_owned());
        plan[1].action = RebaseAction::Fixup;
        plan[2].action = RebaseAction::Drop;
        plan[3].action = RebaseAction::Pick;

        execute_interactive_rebase(&cli, &ctx, Some(&base), &plan).unwrap();

        assert_eq!(repo.subject("HEAD"), "commit d");
        assert_eq!(repo.subject("HEAD~1"), "feat: combined a and b");
        assert_eq!(repo.subject("HEAD~2"), "base");
        assert!(repo.0.join("a.txt").exists());
        assert!(repo.0.join("b.txt").exists());
        assert!(!repo.0.join("c.txt").exists());
        assert!(repo.0.join("d.txt").exists());
    }

    #[test]
    fn rewrite_rejects_flag_like_revisions() {
        let repo = TestRepo::new();
        let ctx = repo.context();
        let cli = GitCli::default();
        assert!(load_rebase_plan(&cli, &ctx, "--all").is_err());
        assert!(resolve(&cli, &ctx, "-n").is_err());
        assert!(is_merge_free(&cli, &ctx, "--branches").is_err());
        assert!(first_parent(&cli, &ctx, "--tags").is_err());
    }

    #[test]
    fn interactive_rebase_rejects_injected_oid_payloads() {
        let repo = TestRepo::new();
        let base = repo.commit("base.txt", "base");
        let ctx = repo.context();
        let cli = GitCli::default();
        let marker = repo.0.join("pwned.txt");
        let injected = RebasePlanItem {
            oid: format!("deadbeef\nexec touch {}", marker.display()),
            short_oid: "deadbeef".to_owned(),
            summary: "x".to_owned(),
            author: "a".to_owned(),
            action: RebaseAction::Pick,
            new_message: None,
        };
        let err = execute_interactive_rebase(&cli, &ctx, Some(&base), &[injected]).unwrap_err();
        assert!(matches!(err, RewriteError::Io(_)));
        assert!(!marker.exists());
    }
}
