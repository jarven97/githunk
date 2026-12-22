use crate::cli_runner::{CliError, GitCli};
use crate::context::{RepoContext, RepoContextExt};
use std::path::Path;

use super::*;

pub(super) fn collect_initialized_submodule_contexts(context: &RepoContext) -> Vec<RepoContext> {
    if !repo_has_submodules(context) {
        return Vec::new();
    }
    let mut visited = std::collections::HashSet::new();
    let root_canonical =
        std::fs::canonicalize(&context.work_dir).unwrap_or_else(|_| context.work_dir.clone());
    visited.insert(root_canonical);

    let mut queue = std::collections::VecDeque::new();
    queue.push_back(context.clone());
    let mut submodules = Vec::new();

    while let Some(current) = queue.pop_front() {
        for (sub_path, _) in read_gitmodules_entries(&current) {
            if validate_relative_submodule_path(Path::new(&sub_path)).is_err() {
                continue;
            }
            let sub_dir = current.work_dir.join(&sub_path);
            if !sub_dir.join(".git").exists() {
                continue;
            }
            let canonical = std::fs::canonicalize(&sub_dir).unwrap_or_else(|_| sub_dir.clone());
            if !visited.insert(canonical) {
                continue;
            }
            if let Ok(sub_ctx) = RepoContext::open(&sub_dir) {
                queue.push_back(sub_ctx.clone());
                submodules.push(sub_ctx);
            }
        }
    }
    submodules
}

/// Returns `true` when the repository has at least one initialized submodule
/// with a configured remote.
pub fn repo_has_fetchable_submodules(context: &RepoContext) -> bool {
    collect_initialized_submodule_contexts(context)
        .iter()
        .any(repo_has_remotes)
}

/// Maximum number of submodules fetched concurrently within a single repository.
const MAX_PARALLEL_SUBMODULE_FETCHES: usize = 3;

/// Maximum number of submodules fetched concurrently across all repositories
/// in the process, capping fan-out when multiple repositories sync in parallel.
const MAX_GLOBAL_PARALLEL_SUBMODULE_FETCHES: usize = 4;

struct SubmoduleFetchSemaphore {
    in_flight: std::sync::Mutex<usize>,
    available: std::sync::Condvar,
    limit: usize,
}

struct SubmoduleFetchPermit<'a>(&'a SubmoduleFetchSemaphore);

impl Drop for SubmoduleFetchPermit<'_> {
    fn drop(&mut self) {
        let mut in_flight = self
            .0
            .in_flight
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *in_flight = in_flight.saturating_sub(1);
        self.0.available.notify_one();
    }
}

impl SubmoduleFetchSemaphore {
    fn global() -> &'static Self {
        static SEMAPHORE: std::sync::OnceLock<SubmoduleFetchSemaphore> = std::sync::OnceLock::new();
        SEMAPHORE.get_or_init(|| Self {
            in_flight: std::sync::Mutex::new(0),
            available: std::sync::Condvar::new(),
            limit: MAX_GLOBAL_PARALLEL_SUBMODULE_FETCHES,
        })
    }

    fn acquire(
        &self,
        deadline: Option<std::time::Instant>,
        cancel: Option<&crate::CancellationToken>,
    ) -> Result<Option<SubmoduleFetchPermit<'_>>, CliError> {
        let mut in_flight = self
            .in_flight
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        loop {
            if cancel.is_some_and(|c| c.is_cancelled()) {
                return Err(CliError::Cancelled {
                    program: "git fetch".to_owned(),
                });
            }
            if let Some(deadline) = deadline
                && deadline
                    .checked_duration_since(std::time::Instant::now())
                    .filter(|d| !d.is_zero())
                    .is_none()
            {
                return Ok(None);
            }
            if *in_flight < self.limit {
                *in_flight += 1;
                return Ok(Some(SubmoduleFetchPermit(self)));
            }
            if deadline.is_some() || cancel.is_some() {
                let wait_slice = deadline
                    .and_then(|d| d.checked_duration_since(std::time::Instant::now()))
                    .map(|rem| rem.min(std::time::Duration::from_millis(100)))
                    .unwrap_or_else(|| std::time::Duration::from_millis(100));
                let (next_guard, _) = self
                    .available
                    .wait_timeout(in_flight, wait_slice)
                    .unwrap_or_else(|poison| poison.into_inner());
                in_flight = next_guard;
            } else {
                in_flight = self
                    .available
                    .wait(in_flight)
                    .unwrap_or_else(|poison| poison.into_inner());
            }
        }
    }
}

