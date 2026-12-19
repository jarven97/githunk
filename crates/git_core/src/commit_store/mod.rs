mod gix_walk;
mod parser;

pub use crate::error::HistoryError;
pub use githunk_git_types::commit::{
    CommitHistory, CommitInfo, CommitPair, HISTORY_FIRST_PAGE_SIZE, HISTORY_INITIAL_WINDOW,
    HistoryLoadTimings, matching_commit_indexes, matching_commit_indexes_with_options,
    next_history_window,
};
pub use githunk_git_types::compact::{
    CommitRefs, CompactAuthor, CompactBody, CompactSubject, CompactTimestamp,
};
pub use githunk_git_types::visibility::{HistoryVisibility, VisibilityTarget};
pub use parser::oid_hex;

#[cfg(test)]
use crate::status::ChangeKind;
pub(crate) use parser::parse_commit_files;
pub(crate) use parser::parse_oid;
#[cfg(test)]
use parser::{HistoryParser, parse_commit};
#[cfg(test)]
use std::collections::HashMap;

use std::collections::HashSet;

use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;
use crate::status::FileChange;

pub fn load_history(context: &RepoContext, cli: &GitCli) -> Result<CommitHistory, HistoryError> {
    let empty = HistoryVisibility::default();
    load_history_limited(context, cli, None, None, &empty, false)
}

/// Loads the history of one reference instead of every branch, which is what
/// narrowing the graph to a single branch (Solo) asks git for.
pub fn load_history_for(
    context: &RepoContext,
    cli: &GitCli,
    reference: Option<&str>,
) -> Result<CommitHistory, HistoryError> {
    let visibility = reference.map_or_else(HistoryVisibility::default, |name| {
        HistoryVisibility::single_solo(VisibilityTarget::LocalBranch(name.to_owned()))
    });
    let mut args_override = reference;
    if let Some(name) = reference
        && !name.starts_with("refs/")
    {
        args_override = Some(name);
    }
    if let Some(reference) = args_override {
        return load_history_single_ref(context, cli, None, reference);
    }
    load_history_limited(context, cli, None, None, &visibility, false)
}

pub fn load_history_with_visibility(
    context: &RepoContext,
    cli: &GitCli,
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    load_history_limited(context, cli, None, None, visibility, false)
}

/// Same as [`load_history_with_visibility`], but reuses an already-known
/// `HEAD` oid to avoid spawning an extra `git rev-parse --verify HEAD` process.
pub fn load_history_at_head_with_visibility(
    context: &RepoContext,
    cli: &GitCli,
    head: [u8; 20],
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    load_history_limited(context, cli, Some(head), None, visibility, false)
}

/// Load at most `limit` commits for a fast first paint.
///
/// `git log --topo-order` must walk the whole repository even when only a few
/// commits are requested, because it needs generation numbers for every
/// commit. On a large repository that costs hundreds of milliseconds even for
/// a 200-commit page. Both this and [`load_history`] therefore use git's
/// default (date) order, which streams commits as it walks them, and restore
/// the parent-after-child ordering that `layout_graph` relies on locally.
///
/// Using one ordering strategy for both calls also means the first page is an
/// exact prefix of the full history, so the graph the user is already looking
/// at does not reorder when the background load finishes.
pub fn load_history_page(
    context: &RepoContext,
    cli: &GitCli,
    limit: usize,
) -> Result<CommitHistory, HistoryError> {
    let empty = HistoryVisibility::default();
    load_history_limited(context, cli, None, Some(limit), &empty, false)
}

pub fn load_history_page_for(
    context: &RepoContext,
    cli: &GitCli,
    limit: usize,
    reference: Option<&str>,
) -> Result<CommitHistory, HistoryError> {
    if let Some(reference) = reference {
        return load_history_single_ref(context, cli, Some(limit), reference);
    }
    let empty = HistoryVisibility::default();
    load_history_limited(context, cli, None, Some(limit), &empty, false)
}

