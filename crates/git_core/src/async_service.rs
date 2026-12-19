use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures::channel::mpsc;
use githunk_backend::{
    AsyncActivityBackend, AsyncDeliveryRunner, AsyncRepoAdvancedService, AsyncRepoReadService,
    AsyncRepoWatchService, AsyncRepoWriteService, BackendError, BoxFuture, GitBackendCapabilities,
    GitUserIdentity, RefreshSnapshotRequest, RefreshSnapshotSmartOutcome, RepoServiceBundle,
    WatchSubscription,
};
use githunk_executor::{
    CancellationToken, GitExecutor, GitExecutorPool, LatestTaskSlot, MutationGate,
};
use githunk_git_types::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, BatchPullOutcome,
    BatchPullStrategy, BisectMark, BisectStatus, CommitHistory, CommitLineStats, CommitPair,
    CommitPatchKind, ConflictStages, FileBlame, FileChange, FileDiff, FileHistoryEntry,
    HistoryLoadTimings, HistoryVisibility, IncrementalHeaderScanOutcome, LocalRefsSnapshot,
    PullMode, RangeAuthorSummary, RebasePlanItem, ReflogEntry, RemoteAndTagRefsSnapshot,
    RepoBadgeStatus, RepoContext, RepoFilePreview, RepoOrigin, RepoSnapshot, RepoTargetKind,
    ResetMode, ResolvedRepoTarget, Rewrite, SnapshotRefreshTimings, SubmoduleConflictResolution,
    WatchScope,
};
use parking_lot::{Mutex, RwLock};

use crate::cli_runner::GitCli;
use crate::error::{
    ActivityError, CliError, CommitActionError, ContextError, DiffError, HistoryError,
    RewriteError, SnapshotError,
};

fn map_cli_err(err: CliError) -> BackendError {
    match err {
        CliError::Cancelled { .. } => BackendError::Cancelled,
        CliError::Failed { stderr, .. } => BackendError::Git(stderr),
        other => BackendError::Git(other.to_string()),
    }
}

fn map_snapshot_err(err: SnapshotError) -> BackendError {
    match err {
        SnapshotError::Cli(cli) => map_cli_err(cli),
        other => BackendError::Git(other.to_string()),
    }
}

fn map_history_err(err: HistoryError) -> BackendError {
    match err {
        HistoryError::Cli(cli) => map_cli_err(cli),
        other => BackendError::Git(other.to_string()),
    }
}

fn map_diff_err(err: DiffError) -> BackendError {
    BackendError::Git(err.to_string())
}

fn map_context_err(err: ContextError) -> BackendError {
    BackendError::Git(err.to_string())
}

fn map_commit_action_err(err: CommitActionError) -> BackendError {
    match err {
        CommitActionError::Cli(cli) => map_cli_err(cli),
        other => BackendError::Git(other.to_string()),
    }
}

fn map_rewrite_err(err: RewriteError) -> BackendError {
    match err {
        RewriteError::Cli(cli) => map_cli_err(cli),
        other => BackendError::Git(other.to_string()),
    }
}

fn map_activity_err(err: ActivityError) -> BackendError {
    match err {
        ActivityError::Cli(cli) => map_cli_err(cli),
        ActivityError::InvalidRef(val) => BackendError::InvalidInput(val),
        other => BackendError::Git(other.to_string()),
    }
}

/// Local filesystem + `gix` + [`GitCli`] implementation of all asynchronous
/// repository traits, scheduled onto the dedicated [`GitExecutor`] pools.
#[derive(Clone, Default)]
pub struct LocalAsyncGitService {
    cli: Arc<RwLock<GitCli>>,
    runner: Option<AsyncDeliveryRunner>,
    refresh_slots: Arc<Mutex<HashMap<PathBuf, LatestTaskSlot>>>,
}

impl std::fmt::Debug for LocalAsyncGitService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalAsyncGitService")
            .field("cli", &*self.cli.read())
            .finish()
    }
}

impl LocalAsyncGitService {
    pub fn new(cli: GitCli) -> Self {
        Self {
            cli: Arc::new(RwLock::new(cli)),
            runner: None,
            refresh_slots: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_runner(cli: GitCli, runner: AsyncDeliveryRunner) -> Self {
        Self {
            cli: Arc::new(RwLock::new(cli)),
            runner: Some(runner),
            refresh_slots: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn cli(&self) -> GitCli {
        self.cli.read().clone()
    }

    /// Updates the wrapped [`GitCli`] (e.g. after asynchronous login-shell
    /// environment capture) for both Git operations and linked activity scans.
    pub fn set_cli(&self, cli: GitCli) {
        *self.cli.write() = cli;
    }

    pub fn activity_backend(&self) -> Rc<LocalAsyncActivityBackend> {
        Rc::new(LocalAsyncActivityBackend {
            cli: Arc::clone(&self.cli),
            runner: self.runner.clone(),
        })
    }

    fn refresh_slot_for(&self, path: &Path) -> LatestTaskSlot {
        self.refresh_slots
            .lock()
            .entry(path.to_path_buf())
            .or_default()
            .clone()
    }

    fn spawn_git<T: Send + 'static>(
        &self,
        pool: GitExecutorPool,
        task: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let inner_rx = GitExecutor::global().spawn_oneshot(pool, task);
        if let Some(deliver) = &self.runner {
            let (tx, rx) = futures::channel::oneshot::channel();
            deliver(Box::new(move || {
                let result = futures::executor::block_on(inner_rx)
                    .map_err(|_| BackendError::Transport("git worker task dropped".to_owned()))
                    .and_then(|res| res);
                let _ = tx.send(result);
            }));
            Box::pin(async move {
                rx.await
                    .map_err(|_| BackendError::Transport("git worker task dropped".to_owned()))?
            })
        } else {
            Box::pin(async move {
                inner_rx
                    .await
                    .map_err(|_| BackendError::Transport("git worker task dropped".to_owned()))?
            })
        }
    }

    fn spawn_git_latest<T: Send + 'static>(
        &self,
        pool: GitExecutorPool,
        slot: &LatestTaskSlot,
        task: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let inner_rx = GitExecutor::global().spawn_latest_oneshot(pool, slot, task);
        if let Some(deliver) = &self.runner {
            let (tx, rx) = futures::channel::oneshot::channel();
            deliver(Box::new(move || {
                let result = futures::executor::block_on(inner_rx)
                    .map_err(|_| BackendError::Cancelled)
                    .and_then(|res| res);
                let _ = tx.send(result);
            }));
            Box::pin(async move { rx.await.map_err(|_| BackendError::Cancelled)? })
        } else {
            Box::pin(async move { inner_rx.await.map_err(|_| BackendError::Cancelled)? })
        }
    }

    fn spawn_git_write<T: Send + 'static>(
        &self,
        pool: GitExecutorPool,
        common_dir: PathBuf,
        task: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        self.spawn_git(pool, move || {
            MutationGate::global().with_write(&common_dir, task)
        })
    }

    pub fn into_bundle(self: Rc<Self>) -> Rc<RepoServiceBundle> {
        Rc::new(RepoServiceBundle {
            origin: RepoOrigin::Local,
            capabilities: GitBackendCapabilities::local_full(),
            read: Rc::clone(&self) as Rc<dyn AsyncRepoReadService>,
            write: Rc::clone(&self) as Rc<dyn AsyncRepoWriteService>,
            advanced: Rc::clone(&self) as Rc<dyn AsyncRepoAdvancedService>,
            watch: self as Rc<dyn AsyncRepoWatchService>,
        })
    }
}

fn history_page_pool(limit: usize) -> GitExecutorPool {
    if limit > githunk_git_types::HISTORY_FIRST_PAGE_SIZE {
        GitExecutorPool::BackgroundHistory
    } else {
        GitExecutorPool::RepoLoad
    }
}

fn resolve_repository_target_sync_impl(path: &Path) -> Result<ResolvedRepoTarget, BackendError> {
    match crate::resolve_repository_target(path) {
        Ok(resolved) => Ok(resolved),
        Err(err) => {
            if matches!(
                std::fs::metadata(path),
                Err(fs_err) if fs_err.kind() == std::io::ErrorKind::NotFound
            ) {
                return Err(BackendError::NotFound(err.to_string()));
            }
            Err(map_context_err(err))
        }
    }
}

/// Scans a workspace folder for valid Git repositories (checking direct
/// children and one nested level for grouped folders), filtering out invalid
/// directories and deduplicating by common git directory.
pub fn discover_workspace_repositories(root: &Path) -> Vec<PathBuf> {
    const SKIP_DIRS: &[&str] = &[
        "node_modules",
        "target",
        "vendor",
        "build",
        "dist",
        "__pycache__",
        "venv",
    ];

    let mut seen_roots = HashSet::new();
    let mut found = Vec::new();

    if let Ok(entries) = std::fs::read_dir(root) {
        let mut child_dirs: Vec<PathBuf> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str.starts_with('.') || SKIP_DIRS.contains(&name_str.as_ref()) {
                    return None;
                }
                path.is_dir().then_some(path)
            })
            .collect();
        child_dirs.sort();