fn log_submodule_bg_fetch_skipped(sub_ctx: &RepoContext) {
    githunk_logger::app_log::warn(
        "git",
        "submodule-bg-fetch-skipped",
        format!(
            "{}: background fetch timeout budget exhausted",
            sub_ctx.work_dir.display()
        ),
    );
}

fn fetch_single_submodule_foreground(cli: &GitCli, sub_ctx: &RepoContext) -> Result<(), CliError> {
    let _permit = SubmoduleFetchSemaphore::global().acquire(None, None)?;
    if let Err(err) = cli.run(
        &sub_ctx.work_dir,
        &["fetch", "--all", "--prune", "--no-prune-tags", "--progress"],
    ) {
        githunk_logger::app_log::warn(
            "git",
            "submodule-fetch-failed",
            format!("{}: {err}", sub_ctx.work_dir.display()),
        );
        return Err(err);
    }
    Ok(())
}

/// Fetches all configured remotes and prunes deleted remote-tracking branches
/// without pruning local tags, and also fetches all initialized submodules in
/// the current worktree (up to [`MAX_PARALLEL_SUBMODULE_FETCHES`] in parallel).
pub fn fetch_all(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(
        &context.work_dir,
        &["fetch", "--all", "--prune", "--no-prune-tags", "--progress"],
    )?;
    let submodules: Vec<RepoContext> = collect_initialized_submodule_contexts(context)
        .into_iter()
        .filter(repo_has_remotes)
        .collect();
    if submodules.len() <= 1 {
        if let Some(sub_ctx) = submodules.first() {
            fetch_single_submodule_foreground(cli, sub_ctx)?;
        }
        return Ok(());
    }
    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let first_err: std::sync::Mutex<Option<CliError>> = std::sync::Mutex::new(None);
    let worker_count = submodules.len().min(MAX_PARALLEL_SUBMODULE_FETCHES);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..worker_count)
            .map(|_| {
                scope.spawn(|| {
                    loop {
                        let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(sub_ctx) = submodules.get(idx) else {
                            break;
                        };
                        if let Err(err) = fetch_single_submodule_foreground(cli, sub_ctx) {
                            let mut slot = first_err
                                .lock()
                                .unwrap_or_else(|poison| poison.into_inner());
                            if slot.is_none() {
                                *slot = Some(err);
                            }
                        }
                    }
                })
            })
            .collect();
        for handle in handles {
            if handle.join().is_err() {
                githunk_logger::app_log::warn(
                    "git",
                    "submodule-fetch-worker-panicked",
                    format!(
                        "{}: submodule fetch worker thread panicked",
                        context.work_dir.display()
                    ),
                );
            }
        }
    });
    match first_err
        .into_inner()
        .unwrap_or_else(|poison| poison.into_inner())
    {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// Default per-repository wall-clock timeout for non-interactive background
/// fetches (periodic auto-refresh and Hub batch refresh).
pub const DEFAULT_BACKGROUND_FETCH_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(45);

/// Maximum allowed per-repository timeout for background fetches.
pub const MAX_BACKGROUND_FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Non-interactive background fetch for periodic auto-refresh and batch Hub
/// refreshes. Disables interactive credential managers and askpass prompts so
/// background jobs never pop up auth dialogs or block worker threads, and
/// enforces [`DEFAULT_BACKGROUND_FETCH_TIMEOUT`] (45s) once the subprocess
/// starts. Also fetches initialized submodules in `context.work_dir`.
pub fn fetch_all_background(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    fetch_all_background_with_timeout(cli, context, DEFAULT_BACKGROUND_FETCH_TIMEOUT, None)
}

enum SubmoduleBgFetchOutcome {
    Done,
    TimedOut,
}

fn fetch_single_submodule_background(
    cli: &GitCli,
    sub_ctx: &RepoContext,
    deadline: std::time::Instant,
    cancel: Option<&crate::CancellationToken>,
) -> Result<SubmoduleBgFetchOutcome, CliError> {
    let Some(_permit) = SubmoduleFetchSemaphore::global().acquire(Some(deadline), cancel)? else {
        log_submodule_bg_fetch_skipped(sub_ctx);
        return Ok(SubmoduleBgFetchOutcome::TimedOut);
    };
    let Some(remaining) = deadline
        .checked_duration_since(std::time::Instant::now())
        .filter(|d| !d.is_zero())
    else {
        log_submodule_bg_fetch_skipped(sub_ctx);
        return Ok(SubmoduleBgFetchOutcome::TimedOut);
    };
    if let Err(err) = cli.run_with_environment_and_timeout(
        &sub_ctx.work_dir,
        &[
            "-c",
            "credential.interactive=false",
            "fetch",
            "--all",
            "--prune",
            "--no-prune-tags",
        ],
        &[
            ("GCM_INTERACTIVE", "Never"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("SSH_ASKPASS_REQUIRE", "never"),
        ],
        Some(remaining),
        cancel,
    ) {
        if cancel.is_some_and(|c| c.is_cancelled()) {
            return Err(err);
        }
        githunk_logger::app_log::warn(
            "git",
            "submodule-bg-fetch-failed",
            format!("{}: {err}", sub_ctx.work_dir.display()),
        );
    }
    Ok(SubmoduleBgFetchOutcome::Done)
}

/// Non-interactive background fetch with an explicit wall-clock `timeout`
/// (clamped to [`MAX_BACKGROUND_FETCH_TIMEOUT`]) and optional cancellation token.
pub fn fetch_all_background_with_timeout(
    cli: &GitCli,
    context: &RepoContext,
    timeout: std::time::Duration,
    cancel: Option<&crate::CancellationToken>,
) -> Result<(), CliError> {
    let clamped = timeout
        .max(std::time::Duration::from_millis(1))
        .min(MAX_BACKGROUND_FETCH_TIMEOUT);
    let deadline = std::time::Instant::now() + clamped;
    if repo_has_remotes(context) {
        cli.run_with_environment_and_timeout(
            &context.work_dir,
            &[
                "-c",
                "credential.interactive=false",
                "fetch",
                "--all",
                "--prune",
                "--no-prune-tags",
            ],
            &[
                ("GCM_INTERACTIVE", "Never"),
                ("GIT_TERMINAL_PROMPT", "0"),
                ("SSH_ASKPASS_REQUIRE", "never"),
            ],
            Some(clamped),
            cancel,
        )?;
    }
    let submodules: Vec<RepoContext> = collect_initialized_submodule_contexts(context)
        .into_iter()
        .filter(repo_has_remotes)
        .collect();
    if submodules.len() <= 1 {
        if let Some(sub_ctx) = submodules.first() {
            fetch_single_submodule_background(cli, sub_ctx, deadline, cancel)?;
        }
        return Ok(());
    }

    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let timed_out = std::sync::atomic::AtomicBool::new(false);
    let first_err: std::sync::Mutex<Option<CliError>> = std::sync::Mutex::new(None);
    let worker_count = submodules.len().min(MAX_PARALLEL_SUBMODULE_FETCHES);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..worker_count)
            .map(|_| {
                scope.spawn(|| {
                    loop {
                        if cancel.is_some_and(|c| c.is_cancelled()) {
                            let mut slot = first_err
                                .lock()
                                .unwrap_or_else(|poison| poison.into_inner());
                            if slot.is_none() {
                                *slot = Some(CliError::Cancelled {
                                    program: "git fetch".to_owned(),
                                });
                            }
                            break;
                        }
                        if timed_out.load(std::sync::atomic::Ordering::Acquire) {
                            break;
                        }
                        let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                        let Some(sub_ctx) = submodules.get(idx) else {
                            break;
                        };
                        match fetch_single_submodule_background(cli, sub_ctx, deadline, cancel) {
                            Ok(SubmoduleBgFetchOutcome::Done) => {}
                            Ok(SubmoduleBgFetchOutcome::TimedOut) => {
                                timed_out.store(true, std::sync::atomic::Ordering::Release);
                                break;
                            }
                            Err(err) => {
                                let mut slot = first_err
                                    .lock()
                                    .unwrap_or_else(|poison| poison.into_inner());
                                if slot.is_none() {
                                    *slot = Some(err);
                                }
                                break;
                            }
                        }
                    }
                })
            })
            .collect();
        for handle in handles {
            if handle.join().is_err() {
                githunk_logger::app_log::warn(
                    "git",
                    "submodule-bg-fetch-worker-panicked",
                    format!(
                        "{}: submodule background fetch worker thread panicked",
                        context.work_dir.display()
                    ),
                );
            }
        }
    });
    if let Some(err) = first_err
        .into_inner()
        .unwrap_or_else(|poison| poison.into_inner())
    {
        return Err(err);
    }
    if timed_out.load(std::sync::atomic::Ordering::Acquire) {
        let claimed = next_idx
            .load(std::sync::atomic::Ordering::Acquire)
            .min(submodules.len());
        for sub_ctx in &submodules[claimed..] {
            log_submodule_bg_fetch_skipped(sub_ctx);
        }
    }
    Ok(())
}

