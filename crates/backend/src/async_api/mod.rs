pub use self::router::{AppServices, AsyncTerminalExecutor, TerminalCommandOutput};
mod advanced;
mod read_service;
mod router;
mod write_service;

pub use self::advanced::{
    AsyncPersistenceStore, AsyncRepoAdvancedService, AsyncRepoWatchService,
    MemoryAsyncPersistenceStore, NoopRepoWatchService, UnsupportedAdvancedService,
};
pub use self::read_service::{AsyncRepoReadService, NoopRepoReadService};
pub use self::router::{
    BackendRouter, CompositeBackendRouter, OriginBackendProvider, RepoServiceBundle,
    StaticBackendRouter, StaticOriginBackendProvider,
};
pub use self::write_service::{AsyncRepoWriteService, NoopRepoWriteService};

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use futures::channel::mpsc::UnboundedReceiver;
use githunk_core::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, CommitLineStats,
    IncrementalHeaderScanOutcome, RepoContext, RepoSnapshot, SnapshotRefreshTimings, WatchEvent,
    WatchScope,
};
use githunk_executor::CancellationToken;

use crate::BackendError;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

pub type GitUserIdentity = (Option<String>, Option<String>);

/// Optional callback invoked when a background blocking operation finishes and
/// wants to wake its [`BoxFuture`] waiter on a specific executor/dispatcher
/// thread (for example, GPUI's `TestDispatcher` under `#[gpui_kit::test]`).
pub type AsyncDeliveryRunner =
    Arc<dyn Fn(Box<dyn FnOnce() + Send + 'static>) + Send + Sync + 'static>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefreshSnapshotProbe {
    pub watcher_active: bool,
    pub prev_git_stamp: Option<u64>,
    pub prev_meta_stamp: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct RefreshSnapshotRequest {
    pub path: PathBuf,
    pub parent_stack: Vec<PathBuf>,
    pub previous_snapshot: Option<RepoSnapshot>,
    pub scope: Option<WatchScope>,
    pub scan_other_worktrees: bool,
    pub allow_try_read_gate: bool,
    pub probe: Option<RefreshSnapshotProbe>,
    pub cancel: CancellationToken,
}

#[derive(Clone, Debug)]
pub enum RefreshSnapshotSmartOutcome {
    Skipped,
    Unchanged {
        git_stamp: Option<u64>,
        meta_stamp: Option<u64>,
    },
    Snapshot {
        snapshot: Box<RepoSnapshot>,
        git_stamp: Option<u64>,
        meta_stamp: Option<u64>,
        queue_ms: u64,
        lock_ms: u64,
        stamp_ms: u64,
        timings: SnapshotRefreshTimings,
    },
}

/// Async counterpart to [`crate::ActivityBackend`] used by non-blocking transports
/// such as `apps/web` over browser WebSocket RPC and unified `AppShell`.
pub trait AsyncActivityBackend {
    fn resolve_repositories(&self, roots: Vec<PathBuf>) -> BoxFuture<'_, Vec<ActivityRepoEntry>>;

    fn read_configured_user_emails(
        &self,
        repo_roots: Vec<PathBuf>,
    ) -> BoxFuture<'_, std::collections::HashSet<String>>;

    fn scan_headers_incremental(
        &self,
        context: RepoContext,
        scope: ActivityBranchScope,
        use_mailmap: bool,
        cached_fingerprint: Option<u64>,
    ) -> BoxFuture<'_, Result<IncrementalHeaderScanOutcome, BackendError>>;

    fn scan_line_stats_for_oids(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>>;

    fn scan_line_stats_since(
        &self,
        context: RepoContext,
        scope: ActivityBranchScope,
        since_ts: Option<i64>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>>;

    fn load_commits_summary(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
        use_mailmap: bool,
    ) -> BoxFuture<'_, Result<Vec<ActivityCommitDetail>, BackendError>>;
}

/// Opaque keep-alive guard held by [`WatchSubscription`].
///
/// On native targets the guard is `Send` so OS file watchers (such as macOS
/// FSEvents / `notify::RecommendedWatcher`) can be created and dropped on
/// background worker threads without blocking the UI thread. On WASM,
/// browser `WebSocket` handles are single-threaded and do not implement `Send`.
#[cfg(not(target_family = "wasm"))]
pub type WatchGuard = Box<dyn std::any::Any + Send>;
#[cfg(target_family = "wasm")]
pub type WatchGuard = Box<dyn std::any::Any>;

/// Active repository watch stream whose underlying OS watcher or server
/// subscription stays alive until dropped.
pub struct WatchSubscription {
    pub events: UnboundedReceiver<WatchEvent>,
    _guard: WatchGuard,
}

impl WatchSubscription {
    #[cfg(not(target_family = "wasm"))]
    pub fn new(
        events: UnboundedReceiver<WatchEvent>,
        guard: impl std::any::Any + Send + 'static,
    ) -> Self {
        Self {
            events,
            _guard: Box::new(guard),
        }
    }

    #[cfg(target_family = "wasm")]
    pub fn new(events: UnboundedReceiver<WatchEvent>, guard: impl std::any::Any + 'static) -> Self {
        Self {
            events,
            _guard: Box::new(guard),
        }
    }

    pub fn empty() -> Self {
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        Self {
            events: rx,
            _guard: Box::new(()),
        }
    }

    pub fn into_parts(self) -> (UnboundedReceiver<WatchEvent>, WatchGuard) {
        (self.events, self._guard)
    }
}

/// Fine-grained feature flags advertised by each origin backend so the shared
/// `AppShell` can hide or disable unsupported actions cleanly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitBackendCapabilities {
    pub is_readonly: bool,
    pub supports_watch: bool,
    pub supports_blame: bool,
    pub supports_file_history: bool,
    pub supports_reflog: bool,
    pub supports_interactive_rebase: bool,
    pub supports_bisect: bool,
    pub supports_partial_patch: bool,
    pub supports_conflict_stages: bool,
    pub supports_worktree_ops: bool,
    pub supports_submodule_ops: bool,
    pub supports_remote_crud: bool,
    pub supports_clone_init: bool,
    pub supports_review_ledger: bool,
    pub supports_oplog: bool,
    pub supports_lfs_check: bool,
    pub supports_local_filesystem: bool,
    pub supports_network_sync: bool,
    pub prefers_warm_cache: bool,
    /// Optional fixed page increment for remote/virtual commit history pagination.
    /// When `Some(step)`, the graph starts at `step` commits and grows linearly
    /// (`step -> 2*step -> 3*step ...`) as the user scrolls to the bottom.
    pub history_page_step: Option<usize>,
}

impl GitBackendCapabilities {
    pub const fn local_full() -> Self {
        Self {
            is_readonly: false,
            supports_watch: true,
            supports_blame: true,
            supports_file_history: true,
            supports_reflog: true,
            supports_interactive_rebase: true,
            supports_bisect: true,
            supports_partial_patch: true,
            supports_conflict_stages: true,
            supports_worktree_ops: true,
            supports_submodule_ops: true,
            supports_remote_crud: true,
            supports_clone_init: true,
            supports_review_ledger: true,
            supports_oplog: true,
            supports_lfs_check: true,
            supports_local_filesystem: true,
            supports_network_sync: true,
            prefers_warm_cache: false,
            history_page_step: None,
        }
    }

    pub const fn remote_basic(read_only: bool) -> Self {
        Self {
            is_readonly: read_only,
            supports_watch: false,
            supports_blame: false,
            supports_file_history: false,
            supports_reflog: false,
            supports_interactive_rebase: false,
            supports_bisect: false,
            supports_partial_patch: true,
            supports_conflict_stages: true,
            supports_worktree_ops: false,
            supports_submodule_ops: false,
            supports_remote_crud: false,
            supports_clone_init: false,
            supports_review_ledger: false,
            supports_oplog: false,
            supports_lfs_check: false,
            supports_local_filesystem: false,
            supports_network_sync: !read_only,
            prefers_warm_cache: true,
            history_page_step: Some(100),
        }
    }

    pub const fn remote_full(read_only: bool) -> Self {
        Self {
            is_readonly: read_only,
            supports_watch: true,
            supports_blame: true,
            supports_file_history: true,
            supports_reflog: true,
            supports_interactive_rebase: true,
            supports_bisect: true,
            supports_partial_patch: true,
            supports_conflict_stages: true,
            supports_worktree_ops: true,
            supports_submodule_ops: true,
            supports_remote_crud: true,
            supports_clone_init: true,
            supports_review_ledger: true,
            supports_oplog: true,
            supports_lfs_check: true,
            supports_local_filesystem: false,
            supports_network_sync: !read_only,
            prefers_warm_cache: true,
            history_page_step: None,
        }
    }

    pub const fn demo() -> Self {
        Self {
            is_readonly: false,
            supports_watch: false,
            supports_blame: false,
            supports_file_history: false,
            supports_reflog: false,
            supports_interactive_rebase: false,
            supports_bisect: false,
            supports_partial_patch: false,
            supports_conflict_stages: false,
            supports_worktree_ops: false,
            supports_submodule_ops: false,
            supports_remote_crud: false,
            supports_clone_init: false,
            supports_review_ledger: true,
            supports_oplog: false,
            supports_lfs_check: false,
            supports_local_filesystem: false,
            supports_network_sync: false,
            prefers_warm_cache: false,
            history_page_step: None,
        }
    }
}

#[cfg(test)]
mod capability_tests {
    use super::GitBackendCapabilities;

    #[test]
    fn backend_capabilities_presets_set_filesystem_sync_and_warm_cache_flags() {
        let local = GitBackendCapabilities::local_full();
        assert!(local.supports_local_filesystem);
        assert!(local.supports_network_sync);
        assert!(!local.prefers_warm_cache);

        let remote_ro = GitBackendCapabilities::remote_basic(true);
        assert!(!remote_ro.supports_local_filesystem);
        assert!(!remote_ro.supports_network_sync);
        assert!(remote_ro.prefers_warm_cache);

        let remote_rw = GitBackendCapabilities::remote_full(false);
        assert!(!remote_rw.supports_local_filesystem);
        assert!(remote_rw.supports_network_sync);
        assert!(remote_rw.prefers_warm_cache);

        let demo = GitBackendCapabilities::demo();
        assert!(!demo.supports_local_filesystem);
        assert!(!demo.supports_network_sync);
        assert!(!demo.prefers_warm_cache);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OriginConnectionState {
    #[default]
    Local,
    Disconnected,
    Connecting,
    Connected {
        server_version: String,
        read_only: bool,
    },
    Error(String),
}

fn unsupported_fut<T: 'static>(op: &'static str) -> BoxFuture<'static, Result<T, BackendError>> {
    Box::pin(async move { Err(BackendError::Unsupported(op.to_owned())) })
}