        for child in child_dirs {
            if try_collect_git_repo(&child, &mut seen_roots, &mut found) {
                continue;
            }
            if let Ok(grand_entries) = std::fs::read_dir(&child) {
                let mut grand_dirs: Vec<PathBuf> = grand_entries
                    .flatten()
                    .filter_map(|entry| {
                        let path = entry.path();
                        let name = entry.file_name();
                        let name_str = name.to_string_lossy();
                        if name_str.starts_with('.') || SKIP_DIRS.contains(&name_str.as_ref()) {
                            return None;
                        }
                        path.is_dir().then_some(path)
                    })
                    .collect();
                grand_dirs.sort();
                for grand in grand_dirs {
                    try_collect_git_repo(&grand, &mut seen_roots, &mut found);
                }
            }
        }
    }

    if found.is_empty() {
        try_collect_git_repo(root, &mut seen_roots, &mut found);
    }

    found.sort();
    found
}

fn try_collect_git_repo(
    dir: &Path,
    seen_roots: &mut HashSet<PathBuf>,
    found: &mut Vec<PathBuf>,
) -> bool {
    if !dir.join(".git").exists() {
        return false;
    }
    let Ok(resolved) = crate::resolve_repository_target(dir) else {
        return false;
    };
    if matches!(resolved.kind, RepoTargetKind::Submodule) {
        return true;
    }
    if seen_roots.insert(resolved.root_work_dir.clone()) {
        found.push(resolved.root_work_dir);
    }
    true
}

impl AsyncRepoReadService for LocalAsyncGitService {
    fn try_resolve_repository_target_sync(
        &self,
        path: &Path,
    ) -> Option<Result<ResolvedRepoTarget, BackendError>> {
        Some(resolve_repository_target_sync_impl(path))
    }