/// Returns `true` when the repository has at least one configured remote.
/// Uses an uncached `gix` handle so background Hub/auto-refresh sweeps never
/// evict active repositories from the shared handle cache.
pub fn repo_has_remotes(context: &RepoContext) -> bool {
    crate::open_repo_uncached(&context.work_dir)
        .map(|repo| !repo.remote_names().is_empty())
        .unwrap_or(false)
}

/// Resolves the current checked-out branch's configured upstream `(remote, remote_branch)`
/// in-process via `gix` config. Returns `None` for detached HEAD, branches without
/// tracking config, or local-only tracking (`remote = .`).
fn current_branch_upstream_remote_and_branch(context: &RepoContext) -> Option<(String, String)> {
    let repo = crate::open_repo_cached(&context.work_dir).ok()?;
    let head_name = repo.head_name().ok().flatten()?;
    let local_branch = head_name
        .as_bstr()
        .strip_prefix(b"refs/heads/")
        .and_then(|bytes| std::str::from_utf8(bytes).ok())?;
    let config = repo.config_snapshot();
    let remote = config
        .string_by("branch", Some(local_branch.into()), "remote")
        .and_then(|value| std::str::from_utf8(value.as_ref()).ok().map(str::to_owned))?;
    let remote = remote.trim();
    if remote.is_empty() || remote == "." || validate_remote_name(remote).is_err() {
        return None;
    }
    let merge = config
        .string_by("branch", Some(local_branch.into()), "merge")
        .and_then(|value| std::str::from_utf8(value.as_ref()).ok().map(str::to_owned))?;
    let remote_branch = merge.trim().strip_prefix("refs/heads/")?;
    if validate_branch_name(remote_branch).is_err() {
        return None;
    }
    Some((remote.to_owned(), remote_branch.to_owned()))
}

