use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use super::WorktreeInfo;
use super::refs::{branch_ahead_behind, branch_name};
use crate::cli_runner::GitCli;
use crate::error::SnapshotError;

/// How many worktrees are scanned at once when collecting change counts.
///
/// Each scan is dominated by the same disk, so more workers than this stop
/// helping while the repository holds dozens of worktrees.
const WORKTREE_SCAN_WORKERS: usize = 4;

pub(super) fn worktrees_with_options(
    work_dir: &std::path::Path,
    cli: &GitCli,
    branch_tips: &[(Arc<str>, [u8; 20])],
    branch_upstreams: &[(Arc<str>, Arc<str>)],
    scan_other_worktrees: bool,
    previous_counts: Option<&HashMap<PathBuf, usize>>,
) -> Result<Vec<WorktreeInfo>, SnapshotError> {
    let repo = crate::open_repo_cached(work_dir)?;
    let current = githunk_util::path::canonicalize_path(work_dir)
        .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(work_dir));
    let mut worktrees = Vec::new();
    let proxies = match repo.worktrees_including_main() {
        Ok(list) => list,
        Err(err) => {
            githunk_logger::app_log::warn(
                "git",
                "worktrees-list",
                format!("failed listing worktrees in {}: {err}", work_dir.display()),
            );
            return Ok(Vec::new());
        }
    };
    for worktree in proxies {
        let Ok(worktree) = worktree else {
            continue;
        };
        let Some(path) = worktree.workdir() else {
            continue;
        };
        let path = githunk_util::path::canonicalize_path(path)
            .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(path));
        let is_current = githunk_util::path::paths_equivalent_lexical(&path, &current);
        let is_main = worktree
            .worktree()
            .map(|wt| wt.is_main())
            .unwrap_or_else(|| {
                let git_dir = githunk_util::path::canonicalize_path(worktree.git_dir())
                    .unwrap_or_else(|_| {
                        githunk_util::path::strip_windows_verbatim_prefix(worktree.git_dir())
                    });
                let common_dir = githunk_util::path::canonicalize_path(worktree.common_dir())
                    .unwrap_or_else(|_| {
                        githunk_util::path::strip_windows_verbatim_prefix(worktree.common_dir())
                    });
                githunk_util::path::paths_equivalent_lexical(&git_dir, &common_dir)
            });
        let branch = match branch_name(&worktree) {
            Ok(name) => (name != "HEAD").then_some(name),
            Err(err) => {
                githunk_logger::app_log::warn(
                    "git",
                    "worktree-branch",
                    format!(
                        "failed reading worktree branch at {}: {err}",
                        path.display()
                    ),
                );
                None
            }
        };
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
                        let opened = crate::open_repo_uncached(path);
                        let changes = if is_current {
                            // Filled in from the status list by the caller.
                            0
                        } else if scan_other_worktrees {
                            match opened.as_ref() {
                                Ok(repo) => {
                                    crate::status::count_tracked_changes_with_cli(repo, cli)
                                        .unwrap_or_else(|_| count_tracked_changes_cli(cli, path))
                                }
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

pub(super) fn submodules_with_init(
    dir: &std::path::Path,
) -> Result<(Vec<String>, Vec<String>), SnapshotError> {
    let paths = submodules(dir)?;
    let initialized = initialized_submodules(dir, &paths);
    Ok((paths, initialized))
}

fn is_safe_submodule_relative(relative: &std::path::Path) -> bool {
    !relative.as_os_str().is_empty()
        && !relative.is_absolute()
        && !relative.components().any(|component| {
            matches!(
                component,
                std::path::Component::Prefix(_)
                    | std::path::Component::RootDir
                    | std::path::Component::ParentDir
            )
        })
}

fn initialized_submodules(dir: &std::path::Path, paths: &[String]) -> Vec<String> {
    let Ok(work_dir) = githunk_util::path::canonicalize_path(dir) else {
        return Vec::new();
    };
    paths
        .iter()
        .filter(|relative| {
            let rel_path = std::path::Path::new(relative.as_str());
            if !is_safe_submodule_relative(rel_path) {
                return false;
            }
            let candidate = work_dir.join(rel_path);
            let Ok(canonical) = githunk_util::path::canonicalize_path(&candidate) else {
                return false;
            };
            !githunk_util::path::paths_equivalent_lexical(&canonical, &work_dir)
                && githunk_util::path::path_starts_with_lexical(&canonical, &work_dir)
                && canonical.join(".git").exists()
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::submodules_with_init;

    struct TempDirGuard(std::path::PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "githunk-worktrees-{prefix}-{}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn submodules_with_init_tracks_initialized_and_skips_uninitialized_and_traversal() {
        let dir = TempDirGuard::new("submodules-init");
        std::fs::write(
            dir.path().join(".gitmodules"),
            concat!(
                "[submodule \"init-sub\"]\n\tpath = libs/init-sub\n\turl = https://example.com/a.git\n",
                "[submodule \"empty-sub\"]\n\tpath = libs/empty-sub\n\turl = https://example.com/b.git\n",
                "[submodule \"escape\"]\n\tpath = ../escape\n\turl = https://example.com/c.git\n",
            ),
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("libs/init-sub")).unwrap();
        std::fs::write(
            dir.path().join("libs/init-sub/.git"),
            "gitdir: ../../.git/modules/init-sub\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("libs/empty-sub")).unwrap();

        let (paths, initialized) = submodules_with_init(dir.path()).unwrap();
        assert_eq!(paths, vec!["../escape", "libs/empty-sub", "libs/init-sub"]);
        assert_eq!(initialized, vec!["libs/init-sub"]);
    }
}