    fn discover_workspace_repositories(
        &self,
        root: PathBuf,
    ) -> BoxFuture<'_, Result<Vec<PathBuf>, BackendError>> {
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            Ok(discover_workspace_repositories(&root))
        })
    }

    fn resolve_repository_target(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<ResolvedRepoTarget, BackendError>> {
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            resolve_repository_target_sync_impl(&path)
        })
    }

    fn open_repo_context(&self, path: PathBuf) -> BoxFuture<'_, Result<RepoContext, BackendError>> {
        use crate::context::RepoContextExt as _;
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            RepoContext::open(&path).map_err(map_context_err)
        })
    }

    fn load_snapshot_head_only(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            crate::load_snapshot_head_only(&path).map_err(map_snapshot_err)
        })
    }

    fn load_local_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<LocalRefsSnapshot, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            crate::load_local_refs(&context, &cli).map_err(map_snapshot_err)
        })
    }

    fn load_remote_and_tag_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<RemoteAndTagRefsSnapshot, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            crate::load_remote_and_tag_refs(&context, &cli).map_err(map_snapshot_err)
        })
    }

    fn load_working_tree_snapshot(
        &self,
        snapshot: RepoSnapshot,
        scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            crate::load_working_tree_snapshot_with_options(snapshot, &cli, scan_other_worktrees)
                .map_err(map_snapshot_err)
        })
    }

    fn load_snapshot_with_parents(
        &self,
        path: PathBuf,
        parent_stack: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            crate::load_snapshot_with_parents_with_timings(&path, parent_stack, &cli)
                .map_err(map_snapshot_err)
        })
    }

    fn refresh_snapshot_scoped(
        &self,
        previous: RepoSnapshot,
        scope: WatchScope,
        scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            crate::refresh_snapshot_scoped_with_timings(
                &previous,
                scope,
                scan_other_worktrees,
                &cli,
            )
            .map_err(map_snapshot_err)
        })
    }

    fn refresh_snapshot_smart(
        &self,
        request: RefreshSnapshotRequest,
    ) -> BoxFuture<'_, Result<RefreshSnapshotSmartOutcome, BackendError>> {
        use crate::context::RepoContextExt as _;

        let cli = self.cli();
        let slot = self.refresh_slot_for(&request.path);
        let enqueued_at = std::time::Instant::now();
        self.spawn_git_latest(GitExecutorPool::RepoLoad, &slot, move || {
            let queue_ms = enqueued_at.elapsed().as_millis() as u64;
            let cancel = request.cancel;
            if cancel.is_cancelled() {
                return Ok(RefreshSnapshotSmartOutcome::Skipped);
            }
            let path = request.path;
            let parent_stack = request.parent_stack;
            let previous_snapshot = request.previous_snapshot;
            let scope = request.scope;
            let scan_other_worktrees = request.scan_other_worktrees;
            let allow_try_read_gate = request.allow_try_read_gate;
            let probe = request.probe;

            let has_live_snapshot = previous_snapshot
                .as_ref()
                .is_some_and(|prev| prev.context.work_dir == path);
            let gate_dir = if let Some(prev) = previous_snapshot.as_ref()
                && prev.context.work_dir == path
            {
                prev.context.common_dir.clone()
            } else {
                RepoContext::open(&path)
                    .map(|ctx| ctx.common_dir)
                    .unwrap_or_else(|_| path.clone())
            };
            let lock_started = std::time::Instant::now();
            let run_refresh = || {
                let lock_ms = lock_started.elapsed().as_millis() as u64;
                let mut stamp_ms = 0u64;
                let mut effective_scope = scope;
                if let (Some(probe), Some(prev)) = (probe, previous_snapshot.as_ref())
                    && prev.context.work_dir == path
                {
                    let stamp_started = std::time::Instant::now();
                    let (current_git_stamp, current_meta_stamp) = crate::git_stamps(&prev.context);
                    stamp_ms += stamp_started.elapsed().as_millis() as u64;
                    if probe.watcher_active
                        && probe.prev_git_stamp.is_some()
                        && current_git_stamp == probe.prev_git_stamp
                    {
                        return Ok::<RefreshSnapshotSmartOutcome, SnapshotError>(
                            RefreshSnapshotSmartOutcome::Unchanged {
                                git_stamp: current_git_stamp,
                                meta_stamp: current_meta_stamp,
                            },
                        );
                    }
                    if !scan_other_worktrees
                        && probe.prev_meta_stamp.is_some()
                        && current_meta_stamp == probe.prev_meta_stamp
                    {
                        effective_scope = Some(WatchScope::WORKTREE_FILES);
                    }
                }
                let (snapshot, timings) = match (previous_snapshot, effective_scope) {
                    (Some(prev), Some(watch_scope)) if prev.context.work_dir == path => {
                        crate::refresh_snapshot_scoped_with_timings(
                            &prev,
                            watch_scope,
                            scan_other_worktrees,
                            &cli,
                        )?
                    }
                    (Some(prev), None)
                        if !scan_other_worktrees && prev.context.work_dir == path =>
                    {
                        crate::refresh_snapshot_scoped_with_timings(
                            &prev,
                            WatchScope::ALL,
                            false,
                            &cli,
                        )?
                    }
                    _ => crate::load_snapshot_with_parents_with_timings(&path, parent_stack, &cli)?,
                };
                let post_stamp_started = std::time::Instant::now();
                let (git_stamp, meta_stamp) = crate::git_stamps(&snapshot.context);
                stamp_ms += post_stamp_started.elapsed().as_millis() as u64;
                Ok(RefreshSnapshotSmartOutcome::Snapshot {
                    snapshot: Box::new(snapshot),
                    git_stamp,
                    meta_stamp,
                    queue_ms,
                    lock_ms,
                    stamp_ms,
                    timings,
                })
            };
            let output = if has_live_snapshot && allow_try_read_gate {
                MutationGate::global().try_with_read(&gate_dir, run_refresh)
            } else {
                MutationGate::global().with_read_cancellable(&gate_dir, &cancel, run_refresh)
            };
            if cancel.is_cancelled() {
                return Ok(RefreshSnapshotSmartOutcome::Skipped);
            }
            match output {
                Some(result) => result.map_err(map_snapshot_err),
                None => Ok(RefreshSnapshotSmartOutcome::Skipped),
            }
        })
    }

    fn git_metadata_stamp(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<u64>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(crate::git_metadata_stamp(&context))
        })
    }

    fn git_index_and_metadata_stamp(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<u64>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(crate::git_index_and_metadata_stamp(&context))
        })
    }

    fn git_stamps(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(Option<u64>, Option<u64>), BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(crate::git_stamps(&context))
        })
    }

    fn inspect_repo_badge_status(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoBadgeStatus, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(crate::inspect_repo_badge_status_with_cli(&path, &cli))
        })
    }

    fn load_history_first_page_fast(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let cli = self.cli();
        let enqueued_at = std::time::Instant::now();
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            let queue_ms = enqueued_at.elapsed().as_millis() as u64;
            let walk_started = std::time::Instant::now();
            let mut history =
                crate::load_history_first_page_fast(&context, &cli, head, limit, &visibility)
                    .map_err(map_history_err)?;
            history.timings = HistoryLoadTimings {
                queue_ms,
                walk_ms: walk_started.elapsed().as_millis() as u64,
            };
            Ok(history)
        })
    }

    fn load_history_page_with_visibility(
        &self,
        context: RepoContext,
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let cli = self.cli();
        let enqueued_at = std::time::Instant::now();
        self.spawn_git(history_page_pool(limit), move || {
            let queue_ms = enqueued_at.elapsed().as_millis() as u64;
            let walk_started = std::time::Instant::now();
            let mut history =
                crate::load_history_page_with_visibility(&context, &cli, limit, &visibility)
                    .map_err(map_history_err)?;
            history.timings = HistoryLoadTimings {
                queue_ms,
                walk_ms: walk_started.elapsed().as_millis() as u64,
            };
            Ok(history)
        })
    }

    fn load_history_with_visibility(
        &self,
        context: RepoContext,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let cli = self.cli();
        let enqueued_at = std::time::Instant::now();
        self.spawn_git(GitExecutorPool::BackgroundHistory, move || {
            let queue_ms = enqueued_at.elapsed().as_millis() as u64;
            let walk_started = std::time::Instant::now();
            let mut history = crate::load_history_with_visibility(&context, &cli, &visibility)
                .map_err(map_history_err)?;
            history.timings = HistoryLoadTimings {
                queue_ms,
                walk_ms: walk_started.elapsed().as_millis() as u64,
            };
            Ok(history)
        })
    }

    fn load_history_at_head_with_visibility(
        &self,
        context: RepoContext,
        head: [u8; 20],
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let cli = self.cli();
        let enqueued_at = std::time::Instant::now();
        self.spawn_git(GitExecutorPool::BackgroundHistory, move || {
            let queue_ms = enqueued_at.elapsed().as_millis() as u64;
            let walk_started = std::time::Instant::now();
            let mut history =
                crate::load_history_at_head_with_visibility(&context, &cli, head, &visibility)
                    .map_err(map_history_err)?;
            history.timings = HistoryLoadTimings {
                queue_ms,
                walk_ms: walk_started.elapsed().as_millis() as u64,
            };
            Ok(history)
        })
    }

    fn load_history_page_at_head(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let cli = self.cli();
        let enqueued_at = std::time::Instant::now();
        self.spawn_git(history_page_pool(limit), move || {
            let queue_ms = enqueued_at.elapsed().as_millis() as u64;
            let walk_started = std::time::Instant::now();
            let mut history =
                crate::load_history_page_at_head(&context, &cli, head, limit, &visibility)
                    .map_err(map_history_err)?;
            history.timings = HistoryLoadTimings {
                queue_ms,
                walk_ms: walk_started.elapsed().as_millis() as u64,
            };
            Ok(history)
        })
    }

    fn load_commit_files(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_commit_files(&context, &cli, oid).map_err(map_history_err)
        })
    }

    fn load_commit_pair_files(
        &self,
        context: RepoContext,
        pair: CommitPair,
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_commit_pair_files(&context, &cli, pair).map_err(map_history_err)
        })
    }

    fn commit_worktree_files(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::commit_worktree_files(&context, &cli, oid).map_err(map_history_err)
        })
    }

    fn load_commit_patch(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        kind: CommitPatchKind,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_commit_patch(&context, &cli, oid, kind).map_err(map_commit_action_err)
        })
    }

    fn load_commit_body(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(crate::load_commit_body(&context, oid))
        })
    }

    fn load_worktree_file_diffs(
        &self,
        context: RepoContext,
        changes: Vec<FileChange>,
        staged: bool,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_worktree_file_diffs(&context, &changes, staged).map_err(map_diff_err)
        })
    }

    fn load_commit_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_commit_file_diffs(&context, &oid, &changes).map_err(map_diff_err)
        })
    }

    fn load_commit_pair_file_diffs(
        &self,
        context: RepoContext,
        pair: CommitPair,
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_commit_pair_file_diffs(&context, pair, &changes).map_err(map_diff_err)
        })
    }

    fn load_commit_worktree_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_commit_worktree_file_diffs(&context, &oid, &changes).map_err(map_diff_err)
        })
    }

    fn load_submodule_conflict_diff(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<Option<FileDiff>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_submodule_conflict_diff(&context, &path).map_err(map_diff_err)
        })
    }

    fn load_conflict_stages(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<ConflictStages, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_conflict_stages(&context, &path).map_err(map_diff_err)
        })
    }

    fn load_repo_file_content(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoFilePreview, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_repo_file_content(&context, &path).map_err(map_diff_err)
        })
    }

    fn list_repository_files(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Vec<PathBuf>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::list_repository_files(&cli, &context).map_err(map_cli_err)
        })
    }

    fn head_commit_message(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::head_commit_message(&cli, &context).map_err(map_cli_err)
        })
    }

    fn load_commit_template(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_commit_template(&cli, &context).map_err(map_cli_err)
        })
    }

    fn load_merge_message(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            let Ok(canon_git_dir) = std::fs::canonicalize(&context.git_dir) else {
                return Ok(None);
            };
            let Ok(canon_msg) = std::fs::canonicalize(context.git_dir.join("MERGE_MSG")) else {
                return Ok(None);
            };
            if !canon_msg.starts_with(&canon_git_dir) {
                return Ok(None);
            }
            Ok(std::fs::read_to_string(&canon_msg).ok())
        })
    }

    fn read_git_user_identity(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<GitUserIdentity, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            let read_key = |key: &str| {
                cli.output_unchecked(&context.work_dir, &["config", "--get", key], None)
                    .ok()
                    .filter(|out| out.status.success())
                    .and_then(|out| {
                        let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                        (!text.is_empty()).then_some(text)
                    })
            };
            Ok((read_key("user.name"), read_key("user.email")))
        })
    }

    fn resolve_head_hex(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            if let Some(hex) = crate::operations::resolve_head_hex(&context) {
                return Ok(Some(hex));
            }
            let out = cli
                .output_unchecked(&context.work_dir, &["rev-parse", "HEAD"], None)
                .map_err(map_cli_err)?;
            if !out.status.success() {
                return Ok(None);
            }
            let hex = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            Ok((!hex.is_empty()).then_some(hex))
        })
    }

    fn resolve_ref_hex(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            let trimmed = reference.trim();
            if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains('\0') {
                return Err(BackendError::InvalidInput(format!(
                    "invalid reference: {reference}"
                )));
            }
            if let Some(hex) = crate::operations::resolve_ref_hex(&context, trimmed) {
                return Ok(Some(hex));
            }
            let out = cli
                .output_unchecked(&context.work_dir, &["rev-parse", "--verify", trimmed], None)
                .map_err(map_cli_err)?;
            if !out.status.success() {
                return Ok(None);
            }
            let hex = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            Ok((!hex.is_empty()).then_some(hex))
        })
    }

    fn tag_annotation(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::tag_annotation(&cli, &context, &tag).map_err(map_cli_err)
        })
    }

    fn merge_base_oid(
        &self,
        context: RepoContext,
        left: String,
        right: String,
    ) -> BoxFuture<'_, Result<Option<[u8; 20]>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::merge_base_oid(&context, &cli, &left, &right).map_err(map_activity_err)
        })
    }

    fn is_ancestor_oid(
        &self,
        context: RepoContext,
        ancestor: [u8; 20],
        descendant: [u8; 20],
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::is_ancestor_oid(&context, &cli, ancestor, descendant).map_err(map_activity_err)
        })
    }

    fn load_range_author_summary(
        &self,
        context: RepoContext,
        base_oid: [u8; 20],
        target_oid: [u8; 20],
        use_mailmap: bool,
    ) -> BoxFuture<'_, Result<RangeAuthorSummary, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_range_author_summary(&context, &cli, base_oid, target_oid, use_mailmap)
                .map_err(map_activity_err)
        })
    }

    fn scan_repo_line_stats_for_oids(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::scan_repo_line_stats_for_oids(&context, &cli, &oids).map_err(map_activity_err)
        })
    }

    fn repo_has_remotes(&self, context: RepoContext) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(crate::repo_has_remotes(&context))
        })
    }

    fn repo_has_fetchable_submodules(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(crate::repo_has_fetchable_submodules(&context))
        })
    }

    fn repo_uses_git_lfs(&self, context: RepoContext) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(crate::repo_uses_git_lfs(&context.work_dir))
        })
    }

    fn is_git_lfs_available(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(crate::is_git_lfs_available(&cli, &context.work_dir))
        })
    }

    fn evict_repo_cache(&self, work_dir: &Path, common_dir: Option<&Path>) {
        crate::evict_cached_repo(work_dir, common_dir);
        self.refresh_slots.lock().remove(work_dir);
        if let Some(common_dir) = common_dir {
            MutationGate::global().evict(common_dir);
        }
    }
}

