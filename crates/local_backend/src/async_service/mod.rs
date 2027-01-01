mod advanced;
mod read;
mod write;
mod write_remote;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use futures::channel::mpsc;
use githunk_backend::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, AsyncActivityBackend,
    AsyncDeliveryRunner, AsyncRepoAdvancedService, AsyncRepoReadService, AsyncRepoWatchService,
    AsyncRepoWriteService, BackendError, BoxFuture, CommitLineStats, GitBackendCapabilities,
    IncrementalHeaderScanOutcome, RepoServiceBundle, WatchSubscription,
};
use githunk_core::{RepoContext, RepoOrigin, ResolvedRepoTarget};
use githunk_executor::{GithunkExecutor, GithunkExecutorPool, LatestTaskSlot, MutationGate};
use parking_lot::{Mutex, RwLock};

use githunk_git_core::cli_runner::GitCli;
use githunk_git_core::error::{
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
/// repository traits, scheduled onto the dedicated [`GithunkExecutor`] pools.
#[derive(Clone, Default)]
pub struct LocalAsyncGitService {
    cli: Arc<RwLock<GitCli>>,
    runner: Option<AsyncDeliveryRunner>,
    refresh_slots: Arc<Mutex<HashMap<PathBuf, LatestTaskSlot>>>,
    ephemeral_auth: Option<githunk_core::EphemeralHttpAuth>,
}

impl std::fmt::Debug for LocalAsyncGitService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalAsyncGitService")
            .field("cli", &*self.cli.read())
            .field("ephemeral_auth", &self.ephemeral_auth)
            .finish()
    }
}

impl LocalAsyncGitService {
    pub fn new(cli: GitCli) -> Self {
        Self {
            cli: Arc::new(RwLock::new(cli)),
            runner: None,
            refresh_slots: Arc::new(Mutex::new(HashMap::new())),
            ephemeral_auth: None,
        }
    }

    pub fn with_runner(cli: GitCli, runner: AsyncDeliveryRunner) -> Self {
        Self {
            cli: Arc::new(RwLock::new(cli)),
            runner: Some(runner),
            refresh_slots: Arc::new(Mutex::new(HashMap::new())),
            ephemeral_auth: None,
        }
    }

    pub fn with_ephemeral_auth(
        &self,
        ephemeral_auth: Option<githunk_core::EphemeralHttpAuth>,
    ) -> Self {
        Self {
            cli: Arc::clone(&self.cli),
            runner: self.runner.clone(),
            refresh_slots: Arc::clone(&self.refresh_slots),
            ephemeral_auth,
        }
    }

    pub fn cli(&self) -> GitCli {
        let cli = self.cli.read().clone();
        if self.ephemeral_auth.is_some() {
            cli.with_ephemeral_auth(self.ephemeral_auth.clone())
        } else {
            cli
        }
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
        let key = PathBuf::from(githunk_util::path::normalize_path_key(path));
        self.refresh_slots.lock().entry(key).or_default().clone()
    }

    fn spawn_git<T: Send + 'static>(
        &self,
        pool: GithunkExecutorPool,
        task: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let inner_rx = GithunkExecutor::global().spawn_oneshot(pool, task);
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
        pool: GithunkExecutorPool,
        slot: &LatestTaskSlot,
        task: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let inner_rx = GithunkExecutor::global().spawn_latest_oneshot(pool, slot, task);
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
        pool: GithunkExecutorPool,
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

fn history_page_pool(limit: usize) -> GithunkExecutorPool {
    if limit > githunk_core::HISTORY_FIRST_PAGE_SIZE {
        GithunkExecutorPool::BackgroundHistory
    } else {
        GithunkExecutorPool::RepoLoad
    }
}

fn resolve_repository_target_sync_impl(path: &Path) -> Result<ResolvedRepoTarget, BackendError> {
    match githunk_git_core::resolve_repository_target(path) {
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

pub use githunk_git_core::discover_workspace_repositories;

impl AsyncRepoWatchService for LocalAsyncGitService {
    fn subscribe(
        &self,
        paths: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<WatchSubscription, BackendError>> {
        self.spawn_git(GithunkExecutorPool::DiffAndMetadata, move || {
            let (tx, rx) = mpsc::unbounded();
            let watcher = githunk_git_core::spawn_watcher_with_callback(paths, move |event| {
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
        let inner_rx =
            GithunkExecutor::global().spawn_oneshot(GithunkExecutorPool::DiffAndMetadata, task);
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
        let inner_rx =
            GithunkExecutor::global().spawn_oneshot(GithunkExecutorPool::DiffAndMetadata, task);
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
        let fut =
            self.spawn_activity(move || githunk_git_core::resolve_activity_repositories(&roots));
        Box::pin(async move { fut.await.unwrap_or_default() })
    }

    fn read_configured_user_emails(
        &self,
        repo_roots: Vec<PathBuf>,
    ) -> BoxFuture<'_, HashSet<String>> {
        let cli = self.cli();
        let fut = self.spawn_activity(move || {
            githunk_git_core::read_configured_user_emails(&repo_roots, &cli)
        });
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
                && githunk_git_core::compute_activity_refs_fingerprint(&context, &scope)
                    .is_ok_and(|cur| cur == fp)
            {
                return Ok(IncrementalHeaderScanOutcome::Unchanged);
            }
            githunk_git_core::scan_repo_activity_headers_incremental(
                &context,
                &cli,
                &scope,
                use_mailmap,
                None,
            )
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
            githunk_git_core::scan_repo_line_stats_for_oids(&context, &cli, &oids)
                .map_err(map_activity_err)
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
            githunk_git_core::scan_repo_line_stats_since(&context, &cli, &scope, since_ts)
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
            githunk_git_core::load_activity_commits_summary(&context, &cli, &oids, use_mailmap)
                .map_err(map_activity_err)
        })
    }
}