/// Runs a remote fetch or pull according to `mode`, matching GitKraken's
/// Pull dropdown options.
///
/// For the three `pull` modes (`FastForwardIfPossible`, `FastForwardOnly`,
/// `Rebase`), when the current branch has an upstream remote branch configured,
/// passes `-- <remote> <remote_branch>` so Git fetches only the tracked branch
/// instead of every ref under `remote.<name>.fetch` (while still updating the
/// matching `refs/remotes/<remote>/<remote_branch>` tracking ref).
pub fn pull_with_mode(cli: &GitCli, context: &RepoContext, mode: PullMode) -> Result<(), CliError> {
    if mode == PullMode::FetchAll {
        return cli.run(
            &context.work_dir,
            &["fetch", "--all", "--prune", "--no-prune-tags", "--progress"],
        );
    }
    let old_head = if repo_has_submodules(context) {
        head_oid_hex(context)
    } else {
        None
    };
    let mode_flag = match mode {
        PullMode::FetchAll => unreachable!(),
        PullMode::FastForwardIfPossible => "--ff",
        PullMode::FastForwardOnly => "--ff-only",
        PullMode::Rebase => "--rebase",
    };
    let pull_result =
        if let Some((remote, remote_branch)) = current_branch_upstream_remote_and_branch(context) {
            run_merge_ort_command(
                cli,
                context,
                &[
                    "pull",
                    mode_flag,
                    "--progress",
                    "--",
                    &remote,
                    &remote_branch,
                ],
            )
        } else {
            run_merge_ort_command(cli, context, &["pull", mode_flag, "--progress"])
        };
    if let Err(err) = pull_result {
        if old_head.is_some() {
            sync_auto_merged_submodules_during_merge(cli, context);
        }
        return Err(err);
    }
    update_submodules_after_pull(cli, context, old_head.as_deref());
    Ok(())
}