impl AsyncRepoWriteService for LocalAsyncGitService {
    fn stage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::stage_file(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    fn stage_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::stage_directory(&cli, &context, &dir).map_err(map_cli_err),
        )
    }

    fn stage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::stage_all_changes(&cli, &context).map_err(map_cli_err),
        )
    }

    fn stage_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::stage_patch(&cli, &context, &patch).map_err(map_cli_err),
        )
    }

    fn unstage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::unstage_file(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    fn unstage_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::unstage_directory(&cli, &context, &dir).map_err(map_cli_err),
        )
    }

    fn unstage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::unstage_all_changes(&cli, &context).map_err(map_cli_err),
        )
    }

    fn unstage_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::unstage_patch(&cli, &context, &patch).map_err(map_cli_err),
        )
    }

    fn discard_file_changes(
        &self,
        context: RepoContext,
        path: PathBuf,
        is_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::discard_file_changes(&cli, &context, &path, is_untracked)
                    .map_err(map_cli_err)
            },
        )
    }

    fn discard_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::discard_all_changes(&cli, &context).map_err(map_cli_err),
        )
    }

    fn discard_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::discard_patch(&cli, &context, &patch).map_err(map_cli_err),
        )
    }

    fn discard_submodule_changes(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::discard_submodule_changes(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    fn delete_worktree_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::delete_worktree_file(&context, &path).map_err(map_cli_err),
        )
    }

    fn write_resolved_file(
        &self,
        context: RepoContext,
        path: PathBuf,
        content: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::write_resolved_file(&cli, &context, &path, &content).map_err(map_cli_err)
            },
        )
    }

    fn resolve_submodule_conflict(
        &self,
        context: RepoContext,
        path: PathBuf,
        resolution: SubmoduleConflictResolution,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::resolve_submodule_conflict(&cli, &context, &path, resolution)
                    .map_err(map_cli_err)
            },
        )
    }

    fn ignore_pattern(
        &self,
        context: RepoContext,
        pattern: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::ignore_pattern(&context, &pattern).map_err(map_cli_err),
        )
    }

    fn commit(
        &self,
        context: RepoContext,
        message: String,
        no_verify: bool,
        amend: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::commit(&cli, &context, &message, no_verify, amend).map_err(map_cli_err),
        )
    }

    fn commit_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
        message: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::commit_submodule(&cli, &context, &path, &message).map_err(map_cli_err),
        )
    }

    fn checkout_branch(
        &self,
        context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::checkout_branch(&cli, &context, &branch).map_err(map_cli_err),
        )
    }

    fn checkout_remote_branch(
        &self,
        context: RepoContext,
        remote_branch: String,
        local_branch: String,
        create_tracking: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::checkout_remote_branch(
                    &cli,
                    &context,
                    &remote_branch,
                    &local_branch,
                    create_tracking,
                )
                .map_err(map_cli_err)
            },
        )
    }

    fn checkout_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::checkout_commit(&cli, &context, &oid).map_err(map_cli_err),
        )
    }

    fn restore_file_from_revision(
        &self,
        context: RepoContext,
        revision: String,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                let rev = revision.trim();
                if rev.is_empty() || rev.starts_with('-') || rev.contains(['\0', '\n', '\r']) {
                    return Err(BackendError::InvalidInput(format!(
                        "invalid revision: {revision}"
                    )));
                }
                crate::resolve_worktree_path(&context.work_dir, &path)
                    .map_err(|e| BackendError::InvalidInput(e.to_string()))?;
                let path_str = path.to_string_lossy();
                cli.run(&context.work_dir, &["checkout", rev, "--", &path_str])
                    .map_err(map_cli_err)
            },
        )
    }

    fn checkout_tag(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::checkout_tag(&cli, &context, &tag).map_err(map_cli_err),
        )
    }

    fn create_branch(
        &self,
        context: RepoContext,
        name: String,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::create_branch(&cli, &context, &name, &oid).map_err(map_cli_err),
        )
    }

    fn delete_branch(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::delete_branch(&cli, &context, &name).map_err(map_cli_err),
        )
    }

    fn delete_remote_branch(
        &self,
        context: RepoContext,
        remote: String,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::delete_remote_branch(&cli, &context, &remote, &branch).map_err(map_cli_err)
            },
        )
    }

    fn rename_branch(
        &self,
        context: RepoContext,
        from: String,
        to: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::rename_branch(&cli, &context, &from, &to).map_err(map_cli_err),
        )
    }

    fn set_upstream(
        &self,
        context: RepoContext,
        tracking: String,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::set_upstream(&cli, &context, &tracking, &branch).map_err(map_cli_err),
        )
    }

    fn reset_branch_to_remote(
        &self,
        context: RepoContext,
        remote_branch: String,
        local_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::reset_branch_to_remote(&cli, &context, &remote_branch, &local_branch)
                    .map_err(map_cli_err)
            },
        )
    }

    fn create_tag(
        &self,
        context: RepoContext,
        name: String,
        oid: String,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::create_tag(&cli, &context, &name, &oid, message.as_deref())
                    .map_err(map_cli_err)
            },
        )
    }

    fn annotate_tag(
        &self,
        context: RepoContext,
        tag: String,
        message: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::annotate_tag(&cli, &context, &tag, &message).map_err(map_cli_err),
        )
    }

    fn delete_tag(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::delete_tag(&cli, &context, &tag).map_err(map_cli_err),
        )
    }

    fn delete_remote_tag(
        &self,
        context: RepoContext,
        remote: String,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::delete_remote_tag(&cli, &context, &remote, &tag).map_err(map_cli_err),
        )
    }

    fn push_tag(
        &self,
        context: RepoContext,
        remote: String,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::push_tag(&cli, &context, &remote, &tag).map_err(map_cli_err),
        )
    }

    fn stash_push(
        &self,
        context: RepoContext,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::stash_push(&cli, &context, message.as_deref()).map_err(map_cli_err),
        )
    }

    fn stash_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::stash_file(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    fn stash_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
        message: Option<String>,
        include_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::stash_directory(&cli, &context, &dir, message.as_deref(), include_untracked)
                    .map_err(map_cli_err)
            },
        )
    }

    fn stash_pop(
        &self,
        context: RepoContext,
        reference: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::stash_pop(&cli, &context, reference.as_deref()).map_err(map_cli_err),
        )
    }

    fn stash_apply(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::stash_apply(&cli, &context, &reference).map_err(map_cli_err),
        )
    }

    fn stash_drop(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::stash_drop(&cli, &context, &reference).map_err(map_cli_err),
        )
    }

    fn fetch_all(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::fetch_all(&cli, &context).map_err(map_cli_err),
        )
    }

    fn fetch_all_background(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::BackgroundFetch, move || {
            crate::fetch_all_background(&cli, &context).map_err(map_cli_err)
        })
    }

    fn fetch_all_background_with_timeout(
        &self,
        context: RepoContext,
        timeout: Duration,
        cancel: Option<CancellationToken>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::BackgroundFetch, move || {
            crate::fetch_all_background_with_timeout(&cli, &context, timeout, cancel.as_ref())
                .map_err(map_cli_err)
        })
    }

    fn fetch_remote(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::fetch_remote(&cli, &context, &name).map_err(map_cli_err),
        )
    }

    fn pull(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::pull(&cli, &context).map_err(map_cli_err),
        )
    }

    fn pull_with_mode(
        &self,
        context: RepoContext,
        mode: PullMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::pull_with_mode(&cli, &context, mode).map_err(map_cli_err),
        )
    }

    fn pull_branch(
        &self,
        context: RepoContext,
        remote: String,
        remote_branch: String,
        local_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::pull_branch(&cli, &context, &remote, &remote_branch, &local_branch)
                    .map_err(map_cli_err)
            },
        )
    }

    fn pull_from_remote_branch_and_track(
        &self,
        context: RepoContext,
        mode: PullMode,
        remote: String,
        remote_branch: String,
        local_branch: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::pull_from_remote_branch_and_track(
                    &cli,
                    &context,
                    mode,
                    &remote,
                    &remote_branch,
                    local_branch.as_deref(),
                )
                .map_err(map_cli_err)
            },
        )
    }

    fn batch_pull_repository(
        &self,
        path: PathBuf,
        strategy: BatchPullStrategy,
    ) -> BoxFuture<'_, Result<(BatchPullOutcome, RepoBadgeStatus), BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::BackgroundFetch, move || {
            use crate::context::RepoContextExt as _;
            if let Ok(ctx) = RepoContext::open(&path) {
                Ok(MutationGate::global().with_write(&ctx.common_dir, || {
                    crate::batch_pull_repository(&cli, &path, strategy)
                }))
            } else {
                Ok(crate::batch_pull_repository(&cli, &path, strategy))
            }
        })
    }

    fn push(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::push(&cli, &context).map_err(map_cli_err),
        )
    }

    fn push_force(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::push_force(&cli, &context).map_err(map_cli_err),
        )
    }

    fn push_branch(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::push_branch(&cli, &context, &remote, &local_branch, &remote_branch)
                    .map_err(map_cli_err)
            },
        )
    }

    fn push_branch_force(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::push_branch_force(&cli, &context, &remote, &local_branch, &remote_branch)
                    .map_err(map_cli_err)
            },
        )
    }

    fn push_to_remote_branch_and_track(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::push_to_remote_branch_and_track(
                    &cli,
                    &context,
                    &remote,
                    &local_branch,
                    &remote_branch,
                )
                .map_err(map_cli_err)
            },
        )
    }

    fn add_remote(
        &self,
        context: RepoContext,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::add_remote(&cli, &context, &name, &fetch_url, push_url.as_deref())
                    .map_err(map_cli_err)
            },
        )
    }

    fn edit_remote(
        &self,
        context: RepoContext,
        current_name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::edit_remote(
                    &cli,
                    &context,
                    &current_name,
                    &new_name,
                    &fetch_url,
                    push_url.as_deref(),
                )
                .map_err(map_cli_err)
            },
        )
    }

    fn remove_remote(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::remove_remote(&cli, &context, &name).map_err(map_cli_err),
        )
    }

    fn add_worktree(
        &self,
        context: RepoContext,
        path: PathBuf,
        branch: Option<String>,
        start: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::add_worktree(&cli, &context, &path, branch.as_deref(), &start)
                    .map_err(map_cli_err)
            },
        )
    }

    fn remove_worktree(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::remove_worktree(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    fn remove_worktree_force(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::remove_worktree_force(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    fn add_submodule(
        &self,
        context: RepoContext,
        url: String,
        path: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::add_submodule(&cli, &context, &url, path.as_deref()).map_err(map_cli_err)
            },
        )
    }

    fn init_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::init_submodule(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    fn update_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::update_submodule(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    fn remove_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::remove_submodule(&cli, &context, &path).map_err(map_cli_err),
        )
    }
}

impl AsyncRepoAdvancedService for LocalAsyncGitService {
    fn load_file_blame(
        &self,
        context: RepoContext,
        rev: Option<String>,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<FileBlame, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_file_blame(&context, &cli, rev.as_deref(), &path).map_err(map_cli_err)
        })
    }

    fn load_file_history(
        &self,
        context: RepoContext,
        path: PathBuf,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<FileHistoryEntry>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_file_history(&context, &cli, &path, limit).map_err(map_cli_err)
        })
    }

    fn load_line_history(
        &self,
        context: RepoContext,
        path: PathBuf,
        start_line: usize,
        end_line: usize,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<FileHistoryEntry>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_line_history(&context, &cli, &path, start_line, end_line, limit)
                .map_err(map_cli_err)
        })
    }

    fn load_reflog(
        &self,
        context: RepoContext,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<ReflogEntry>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_reflog(&context, &cli, limit).map_err(map_cli_err)
        })
    }

    fn merge_branch(
        &self,
        context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::merge_branch(&cli, &context, &branch).map_err(map_cli_err),
        )
    }

    fn abort_merge(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::abort_merge(&cli, &context).map_err(map_cli_err),
        )
    }

    fn continue_merge(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::continue_merge(&cli, &context).map_err(map_cli_err),
        )
    }

    fn cherry_pick_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::cherry_pick_commit(&cli, &context, &oid).map_err(map_cli_err),
        )
    }

    fn abort_cherry_pick(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::abort_cherry_pick(&cli, &context).map_err(map_cli_err),
        )
    }

    fn continue_cherry_pick(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::continue_cherry_pick(&cli, &context).map_err(map_cli_err),
        )
    }

    fn revert_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::revert_commit(&cli, &context, &oid).map_err(map_cli_err),
        )
    }

    fn abort_revert(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::abort_revert(&cli, &context).map_err(map_cli_err),
        )
    }

    fn continue_revert(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::continue_revert(&cli, &context).map_err(map_cli_err),
        )
    }

    fn reset_commit(
        &self,
        context: RepoContext,
        oid: String,
        mode: ResetMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::reset_commit(&cli, &context, &oid, mode).map_err(map_cli_err),
        )
    }

    fn apply_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::apply_patch(&cli, &context, &patch).map_err(map_cli_err),
        )
    }

    fn rewrite(
        &self,
        context: RepoContext,
        oid: String,
        operation: Rewrite,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::rewrite(&cli, &context, &oid, operation, message.as_deref())
                    .map_err(map_rewrite_err)
            },
        )
    }

    fn rebase_onto(
        &self,
        context: RepoContext,
        target: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::rebase_onto(&cli, &context, &target).map_err(map_cli_err),
        )
    }

    fn load_rebase_plan(
        &self,
        context: RepoContext,
        base_oid: String,
    ) -> BoxFuture<'_, Result<Vec<RebasePlanItem>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_rebase_plan(&cli, &context, &base_oid).map_err(map_rewrite_err)
        })
    }

    fn execute_interactive_rebase(
        &self,
        context: RepoContext,
        base_oid: Option<String>,
        plan: Vec<RebasePlanItem>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::execute_interactive_rebase(&cli, &context, base_oid.as_deref(), &plan)
                    .map_err(map_rewrite_err)
            },
        )
    }

    fn abort_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::abort_rebase(&cli, &context).map_err(map_cli_err),
        )
    }

    fn continue_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::continue_rebase(&cli, &context).map_err(map_cli_err),
        )
    }

    fn skip_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::skip_rebase(&cli, &context).map_err(map_cli_err),
        )
    }

    fn bisect_status(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<BisectStatus, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(crate::bisect_status(&context, &cli))
        })
    }

    fn bisect_start(
        &self,
        context: RepoContext,
        bad_rev: String,
        good_rev: String,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::bisect_start(&cli, &context, &bad_rev, &good_rev).map_err(map_cli_err),
        )
    }

    fn bisect_mark(
        &self,
        context: RepoContext,
        mark: BisectMark,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::bisect_mark(&cli, &context, mark).map_err(map_cli_err),
        )
    }

    fn bisect_reset(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::bisect_reset(&cli, &context).map_err(map_cli_err),
        )
    }

    fn clone_repository(
        &self,
        url: String,
        destination: PathBuf,
        branch: Option<String>,
        recursive: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::Interactive, move || {
            crate::clone_repository(&cli, &url, &destination, branch.as_deref(), recursive)
                .map_err(map_cli_err)
        })
    }

    fn init_repository(
        &self,
        path: PathBuf,
        initial_branch: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::Interactive, move || {
            crate::init_repository(&cli, &path, initial_branch.as_deref()).map_err(map_cli_err)
        })
    }
}