pub fn load_history_page_with_visibility(
    context: &RepoContext,
    cli: &GitCli,
    limit: usize,
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    load_history_limited(context, cli, None, Some(limit), visibility, false)
}

/// Same as [`load_history_page_with_visibility`], but skips the `git rev-parse`
/// that looks up `HEAD` when the caller already knows it — a snapshot read
/// seconds earlier carries the same oid, and on a first paint that subprocess
/// is a fifth of the whole page load.
pub fn load_history_page_at_head(
    context: &RepoContext,
    cli: &GitCli,
    head: [u8; 20],
    limit: usize,
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    load_history_limited(context, cli, Some(head), Some(limit), visibility, false)
}

/// Fast first-page history loader designed for repositories with 100k+ refs.
///
/// When no custom visibility filter is active, walks `--branches` and `HEAD`
/// (plus stashes) instead of `--all`, preventing Git from loading 100k remote
/// branches and tags into its rev-walk queue before painting the first 200
/// commits. The full `--all` history streams in right behind it.
pub fn load_history_first_page_fast(
    context: &RepoContext,
    cli: &GitCli,
    head: [u8; 20],
    limit: usize,
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    let local_only = visibility.solo.is_empty() && visibility.hidden.is_empty();
    load_history_limited(
        context,
        cli,
        Some(head),
        Some(limit),
        visibility,
        local_only,
    )
}

fn resolve_head_oid_fast(
    context: &RepoContext,
    cli: &GitCli,
) -> Result<Option<[u8; 20]>, CliError> {
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir) {
        return Ok(repo
            .head_id()
            .ok()
            .and_then(|id| id.detach().as_slice().try_into().ok()));
    }
    let output =
        cli.output_unchecked(&context.work_dir, &["rev-parse", "--verify", "HEAD"], None)?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(parse_oid(String::from_utf8_lossy(&output.stdout).trim()))
}

fn load_history_single_ref(
    context: &RepoContext,
    _cli: &GitCli,
    limit: Option<usize>,
    reference: &str,
) -> Result<CommitHistory, HistoryError> {
    gix_walk::load_history_single_ref_gix(context, limit, reference)
}

fn load_history_limited(
    context: &RepoContext,
    _cli: &GitCli,
    known_head: Option<[u8; 20]>,
    limit: Option<usize>,
    visibility: &HistoryVisibility,
    local_branches_only: bool,
) -> Result<CommitHistory, HistoryError> {
    gix_walk::load_history_limited_gix(context, known_head, limit, visibility, local_branches_only)
}

/// Reads `.git/logs/refs/stash` directly in-process instead of spawning a
/// `git stash list` subprocess on every history page and full history load.
fn load_stash_reflog_entries(context: &RepoContext) -> Vec<(String, [u8; 20], String)> {
    let reflog_path = context.common_dir.join("logs").join("refs").join("stash");
    let Ok(text) = std::fs::read_to_string(&reflog_path) else {
        return Vec::new();
    };
    let mut oids = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_ascii_whitespace();
        let _old = parts.next();
        let Some(new_hex) = parts.next() else {
            continue;
        };
        if let Some(oid) = parse_oid(new_hex) {
            oids.push((new_hex.to_owned(), oid));
        }
    }
    // Git reflog appends newest entries at the end; `stash@{0}` is the last line.
    oids.into_iter()
        .rev()
        .enumerate()
        .map(|(idx, (hex, oid))| (hex, oid, format!("stash@{{{idx}}}")))
        .collect()
}