pub use githunk_core::ops::{BatchPullOutcome, BatchPullStrategy};

/// Safely pulls a single repository as part of a Workspace batch-pull sweep.
///
/// Inspects repository state first so missing paths, active merge/rebase/bisect
/// operations, detached/unborn HEADs, missing upstreams, and (in `--ff-only`
/// mode) dirty tracked changes are skipped without mutating the working tree.
/// Always returns a fresh [`crate::RepoBadgeStatus`] captured after the attempt.
pub fn batch_pull_repository(
    cli: &GitCli,
    path: &Path,
    strategy: BatchPullStrategy,
) -> (BatchPullOutcome, crate::RepoBadgeStatus) {
    let before = crate::inspect_repo_badge_status_with_cli(path, cli);
    if before.missing {
        return (
            BatchPullOutcome::Failed("Repository path not found".to_owned()),
            before,
        );
    }
    if before.operation.is_some() {
        return (BatchPullOutcome::SkippedOperationInProgress, before);
    }
    if before.branch.is_none() || before.is_unborn {
        return (BatchPullOutcome::SkippedDetachedOrUnborn, before);
    }
    if !before.has_upstream {
        return (BatchPullOutcome::SkippedNoUpstream, before);
    }
    if before.conflicted > 0 {
        return (BatchPullOutcome::SkippedDirty, before);
    }
    if strategy == BatchPullStrategy::FastForwardOnly && (before.staged > 0 || before.unstaged > 0)
    {
        return (BatchPullOutcome::SkippedDirty, before);
    }

    let context = match RepoContext::open(path) {
        Ok(ctx) => ctx,
        Err(err) => return (BatchPullOutcome::Failed(err.to_string()), before),
    };
    let before_head = head_oid_hex(&context);

    let pull_result = match strategy {
        BatchPullStrategy::FastForwardOnly => {
            pull_with_mode(cli, &context, PullMode::FastForwardOnly)
        }
        BatchPullStrategy::RebaseAutostash => {
            let old_head = if repo_has_submodules(&context) {
                before_head.clone()
            } else {
                None
            };
            let res = if let Some((remote, remote_branch)) =
                current_branch_upstream_remote_and_branch(&context)
            {
                run_merge_ort_command(
                    cli,
                    &context,
                    &[
                        "pull",
                        "--rebase",
                        "--autostash",
                        "--progress",
                        "--",
                        &remote,
                        &remote_branch,
                    ],
                )
            } else {
                run_merge_ort_command(
                    cli,
                    &context,
                    &["pull", "--rebase", "--autostash", "--progress"],
                )
            };
            if res.is_ok() {
                update_submodules_after_pull(cli, &context, old_head.as_deref());
            }
            res
        }
    };

    let after = crate::inspect_repo_badge_status_with_cli(path, cli);
    match pull_result {
        Ok(()) => {
            let after_head = head_oid_hex(&context);
            if before_head != after_head {
                (BatchPullOutcome::Updated, after)
            } else {
                (BatchPullOutcome::UpToDate, after)
            }
        }
        Err(err) => {
            let msg = err.to_string();
            let lower = msg.to_ascii_lowercase();
            let outcome = if lower.contains("not possible to fast-forward")
                || lower.contains("diverging branches")
                || lower.contains("need to specify how to reconcile")
                || lower.contains("cannot fast-forward")
            {
                BatchPullOutcome::Diverged(msg)
            } else if lower.contains("uncommitted changes")
                || lower.contains("unstaged changes")
                || lower.contains("overwritten by merge")
                || lower.contains("overwritten by checkout")
            {
                BatchPullOutcome::SkippedDirty
            } else {
                BatchPullOutcome::Failed(msg)
            };
            (outcome, after)
        }
    }
}