impl AsyncRepoWatchService for LocalAsyncGitService {
    fn subscribe(
        &self,
        paths: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<WatchSubscription, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            let (tx, rx) = mpsc::unbounded();
            let watcher = crate::spawn_watcher_with_callback(paths, move |event| {
                tx.unbounded_send(event).is_ok()
            })
            .map_err(|err| BackendError::Io(err.to_string()))?;
            Ok(WatchSubscription::new(rx, watcher))
        })
    }
}

/// Local filesystem + `gix` + [`GitCli`] implementation of [`AsyncActivityBackend`].
#[derive(Clone, Default)]
pub struct LocalAsyncActivityBackend {
    cli: Arc<RwLock<GitCli>>,
    runner: Option<AsyncDeliveryRunner>,
}

impl std::fmt::Debug for LocalAsyncActivityBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalAsyncActivityBackend")
            .field("cli", &*self.cli.read())
            .finish()
    }
}

impl LocalAsyncActivityBackend {
    pub fn new(cli: GitCli) -> Self {
        Self {
            cli: Arc::new(RwLock::new(cli)),
            runner: None,
        }
    }

    pub fn with_runner(cli: GitCli, runner: AsyncDeliveryRunner) -> Self {
        Self {
            cli: Arc::new(RwLock::new(cli)),
            runner: Some(runner),
        }
    }

