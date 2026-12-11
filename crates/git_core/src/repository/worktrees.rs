use std::collections::HashMap;
use std::path::PathBuf;

use super::WorktreeInfo;
use super::refs::{branch_ahead_behind, branch_name};
use crate::cli_runner::GitCli;
use crate::error::SnapshotError;

/// How many worktrees are scanned at once when collecting change counts.
///
/// Each scan is dominated by the same disk, so more workers than this stop
/// helping while the repository holds dozens of worktrees.
const WORKTREE_SCAN_WORKERS: usize = 4;

pub(super) fn worktrees(
    work_dir: &std::path::Path,
    cli: &GitCli,
    branch_tips: &[(String, [u8; 20])],
    branch_upstreams: &[(String, String)],
) -> Result<Vec<WorktreeInfo>, SnapshotError> {
    worktrees_with_options(work_dir, cli, branch_tips, branch_upstreams, true, None)
}

pub(super) fn worktrees_with_options(
    work_dir: &std::path::Path,
    cli: &GitCli,
    branch_tips: &[(String, [u8; 20])],
    branch_upstreams: &[(String, String)],
    scan_other_worktrees: bool,
    previous_counts: Option<&HashMap<PathBuf, usize>>,
) -> Result<Vec<WorktreeInfo>, SnapshotError> {
    let repo = gix::open(work_dir)?;
    let current = std::fs::canonicalize(work_dir).unwrap_or_else(|_| work_dir.to_path_buf());
    let mut worktrees = Vec::new();
    for worktree in repo.worktrees_including_main()? {
        let worktree = worktree?;
        let Some(path) = worktree.workdir() else {
            continue;
        };
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let is_current = path == current;
        let is_main = worktree
            .worktree()
            .map(|wt| wt.is_main())
            .unwrap_or_else(|| {
                let git_dir = std::fs::canonicalize(worktree.git_dir())
                    .unwrap_or_else(|_| worktree.git_dir().to_path_buf());
                let common_dir = std::fs::canonicalize(worktree.common_dir())
                    .unwrap_or_else(|_| worktree.common_dir().to_path_buf());
                git_dir == common_dir
            });
        let branch = branch_name(&worktree)?;
        let branch = (branch != "HEAD").then_some(branch);
        worktrees.push((path, is_current, is_main, branch));
    }

    // The worktrees are independent, and each scan reads the same checkout, so
    // they are collected a batch at a time instead of one after another. Only
    // the worktree on screen gets the full scan (its untracked files feed the
    // file list); the others are only badged with a count.
    let mut counts = vec![(0, 0, 0); worktrees.len()];
    for (chunk_index, chunk) in worktrees.chunks(WORKTREE_SCAN_WORKERS).enumerate() {
        let first = chunk_index * WORKTREE_SCAN_WORKERS;
        std::thread::scope(|scope| {
            let handles = chunk
                .iter()
                .map(|(path, is_current, _, branch)| {
                    let is_current = *is_current;
                    scope.spawn(move || {
                        let opened = gix::open(path);
                        let changes = if is_current {
                            // Filled in from the status list by the caller.
                            0
                        } else if scan_other_worktrees {
                            count_tracked_changes(cli, path)
                        } else {
                            previous_counts
                                .and_then(|counts| counts.get(path).copied())
                                .unwrap_or(0)
                        };
                        let (ahead, behind) = match (opened.as_ref(), branch.as_deref()) {
                            (Ok(repo), Some(branch_name)) => branch_ahead_behind(
                                repo,
                                branch_name,
                                branch_tips,
                                branch_upstreams,
                            ),
                            _ => (0, 0),
                        };
                        (changes, ahead, behind)
                    })
                })
                .collect::<Vec<_>>();
            for (offset, handle) in handles.into_iter().enumerate() {
                counts[first + offset] = handle.join().unwrap_or((0, 0, 0));
            }
        });
    }

    Ok(worktrees
        .into_iter()
        .zip(counts)
        .map(
            |((path, is_current, is_main, branch), (uncommitted_changes, ahead, behind))| {
                WorktreeInfo {
                    is_current,
                    is_main,
                    path,
                    branch,
                    uncommitted_changes,
                    ahead,
                    behind,
                }
            },
        )
        .collect())
}

/// Counts the modified tracked files of a worktree that is not on screen.
///
/// The sidebar shows this as a badge, so the list itself is not needed — only
/// its length. git answers that from the index and a stat sweep in a fraction
/// of the time a full directory walk takes, and this runs for every other
/// worktree each time a repository is opened: on a checkout with several
/// linked worktrees it is most of the sidebar's wait.
fn count_tracked_changes(cli: &GitCli, dir: &std::path::Path) -> usize {
    let Ok(output) = cli.output(dir, &["status", "--porcelain=v1", "-uno"], None) else {
        return 0;
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count()
}

pub(super) fn submodules(dir: &std::path::Path) -> Result<Vec<String>, SnapshotError> {
    let gitmodules = dir.join(".gitmodules");
    if !gitmodules.is_file() {
        return Ok(Vec::new());
    }
    let Ok(config) =
        gix::config::File::from_path_no_includes(gitmodules, gix::config::Source::Local)
    else {
        return Ok(Vec::new());
    };
    let mut paths = Vec::new();
    if let Some(sections) = config.sections_by_name("submodule") {
        for section in sections {
            if let Some(value) = section.value("path") {
                let path = String::from_utf8_lossy(value.as_ref()).trim().to_owned();
                if !path.is_empty() {
                    paths.push(path);
                }
            }
        }
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}
