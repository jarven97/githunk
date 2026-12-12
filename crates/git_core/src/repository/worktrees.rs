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
    let repo = crate::open_repo_cached(work_dir)?;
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
                        let opened = crate::open_repo_cached(path);
                        let changes = if is_current {
                            // Filled in from the status list by the caller.
                            0
                        } else if scan_other_worktrees {
                            match opened.as_ref() {
                                Ok(repo) => crate::status::count_tracked_changes(repo)
                                    .unwrap_or_else(|_| count_tracked_changes_cli(cli, path)),
                                Err(_) => count_tracked_changes_cli(cli, path),
                            }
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

/// Fallback tracked-change counter if `gix` cannot open the linked worktree.
fn count_tracked_changes_cli(cli: &GitCli, dir: &std::path::Path) -> usize {
    let Ok(output) = cli.output(
        dir,
        &["--no-optional-locks", "status", "--porcelain=v1", "-uno"],
        None,
    ) else {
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