/// Fast-forward if possible, matching GitKraken's default Pull behavior
/// (`git pull --ff`): fast-forwards when linear and creates a merge commit only
/// when the branch has diverged.
pub fn pull(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    pull_with_mode(cli, context, PullMode::FastForwardIfPossible)
}

pub fn push(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["push", "--progress"])
}

pub fn push_force(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["push", "--force", "--progress"])
}

/// Fast-forwards a non-HEAD local branch directly from its remote tracking
/// branch without checking it out (`git fetch <remote> <remote_branch>:<local_branch>`).
pub fn pull_branch(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    remote_branch: &str,
    local_branch: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    validate_branch_name(remote_branch)?;
    validate_branch_name(local_branch)?;
    let refspec = format!("{remote_branch}:{local_branch}");
    cli.run(
        &context.work_dir,
        &["fetch", "--progress", "--", remote, &refspec],
    )
}

/// Pushes a specific local branch (including non-HEAD branches) to a remote
/// (`git push <remote> <local_branch>:<remote_branch>`).
pub fn push_branch(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    local_branch: &str,
    remote_branch: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    validate_branch_name(local_branch)?;
    validate_branch_name(remote_branch)?;
    let refspec = format!("{local_branch}:{remote_branch}");
    cli.run(
        &context.work_dir,
        &["push", "--progress", "--", remote, &refspec],
    )
}

/// Force-pushes a specific local branch to a remote
/// (`git push --force <remote> <local_branch>:<remote_branch>`).
pub fn push_branch_force(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    local_branch: &str,
    remote_branch: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    validate_branch_name(local_branch)?;
    validate_branch_name(remote_branch)?;
    let refspec = format!("{local_branch}:{remote_branch}");
    cli.run(
        &context.work_dir,
        &["push", "--force", "--progress", "--", remote, &refspec],
    )
}

/// Returns `true` when `error` is a `git push` rejection caused by the remote
/// having commits not present locally (non-fast-forward / fetch first).
pub fn is_push_rejected_non_fast_forward(error: &CliError) -> bool {
    let CliError::Failed { stderr, .. } = error else {
        return false;
    };
    githunk_core::is_push_rejected_non_fast_forward_stderr(stderr)
}

/// Returns `true` when `error` is a `git pull` failure caused by the current
/// branch having no upstream tracking branch configured.
pub fn is_pull_no_tracking_information(error: &CliError) -> bool {
    let CliError::Failed { stderr, .. } = error else {
        return false;
    };
    githunk_core::is_pull_no_tracking_information_stderr(stderr)
}

/// Returns `true` when a failed Git CLI command mentions `git-lfs` / `git lfs`
/// in its `stderr` (for example `git-lfs filter-process: git-lfs: command not found`).
pub fn error_mentions_git_lfs(error: &CliError) -> bool {
    let CliError::Failed { stderr, .. } = error else {
        return false;
    };
    githunk_core::error_mentions_git_lfs_stderr(stderr)
}

/// Checks whether `git lfs` is callable in the current `GitCli` environment by
/// invoking `git lfs version`. Using `git` itself respects both `PATH` and
/// Git's own `exec-path` across macOS, Windows, and Linux.
pub fn is_git_lfs_available(cli: &GitCli, work_dir: &Path) -> bool {
    cli.output(work_dir, &["lfs", "version"], None).is_ok()
}

/// Returns `true` when `error` mentions Git LFS and `git lfs version` fails in
/// the current `GitCli` environment.
pub fn is_missing_git_lfs_error(cli: &GitCli, work_dir: &Path, error: &CliError) -> bool {
    error_mentions_git_lfs(error) && !is_git_lfs_available(cli, work_dir)
}

pub(super) fn attributes_file_uses_lfs(path: &Path) -> bool {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return false;
    };
    contents.lines().any(|line| {
        let trimmed = line.trim();
        !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && trimmed
                .split_whitespace()
                .any(|token| token.eq_ignore_ascii_case("filter=lfs"))
    })
}