    fn cli(&self) -> GitCli {
        self.cli.read().clone()
    }

    fn spawn_activity<T: Send + 'static>(
        &self,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> BoxFuture<'static, Option<T>> {
        let inner_rx = GitExecutor::global().spawn_oneshot(GitExecutorPool::DiffAndMetadata, task);
        if let Some(deliver) = &self.runner {
            let (tx, rx) = futures::channel::oneshot::channel();
            deliver(Box::new(move || {
                let value = futures::executor::block_on(inner_rx).ok();
                let _ = tx.send(value);
            }));
            Box::pin(async move { rx.await.ok().flatten() })
        } else {
            Box::pin(async move { inner_rx.await.ok() })
        }
    }

    fn spawn_activity_result<T: Send + 'static>(
        &self,
        task: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let inner_rx = GitExecutor::global().spawn_oneshot(GitExecutorPool::DiffAndMetadata, task);
        if let Some(deliver) = &self.runner {
            let (tx, rx) = futures::channel::oneshot::channel();
            deliver(Box::new(move || {
                let result = futures::executor::block_on(inner_rx)
                    .map_err(|_| BackendError::Transport("activity worker task dropped".to_owned()))
                    .and_then(|res| res);
                let _ = tx.send(result);
            }));
            Box::pin(async move {
                rx.await.map_err(|_| {
                    BackendError::Transport("activity worker task dropped".to_owned())
                })?
            })
        } else {
            Box::pin(async move {
                inner_rx.await.map_err(|_| {
                    BackendError::Transport("activity worker task dropped".to_owned())
                })?
            })
        }
    }
}