pub fn load_commit_files(
    context: &RepoContext,
    cli: &GitCli,
    oid: [u8; 20],
) -> Result<Vec<FileChange>, HistoryError> {
    let oid_hex_str = oid_hex(&oid);
    let output = cli.output_unchecked(
        &context.work_dir,
        &[
            "diff-tree",
            "--root",
            "--diff-merges=first-parent",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-M",
            "-z",
            &oid_hex_str,
        ],
        None,
    )?;
    if output.status.success() {
        let mut files = parse_commit_files(&output.stdout)?;
        append_stash_untracked_files(context, oid, &mut files);
        return Ok(files);
    }

    // Preserve compatibility and error details on Git versions without this option.
    let parent = format!("{oid_hex_str}^");
    let output = cli.output_unchecked(
        &context.work_dir,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-M",
            "-z",
            &parent,
            &oid_hex_str,
        ],
        None,
    )?;
    let output = if output.status.success() {
        output
    } else {
        cli.output(
            &context.work_dir,
            &[
                "diff-tree",
                "--root",
                "--no-commit-id",
                "--name-status",
                "-r",
                "-M",
                "-z",
                &oid_hex_str,
            ],
            None,
        )?
    };
    let mut files = parse_commit_files(&output.stdout)?;
    append_stash_untracked_files(context, oid, &mut files);
    Ok(files)
}

/// If `oid` is a Git stash commit created with `--include-untracked` (`-u`),
/// its 3rd parent (`<oid>^3`) is a root commit whose tree holds the stashed
/// untracked files. Checks parents in-process via `gix` so ordinary commits
/// pay zero `git rev-list` / `git ls-tree` subprocess cost.
fn append_stash_untracked_files(context: &RepoContext, oid: [u8; 20], files: &mut Vec<FileChange>) {
    let Ok(repo) = crate::open_repo_cached(&context.work_dir) else {
        return;
    };
    let Ok(obj) = repo.find_object(oid) else {
        return;
    };
    let Ok(commit) = obj.try_into_commit() else {
        return;
    };
    let mut parents = commit.parent_ids();
    let (Some(_p1), Some(_p2), Some(p3), None) = (
        parents.next(),
        parents.next(),
        parents.next(),
        parents.next(),
    ) else {
        return;
    };
    let Ok(p3_obj) = p3.object() else {
        return;
    };
    let Ok(p3_commit) = p3_obj.try_into_commit() else {
        return;
    };
    if p3_commit.parent_ids().next().is_some() {
        return;
    }
    let Ok(p3_tree) = p3_commit.tree() else {
        return;
    };
    let mut existing: HashSet<std::path::PathBuf> = files.iter().map(|f| f.path.clone()).collect();
    let mut recorder = gix::traverse::tree::Recorder::default();
    if p3_tree.traverse().breadthfirst(&mut recorder).is_err() {
        return;
    }
    for entry in recorder.records {
        if entry.mode.is_tree() {
            continue;
        }
        let Ok(path) = gix::path::from_byte_slice(entry.filepath.as_ref()) else {
            continue;
        };
        let path = path.to_path_buf();
        if existing.insert(path.clone()) {
            files.push(FileChange {
                path,
                old_path: None,
                staged: Some(crate::status::ChangeKind::Added),
                unstaged: None,
            });
        }
    }
}

pub fn load_commit_pair_files(
    context: &RepoContext,
    cli: &GitCli,
    pair: CommitPair,
) -> Result<Vec<FileChange>, HistoryError> {
    let base = oid_hex(&pair.base);
    let target = oid_hex(&pair.target);
    let output = cli.output(
        &context.work_dir,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-M",
            "-z",
            &base,
            &target,
        ],
        None,
    )?;
    parse_commit_files(&output.stdout)
}

pub fn head_oid(context: &RepoContext, cli: &GitCli) -> Result<Option<[u8; 20]>, CliError> {
    resolve_head_oid_fast(context, cli)
}

/// Reads the trimmed commit message body (everything after the subject line)
/// for a single commit directly from the object database via `gix`.
pub fn load_commit_body(context: &RepoContext, oid: [u8; 20]) -> Option<String> {
    let repo = crate::open_repo_cached(&context.work_dir).ok()?;
    let commit = repo.find_object(oid).ok()?.try_into_commit().ok()?;
    let msg = commit.message().ok()?;
    let body = msg.body()?;
    let trimmed = String::from_utf8_lossy(body.as_ref()).trim().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

#[cfg(test)]
mod tests;