/// Fast, zero-subprocess check for whether the repository at `work_dir` uses
/// Git LFS (via `.gitattributes`, `.git/info/attributes`, or `.git/lfs/`).
pub fn repo_uses_git_lfs(work_dir: &Path) -> bool {
    if attributes_file_uses_lfs(&work_dir.join(".gitattributes")) {
        return true;
    }
    let Ok(repo) = crate::open_repo_cached(work_dir) else {
        return false;
    };
    let common_dir = repo.common_dir();
    if attributes_file_uses_lfs(&common_dir.join("info").join("attributes")) {
        return true;
    }
    common_dir.join("lfs").is_dir()
}

/// Returns `true` when the repository uses Git LFS and `git lfs version` is
/// unavailable in the current `GitCli` environment. Non-LFS repositories return
/// `false` without spawning any subprocess.
pub fn repo_is_missing_git_lfs(cli: &GitCli, work_dir: &Path) -> bool {
    repo_uses_git_lfs(work_dir) && !is_git_lfs_available(cli, work_dir)
}

/// Pulls `remote_branch` from `remote` using `mode` and, when `local_branch`
/// is provided, sets `<remote>/<remote_branch>` as its upstream tracking branch.
pub fn pull_from_remote_branch_and_track(
    cli: &GitCli,
    context: &RepoContext,
    mode: PullMode,
    remote: &str,
    remote_branch: &str,
    local_branch: Option<&str>,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    validate_branch_name(remote_branch)?;
    if let Some(local) = local_branch {
        validate_branch_name(local)?;
    }
    let mode_flag = match mode {
        PullMode::FetchAll | PullMode::FastForwardIfPossible => "--ff",
        PullMode::FastForwardOnly => "--ff-only",
        PullMode::Rebase => "--rebase",
    };
    let old_head = if repo_has_submodules(context) {
        head_oid_hex(context)
    } else {
        None
    };
    if let Err(err) = run_merge_ort_command(
        cli,
        context,
        &["pull", mode_flag, "--progress", "--", remote, remote_branch],
    ) {
        if old_head.is_some() {
            sync_auto_merged_submodules_during_merge(cli, context);
        }
        return Err(err);
    }
    update_submodules_after_pull(cli, context, old_head.as_deref());
    if let Some(local) = local_branch {
        let tracking = format!("{remote}/{remote_branch}");
        if set_upstream(cli, context, &tracking, local).is_err() {
            let refspec =
                format!("refs/heads/{remote_branch}:refs/remotes/{remote}/{remote_branch}");
            let _ = cli.run(&context.work_dir, &["fetch", "--", remote, &refspec]);
            set_upstream(cli, context, &tracking, local)?;
        }
    }
    Ok(())
}

/// Returns `true` when `error` is a `git push` failure caused by the current
/// branch having no upstream branch configured.
pub fn is_push_no_upstream_branch(error: &CliError) -> bool {
    let CliError::Failed { stderr, .. } = error else {
        return false;
    };
    githunk_core::is_push_no_upstream_branch_stderr(stderr)
}

/// Returns `true` when `error` is a `git push` failure caused by `push.default = simple`
/// rejecting a push because the configured upstream branch name does not match the
/// local branch name.
pub fn is_push_upstream_branch_mismatch(error: &CliError) -> bool {
    let CliError::Failed { stderr, .. } = error else {
        return false;
    };
    githunk_core::is_push_upstream_branch_mismatch_stderr(stderr)
}

/// Pushes `local_branch` to `remote_branch` on `remote` and sets it as the
/// upstream tracking branch (`git push --set-upstream --progress -- <remote> <local>:<remote>`).
pub fn push_to_remote_branch_and_track(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    local_branch: &str,
    remote_branch: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    validate_branch_name(local_branch)?;
    validate_branch_name(remote_branch)?;
    let refspec = format!("{local_branch}:{remote_branch}");
    cli.run(
        &context.work_dir,
        &[
            "push",
            "--set-upstream",
            "--progress",
            "--",
            remote,
            &refspec,
        ],
    )
}