impl AsyncActivityBackend for LocalAsyncActivityBackend {
    fn resolve_repositories(&self, roots: Vec<PathBuf>) -> BoxFuture<'_, Vec<ActivityRepoEntry>> {
        let fut = self.spawn_activity(move || crate::resolve_activity_repositories(&roots));
        Box::pin(async move { fut.await.unwrap_or_default() })
    }

    fn read_configured_user_emails(
        &self,
        repo_roots: Vec<PathBuf>,
    ) -> BoxFuture<'_, HashSet<String>> {
        let cli = self.cli();
        let fut =
            self.spawn_activity(move || crate::read_configured_user_emails(&repo_roots, &cli));
        Box::pin(async move { fut.await.unwrap_or_default() })
    }

    fn scan_headers_incremental(
        &self,
        context: RepoContext,
        scope: ActivityBranchScope,
        use_mailmap: bool,
        cached_fingerprint: Option<u64>,
    ) -> BoxFuture<'_, Result<IncrementalHeaderScanOutcome, BackendError>> {
        let cli = self.cli();
        self.spawn_activity_result(move || {
            if let Some(fp) = cached_fingerprint
                && crate::compute_activity_refs_fingerprint(&context, &scope)
                    .is_ok_and(|cur| cur == fp)
            {
                return Ok(IncrementalHeaderScanOutcome::Unchanged);
            }
            crate::scan_repo_activity_headers_incremental(&context, &cli, &scope, use_mailmap, None)
                .map_err(map_activity_err)
        })
    }

    fn scan_line_stats_for_oids(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        let cli = self.cli();
        self.spawn_activity_result(move || {
            crate::scan_repo_line_stats_for_oids(&context, &cli, &oids).map_err(map_activity_err)
        })
    }

    fn scan_line_stats_since(
        &self,
        context: RepoContext,
        scope: ActivityBranchScope,
        since_ts: Option<i64>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        let cli = self.cli();
        self.spawn_activity_result(move || {
            crate::scan_repo_line_stats_since(&context, &cli, &scope, since_ts)
                .map_err(map_activity_err)
        })
    }

    fn load_commits_summary(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
        use_mailmap: bool,
    ) -> BoxFuture<'_, Result<Vec<ActivityCommitDetail>, BackendError>> {
        let cli = self.cli();
        self.spawn_activity_result(move || {
            crate::load_activity_commits_summary(&context, &cli, &oids, use_mailmap)
                .map_err(map_activity_err)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt as _;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempGitRepo(PathBuf);

    impl TempGitRepo {
        fn new(label: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "githunk-async-service-{label}-{}-{nonce}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            let run = |args: &[&str]| {
                let status = Command::new("git")
                    .args(args)
                    .current_dir(&path)
                    .status()
                    .unwrap();
                assert!(status.success(), "git {args:?} failed");
            };
            run(&["init", "-b", "main"]);
            run(&["config", "user.name", "Tester"]);
            run(&["config", "user.email", "tester@example.com"]);
            run(&["config", "commit.gpgsign", "false"]);
            std::fs::write(path.join("README.md"), "hello\n").unwrap();
            run(&["add", "README.md"]);
            run(&["commit", "-m", "initial commit"]);
            Self(path)
        }
    }

    impl Drop for TempGitRepo {
        fn drop(&mut self) {
            crate::evict_cached_repo(&self.0, None);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn async_service_opens_stages_diffs_commits_and_evicts() {
        let repo = TempGitRepo::new("core");
        let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
        let bundle = service.into_bundle();
        assert_eq!(bundle.origin, RepoOrigin::Local);
        assert!(bundle.capabilities.supports_watch);
        assert!(bundle.capabilities.supports_blame);

        futures::executor::block_on(async {
            let resolved = bundle
                .read
                .resolve_repository_target(repo.0.clone())
                .await
                .unwrap();
            let ctx = bundle
                .read
                .open_repo_context(resolved.root_work_dir.clone())
                .await
                .unwrap();
            let (snapshot, _) = bundle
                .read
                .load_snapshot_with_parents(ctx.work_dir.clone(), Vec::new())
                .await
                .unwrap();
            let head = snapshot.head.expect("head oid");
            let history = bundle
                .read
                .load_history_first_page_fast(ctx.clone(), head, 50, HistoryVisibility::default())
                .await
                .unwrap();
            assert_eq!(history.commits.len(), 1);

            std::fs::write(ctx.work_dir.join("README.md"), "hello\nworld\n").unwrap();
            let (snapshot, _) = bundle
                .read
                .load_snapshot_with_parents(ctx.work_dir.clone(), Vec::new())
                .await
                .unwrap();
            assert_eq!(snapshot.changes.len(), 1);

            bundle
                .write
                .stage_file(ctx.clone(), PathBuf::from("README.md"))
                .await
                .unwrap();
            let (staged_snap, _) = bundle
                .read
                .load_snapshot_with_parents(ctx.work_dir.clone(), Vec::new())
                .await
                .unwrap();
            let diffs = bundle
                .read
                .load_worktree_file_diffs(ctx.clone(), staged_snap.changes.clone(), true)
                .await
                .unwrap();
            assert_eq!(diffs.len(), 1);
            assert!(diffs[0].patch.contains("+world"));

            bundle
                .write
                .commit(ctx.clone(), "second commit".to_owned(), false, false)
                .await
                .unwrap();
            let history = bundle
                .read
                .load_history_page_with_visibility(ctx.clone(), 50, HistoryVisibility::default())
                .await
                .unwrap();
            assert_eq!(history.commits.len(), 2);

            let blame = bundle
                .advanced
                .load_file_blame(ctx.clone(), None, PathBuf::from("README.md"))
                .await
                .unwrap();
            assert_eq!(blame.lines.len(), 2);

            bundle
                .read
                .evict_repo_cache(&ctx.work_dir, Some(&ctx.common_dir));
        });
    }

    #[test]
    fn async_watch_subscribe_emits_change_and_stops_on_drop() {
        let repo = TempGitRepo::new("watch");
        let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
        let bundle = service.into_bundle();

        futures::executor::block_on(async {
            let ctx = bundle.read.open_repo_context(repo.0.clone()).await.unwrap();
            let mut sub = bundle
                .watch
                .subscribe(vec![ctx.work_dir.clone(), ctx.git_dir.clone()])
                .await
                .unwrap();
            std::fs::write(ctx.work_dir.join("watch_probe.txt"), "changed\n").unwrap();
            let first = sub.events.next().await;
            assert!(first.is_some(), "expected watch event on worktree write");
            drop(sub);
        });
    }

    #[test]
    fn set_cli_propagates_to_linked_activity_backend_and_discovery_works() {
        let repo = TempGitRepo::new("async-activity");
        let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
        let activity = service.activity_backend();

        let mut custom_env = HashMap::new();
        custom_env.insert("PATH".to_owned(), "/custom/bin".to_owned());
        let custom_cli = GitCli::with_environment(crate::ShellEnvironment(Arc::new(custom_env)));
        service.set_cli(custom_cli);
        assert_eq!(
            activity
                .cli()
                .environment()
                .0
                .get("PATH")
                .map(String::as_str),
            Some("/custom/bin")
        );
        service.set_cli(GitCli::default());

        let canonical_repo = std::fs::canonicalize(&repo.0).unwrap_or_else(|_| repo.0.clone());
        let sync_resolved = service
            .try_resolve_repository_target_sync(&repo.0)
            .expect("local sync fast path returns Some")
            .unwrap();
        assert_eq!(sync_resolved.root_work_dir, canonical_repo);

        let discovered = futures::executor::block_on(async {
            service
                .discover_workspace_repositories(repo.0.clone())
                .await
                .unwrap()
        });
        assert_eq!(discovered, vec![canonical_repo]);

        futures::executor::block_on(async {
            let entries = activity.resolve_repositories(vec![repo.0.clone()]).await;
            assert_eq!(entries.len(), 1);
            let ctx = match &entries[0].status {
                githunk_git_types::ActivityRepoStatus::Ready { context, .. } => context.clone(),
                other => panic!("expected Ready entry, got {other:?}"),
            };
            let first = activity
                .scan_headers_incremental(
                    ctx.clone(),
                    ActivityBranchScope::LocalBranchesAndHead,
                    false,
                    None,
                )
                .await
                .unwrap();
            let scan = match first {
                IncrementalHeaderScanOutcome::Updated(scan) => scan,
                other => panic!("expected initial Updated scan, got {other:?}"),
            };
            assert_eq!(scan.commits.len(), 1);

            let unchanged = activity
                .scan_headers_incremental(
                    ctx.clone(),
                    ActivityBranchScope::LocalBranchesAndHead,
                    false,
                    Some(scan.refs_fingerprint),
                )
                .await
                .unwrap();
            assert!(matches!(unchanged, IncrementalHeaderScanOutcome::Unchanged));

            let stats = activity
                .scan_line_stats_for_oids(ctx.clone(), vec![scan.commits[0].oid])
                .await
                .unwrap();
            assert!(stats.contains_key(&scan.commits[0].oid));

            let details = activity
                .load_commits_summary(ctx, vec![scan.commits[0].oid], false)
                .await
                .unwrap();
            assert_eq!(details.len(), 1);
            assert_eq!(details[0].subject, "initial commit");
        });
    }

    #[test]
    fn refresh_snapshot_smart_reports_real_queue_wait_time() {
        let repo = TempGitRepo::new("queue-wait");
        let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
        let worker_count = githunk_executor::repo_load_worker_threads();

        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let mut release_txs = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let started_tx = started_tx.clone();
            let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
            release_txs.push(release_tx);
            GitExecutor::global().spawn(GitExecutorPool::RepoLoad, move || {
                let _ = started_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            });
        }
        for _ in 0..worker_count {
            started_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("repo load worker should start blocker");
        }

        let fut = service.refresh_snapshot_smart(RefreshSnapshotRequest {
            path: repo.0.clone(),
            parent_stack: Vec::new(),
            previous_snapshot: None,
            scope: None,
            scan_other_worktrees: false,
            allow_try_read_gate: false,
            probe: None,
            cancel: CancellationToken::new(),
        });

        std::thread::sleep(Duration::from_millis(40));
        for tx in release_txs {
            let _ = tx.send(());
        }

        let outcome = futures::executor::block_on(fut).unwrap();
        match outcome {
            RefreshSnapshotSmartOutcome::Snapshot { queue_ms, .. } => {
                assert!(
                    queue_ms >= 25,
                    "expected queue_ms to reflect worker-pool wait (>=25ms), got {queue_ms}ms"
                );
            }
            other => panic!("expected Snapshot outcome, got {other:?}"),
        }
    }

    #[test]
    fn history_page_pool_isolates_large_windows_to_background_pool() {
        assert_eq!(
            history_page_pool(githunk_git_types::HISTORY_FIRST_PAGE_SIZE),
            GitExecutorPool::RepoLoad
        );
        assert_eq!(
            history_page_pool(githunk_git_types::HISTORY_FIRST_PAGE_SIZE + 1),
            GitExecutorPool::BackgroundHistory
        );
        assert_eq!(
            history_page_pool(githunk_git_types::HISTORY_INITIAL_WINDOW),
            GitExecutorPool::BackgroundHistory
        );
    }

    #[test]
    fn git_stamps_matches_individual_stamp_helpers() {
        let repo = TempGitRepo::new("single-pass-stamps");
        let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
        futures::executor::block_on(async {
            let ctx = service.open_repo_context(repo.0.clone()).await.unwrap();
            let (combined_git, combined_meta) = service.git_stamps(ctx.clone()).await.unwrap();
            let single_git = service
                .git_index_and_metadata_stamp(ctx.clone())
                .await
                .unwrap();
            let single_meta = service.git_metadata_stamp(ctx).await.unwrap();
            assert_eq!(combined_git, single_git);
            assert_eq!(combined_meta, single_meta);
        });
    }

    #[test]
    fn refresh_snapshot_smart_coalesces_superseded_queued_requests_for_same_repo() {
        let repo = TempGitRepo::new("coalesce-refresh");
        let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
        let worker_count = githunk_executor::repo_load_worker_threads();

        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let mut release_txs = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let started_tx = started_tx.clone();
            let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
            release_txs.push(release_tx);
            GitExecutor::global().spawn(GitExecutorPool::RepoLoad, move || {
                let _ = started_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            });
        }
        for _ in 0..worker_count {
            started_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("repo load worker should start blocker");
        }

        let make_req = || RefreshSnapshotRequest {
            path: repo.0.clone(),
            parent_stack: Vec::new(),
            previous_snapshot: None,
            scope: None,
            scan_other_worktrees: false,
            allow_try_read_gate: false,
            probe: None,
            cancel: CancellationToken::new(),
        };

        let first = service.refresh_snapshot_smart(make_req());
        let second = service.refresh_snapshot_smart(make_req());

        for tx in release_txs {
            let _ = tx.send(());
        }

        let (first_res, second_res) =
            futures::executor::block_on(futures::future::join(first, second));
        assert!(
            matches!(first_res, Err(BackendError::Cancelled)),
            "expected superseded queued refresh to cancel before executing, got {first_res:?}"
        );
        assert!(
            matches!(second_res, Ok(RefreshSnapshotSmartOutcome::Snapshot { .. })),
            "expected latest queued refresh to succeed, got {second_res:?}"
        );
    }

    #[test]
    fn load_history_first_page_fast_reports_real_queue_and_walk_timings() {
        let repo = TempGitRepo::new("history-queue-wait");
        let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
        let (ctx, head) = futures::executor::block_on(async {
            let ctx = service.open_repo_context(repo.0.clone()).await.unwrap();
            let (snap, _) = service
                .load_snapshot_with_parents(ctx.work_dir.clone(), Vec::new())
                .await
                .unwrap();
            (ctx, snap.head.expect("head oid"))
        });

        let worker_count = githunk_executor::repo_load_worker_threads();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let mut release_txs = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let started_tx = started_tx.clone();
            let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
            release_txs.push(release_tx);
            GitExecutor::global().spawn(GitExecutorPool::RepoLoad, move || {
                let _ = started_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            });
        }
        for _ in 0..worker_count {
            started_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("repo load worker should start blocker");
        }

        let fut = service.load_history_first_page_fast(
            ctx,
            head,
            githunk_git_types::HISTORY_FIRST_PAGE_SIZE,
            HistoryVisibility::default(),
        );
        std::thread::sleep(Duration::from_millis(40));
        for tx in release_txs {
            let _ = tx.send(());
        }

        let history = futures::executor::block_on(fut).unwrap();
        assert!(
            history.timings.queue_ms >= 25,
            "expected history.timings.queue_ms >= 25ms, got {}ms",
            history.timings.queue_ms
        );
    }
}
