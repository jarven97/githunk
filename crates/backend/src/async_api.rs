use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::channel::mpsc::UnboundedReceiver;
use githunk_executor::CancellationToken;
use githunk_git_types::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, BatchPullOutcome,
    BatchPullStrategy, BisectMark, BisectStatus, CommitHistory, CommitLineStats, CommitPair,
    CommitPatchKind, ConflictStages, FileBlame, FileChange, FileDiff, FileHistoryEntry,
    HistoryVisibility, IncrementalHeaderScanOutcome, LocalRefsSnapshot, PullMode,
    RangeAuthorSummary, RebasePlanItem, ReflogEntry, RemoteAndTagRefsSnapshot, RepoBadgeStatus,
    RepoContext, RepoFilePreview, RepoOrigin, RepoSnapshot, RepoSummary, ResetMode,
    ResolvedRepoTarget, Rewrite, SnapshotRefreshTimings, SubmoduleConflictResolution, WatchEvent,
    WatchScope,
};
use githunk_review_ledger::{
    BranchReviewBookmark, ReviewLedgerError, ReviewQuery, ReviewRecord, ReviewStoreStats,
    ReviewTarget,
};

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

/// Asynchronous read-only repository query service shared across Local,
/// Remote SSH, WebSocket RPC, and Demo backends.
pub trait AsyncRepoReadService {
    fn discover_repos(&self) -> BoxFuture<'_, Result<Vec<RepoSummary>, BackendError>> {
        unsupported_fut("discover_repos")
    }

    /// Optional synchronous fast-path for resolving a local repository target
    /// immediately (returns `None` on remote/async transports so callers resolve
    /// asynchronously via `resolve_repository_target`).
    fn try_resolve_repository_target_sync(
        &self,
        _path: &Path,
    ) -> Option<Result<ResolvedRepoTarget, BackendError>> {
        None
    }

    fn discover_workspace_repositories(
        &self,
        root: PathBuf,
    ) -> BoxFuture<'_, Result<Vec<PathBuf>, BackendError>> {
        let _ = root;
        unsupported_fut("discover_workspace_repositories")
    }

    fn resolve_repository_target(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<ResolvedRepoTarget, BackendError>> {
        let _ = path;
        unsupported_fut("resolve_repository_target")
    }

    fn open_repo_context(&self, path: PathBuf) -> BoxFuture<'_, Result<RepoContext, BackendError>> {
        let _ = path;
        unsupported_fut("open_repo_context")
    }

    fn load_snapshot_head_only(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        let _ = path;
        unsupported_fut("load_snapshot_head_only")
    }

    fn load_local_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<LocalRefsSnapshot, BackendError>> {
        let _ = context;
        unsupported_fut("load_local_refs")
    }

    fn load_remote_and_tag_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<RemoteAndTagRefsSnapshot, BackendError>> {
        let _ = context;
        unsupported_fut("load_remote_and_tag_refs")
    }

    fn load_working_tree_snapshot(
        &self,
        snapshot: RepoSnapshot,
        scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        let _ = (snapshot, scan_other_worktrees);
        unsupported_fut("load_working_tree_snapshot")
    }

    fn load_snapshot_with_parents(
        &self,
        path: PathBuf,
        parent_stack: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        let _ = (path, parent_stack);
        unsupported_fut("load_snapshot_with_parents")
    }

    fn refresh_snapshot_scoped(
        &self,
        previous: RepoSnapshot,
        scope: WatchScope,
        scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        let _ = (previous, scope, scan_other_worktrees);
        unsupported_fut("refresh_snapshot_scoped")
    }

    fn refresh_snapshot_smart(
        &self,
        request: RefreshSnapshotRequest,
    ) -> BoxFuture<'_, Result<RefreshSnapshotSmartOutcome, BackendError>> {
        Box::pin(async move {
            if request.cancel.is_cancelled() {
                return Ok(RefreshSnapshotSmartOutcome::Skipped);
            }
            let result = if let Some(prev) = request
                .previous_snapshot
                .filter(|prev| prev.context.work_dir == request.path)
            {
                if let Some(scope) = request.scope {
                    self.refresh_snapshot_scoped(prev, scope, request.scan_other_worktrees)
                        .await?
                } else if !request.scan_other_worktrees {
                    self.refresh_snapshot_scoped(prev, WatchScope::ALL, false)
                        .await?
                } else {
                    self.load_snapshot_with_parents(request.path, request.parent_stack)
                        .await?
                }
            } else {
                self.load_snapshot_with_parents(request.path, request.parent_stack)
                    .await?
            };
            if request.cancel.is_cancelled() {
                return Ok(RefreshSnapshotSmartOutcome::Skipped);
            }
            Ok(RefreshSnapshotSmartOutcome::Snapshot {
                snapshot: Box::new(result.0),
                git_stamp: None,
                meta_stamp: None,
                queue_ms: 0,
                lock_ms: 0,
                stamp_ms: 0,
                timings: result.1,
            })
        })
    }

    fn git_metadata_stamp(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<u64>, BackendError>> {
        let _ = context;
        Box::pin(async { Ok(None) })
    }

    fn git_index_and_metadata_stamp(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<u64>, BackendError>> {
        let _ = context;
        Box::pin(async { Ok(None) })
    }

    fn git_stamps(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(Option<u64>, Option<u64>), BackendError>> {
        Box::pin(async move {
            let git_stamp = self.git_index_and_metadata_stamp(context.clone()).await?;
            let meta_stamp = self.git_metadata_stamp(context).await?;
            Ok((git_stamp, meta_stamp))
        })
    }

    fn inspect_repo_badge_status(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoBadgeStatus, BackendError>> {
        let _ = path;
        unsupported_fut("inspect_repo_badge_status")
    }

    fn load_history_first_page_fast(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let _ = (context, head, limit, visibility);
        unsupported_fut("load_history_first_page_fast")
    }

    fn load_history_page_with_visibility(
        &self,
        context: RepoContext,
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let _ = (context, limit, visibility);
        unsupported_fut("load_history_page_with_visibility")
    }

    fn load_history_with_visibility(
        &self,
        context: RepoContext,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let _ = (context, visibility);
        unsupported_fut("load_history_with_visibility")
    }

    fn load_history_at_head_with_visibility(
        &self,
        context: RepoContext,
        head: [u8; 20],
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let _ = (context, head, visibility);
        unsupported_fut("load_history_at_head_with_visibility")
    }

    fn load_history_page_at_head(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let _ = (context, head, limit, visibility);
        unsupported_fut("load_history_page_at_head")
    }

    fn load_commit_files(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let _ = (context, oid);
        unsupported_fut("load_commit_files")
    }

    fn load_commit_pair_files(
        &self,
        context: RepoContext,
        pair: CommitPair,
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let _ = (context, pair);
        unsupported_fut("load_commit_pair_files")
    }

    fn commit_worktree_files(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let _ = (context, oid);
        unsupported_fut("commit_worktree_files")
    }

    fn load_commit_patch(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        kind: CommitPatchKind,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        let _ = (context, oid, kind);
        unsupported_fut("load_commit_patch")
    }

    fn load_commit_body(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let _ = (context, oid);
        Box::pin(async { Ok(None) })
    }

    fn load_worktree_file_diffs(
        &self,
        context: RepoContext,
        changes: Vec<FileChange>,
        staged: bool,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        let _ = (context, changes, staged);
        unsupported_fut("load_worktree_file_diffs")
    }

    fn load_commit_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        let _ = (context, oid, changes);
        unsupported_fut("load_commit_file_diffs")
    }

    fn load_commit_pair_file_diffs(
        &self,
        context: RepoContext,
        pair: CommitPair,
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        let _ = (context, pair, changes);
        unsupported_fut("load_commit_pair_file_diffs")
    }

    fn load_commit_worktree_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        let _ = (context, oid, changes);
        unsupported_fut("load_commit_worktree_file_diffs")
    }

    fn load_submodule_conflict_diff(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<Option<FileDiff>, BackendError>> {
        let _ = (context, path);
        unsupported_fut("load_submodule_conflict_diff")
    }

    fn load_conflict_stages(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<ConflictStages, BackendError>> {
        let _ = (context, path);
        unsupported_fut("load_conflict_stages")
    }

    fn load_repo_file_content(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoFilePreview, BackendError>> {
        let _ = (context, path);
        unsupported_fut("load_repo_file_content")
    }

    fn list_repository_files(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Vec<PathBuf>, BackendError>> {
        let _ = context;
        unsupported_fut("list_repository_files")
    }

    fn head_commit_message(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let _ = context;
        unsupported_fut("head_commit_message")
    }

    fn load_commit_template(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let _ = context;
        Box::pin(async { Ok(None) })
    }

    fn load_merge_message(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let _ = context;
        Box::pin(async { Ok(None) })
    }

    fn read_git_user_identity(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<GitUserIdentity, BackendError>> {
        let _ = context;
        Box::pin(async { Ok((None, None)) })
    }

    fn resolve_head_hex(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let _ = context;
        unsupported_fut("resolve_head_hex")
    }

    fn resolve_ref_hex(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let _ = (context, reference);
        unsupported_fut("resolve_ref_hex")
    }

    fn tag_annotation(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let _ = (context, tag);
        unsupported_fut("tag_annotation")
    }

    fn merge_base_oid(
        &self,
        context: RepoContext,
        left: String,
        right: String,
    ) -> BoxFuture<'_, Result<Option<[u8; 20]>, BackendError>> {
        let _ = (context, left, right);
        unsupported_fut("merge_base_oid")
    }

    fn is_ancestor_oid(
        &self,
        context: RepoContext,
        ancestor: [u8; 20],
        descendant: [u8; 20],
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        let _ = (context, ancestor, descendant);
        unsupported_fut("is_ancestor_oid")
    }

    fn load_range_author_summary(
        &self,
        context: RepoContext,
        base_oid: [u8; 20],
        target_oid: [u8; 20],
        use_mailmap: bool,
    ) -> BoxFuture<'_, Result<RangeAuthorSummary, BackendError>> {
        let _ = (context, base_oid, target_oid, use_mailmap);
        unsupported_fut("load_range_author_summary")
    }

    fn scan_repo_line_stats_for_oids(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        let _ = (context, oids);
        unsupported_fut("scan_repo_line_stats_for_oids")
    }

    fn repo_has_remotes(&self, context: RepoContext) -> BoxFuture<'_, Result<bool, BackendError>> {
        let _ = context;
        Box::pin(async { Ok(false) })
    }

    fn repo_has_fetchable_submodules(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        let _ = context;
        Box::pin(async { Ok(false) })
    }

    fn repo_uses_git_lfs(&self, context: RepoContext) -> BoxFuture<'_, Result<bool, BackendError>> {
        let _ = context;
        Box::pin(async { Ok(false) })
    }

    fn is_git_lfs_available(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        let _ = context;
        Box::pin(async { Ok(true) })
    }

    /// Releases any cached in-process repository handles (such as `gix` packfiles)
    /// when a repository tab is parked or closed.
    fn evict_repo_cache(&self, _work_dir: &Path, _common_dir: Option<&Path>) {}
}

/// Asynchronous repository mutation service for staging, committing, branching,
/// stashing, remote sync, worktrees, and submodules.
pub trait AsyncRepoWriteService {
    fn stage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path);
        unsupported_fut("stage_file")
    }

    fn stage_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, dir);
        unsupported_fut("stage_directory")
    }

    fn stage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("stage_all_changes")
    }

    fn stage_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, patch);
        unsupported_fut("stage_patch")
    }

    fn unstage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path);
        unsupported_fut("unstage_file")
    }

    fn unstage_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, dir);
        unsupported_fut("unstage_directory")
    }

    fn unstage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("unstage_all_changes")
    }

    fn unstage_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, patch);
        unsupported_fut("unstage_patch")
    }

    fn discard_file_changes(
        &self,
        context: RepoContext,
        path: PathBuf,
        is_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path, is_untracked);
        unsupported_fut("discard_file_changes")
    }

    fn discard_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("discard_all_changes")
    }

    fn discard_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, patch);
        unsupported_fut("discard_patch")
    }

    fn discard_submodule_changes(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path);
        unsupported_fut("discard_submodule_changes")
    }

    fn delete_worktree_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path);
        unsupported_fut("delete_worktree_file")
    }

    fn write_resolved_file(
        &self,
        context: RepoContext,
        path: PathBuf,
        content: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path, content);
        unsupported_fut("write_resolved_file")
    }

    fn resolve_submodule_conflict(
        &self,
        context: RepoContext,
        path: PathBuf,
        resolution: SubmoduleConflictResolution,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path, resolution);
        unsupported_fut("resolve_submodule_conflict")
    }

    fn ignore_pattern(
        &self,
        context: RepoContext,
        pattern: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, pattern);
        unsupported_fut("ignore_pattern")
    }

    fn commit(
        &self,
        context: RepoContext,
        message: String,
        no_verify: bool,
        amend: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, message, no_verify, amend);
        unsupported_fut("commit")
    }

    fn commit_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
        message: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path, message);
        unsupported_fut("commit_submodule")
    }

    fn checkout_branch(
        &self,
        context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, branch);
        unsupported_fut("checkout_branch")
    }

    fn checkout_remote_branch(
        &self,
        context: RepoContext,
        remote_branch: String,
        local_branch: String,
        create_tracking: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, remote_branch, local_branch, create_tracking);
        unsupported_fut("checkout_remote_branch")
    }

    fn checkout_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, oid);
        unsupported_fut("checkout_commit")
    }

    fn restore_file_from_revision(
        &self,
        context: RepoContext,
        revision: String,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, revision, path);
        unsupported_fut("restore_file_from_revision")
    }

    fn checkout_tag(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, tag);
        unsupported_fut("checkout_tag")
    }

    fn create_branch(
        &self,
        context: RepoContext,
        name: String,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, name, oid);
        unsupported_fut("create_branch")
    }

    fn delete_branch(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, name);
        unsupported_fut("delete_branch")
    }

    fn delete_remote_branch(
        &self,
        context: RepoContext,
        remote: String,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, remote, branch);
        unsupported_fut("delete_remote_branch")
    }

    fn rename_branch(
        &self,
        context: RepoContext,
        from: String,
        to: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, from, to);
        unsupported_fut("rename_branch")
    }

    fn set_upstream(
        &self,
        context: RepoContext,
        tracking: String,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, tracking, branch);
        unsupported_fut("set_upstream")
    }

    fn reset_branch_to_remote(
        &self,
        context: RepoContext,
        remote_branch: String,
        local_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, remote_branch, local_branch);
        unsupported_fut("reset_branch_to_remote")
    }

    fn create_tag(
        &self,
        context: RepoContext,
        name: String,
        oid: String,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, name, oid, message);
        unsupported_fut("create_tag")
    }

    fn annotate_tag(
        &self,
        context: RepoContext,
        tag: String,
        message: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, tag, message);
        unsupported_fut("annotate_tag")
    }

    fn delete_tag(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, tag);
        unsupported_fut("delete_tag")
    }

    fn delete_remote_tag(
        &self,
        context: RepoContext,
        remote: String,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, remote, tag);
        unsupported_fut("delete_remote_tag")
    }

    fn push_tag(
        &self,
        context: RepoContext,
        remote: String,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, remote, tag);
        unsupported_fut("push_tag")
    }

    fn stash_push(
        &self,
        context: RepoContext,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, message);
        unsupported_fut("stash_push")
    }

    fn stash_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path);
        unsupported_fut("stash_file")
    }

    fn stash_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
        message: Option<String>,
        include_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, dir, message, include_untracked);
        unsupported_fut("stash_directory")
    }

    fn stash_pop(
        &self,
        context: RepoContext,
        reference: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, reference);
        unsupported_fut("stash_pop")
    }

    fn stash_apply(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, reference);
        unsupported_fut("stash_apply")
    }

    fn stash_drop(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, reference);
        unsupported_fut("stash_drop")
    }

    fn fetch_all(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("fetch_all")
    }

    fn fetch_all_background(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("fetch_all_background")
    }

    fn fetch_all_background_with_timeout(
        &self,
        context: RepoContext,
        timeout: Duration,
        cancel: Option<CancellationToken>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, timeout, cancel);
        unsupported_fut("fetch_all_background_with_timeout")
    }

    fn fetch_remote(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, name);
        unsupported_fut("fetch_remote")
    }

    fn pull(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("pull")
    }

    fn pull_with_mode(
        &self,
        context: RepoContext,
        mode: PullMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, mode);
        unsupported_fut("pull_with_mode")
    }

    fn pull_branch(
        &self,
        context: RepoContext,
        remote: String,
        remote_branch: String,
        local_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, remote, remote_branch, local_branch);
        unsupported_fut("pull_branch")
    }

    fn pull_from_remote_branch_and_track(
        &self,
        context: RepoContext,
        mode: PullMode,
        remote: String,
        remote_branch: String,
        local_branch: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, mode, remote, remote_branch, local_branch);
        unsupported_fut("pull_from_remote_branch_and_track")
    }

    fn batch_pull_repository(
        &self,
        path: PathBuf,
        strategy: BatchPullStrategy,
    ) -> BoxFuture<'_, Result<(BatchPullOutcome, RepoBadgeStatus), BackendError>> {
        let _ = (path, strategy);
        unsupported_fut("batch_pull_repository")
    }

    fn push(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("push")
    }

    fn push_force(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("push_force")
    }

    fn push_branch(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, remote, local_branch, remote_branch);
        unsupported_fut("push_branch")
    }

    fn push_branch_force(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, remote, local_branch, remote_branch);
        unsupported_fut("push_branch_force")
    }

    fn push_to_remote_branch_and_track(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, remote, local_branch, remote_branch);
        unsupported_fut("push_to_remote_branch_and_track")
    }

    fn add_remote(
        &self,
        context: RepoContext,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, name, fetch_url, push_url);
        unsupported_fut("add_remote")
    }

    fn edit_remote(
        &self,
        context: RepoContext,
        current_name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, current_name, new_name, fetch_url, push_url);
        unsupported_fut("edit_remote")
    }

    fn remove_remote(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, name);
        unsupported_fut("remove_remote")
    }

    fn add_worktree(
        &self,
        context: RepoContext,
        path: PathBuf,
        branch: Option<String>,
        start: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path, branch, start);
        unsupported_fut("add_worktree")
    }

    fn remove_worktree(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path);
        unsupported_fut("remove_worktree")
    }

    fn remove_worktree_force(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path);
        unsupported_fut("remove_worktree_force")
    }

    fn add_submodule(
        &self,
        context: RepoContext,
        url: String,
        path: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, url, path);
        unsupported_fut("add_submodule")
    }

    fn init_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path);
        unsupported_fut("init_submodule")
    }

    fn update_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path);
        unsupported_fut("update_submodule")
    }

    fn remove_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path);
        unsupported_fut("remove_submodule")
    }
}

/// Optional/advanced Git operations (blame, file history, reflog, rebase,
/// merge, cherry-pick, revert, reset, bisect, clone/init). Every method
/// defaults to [`BackendError::Unsupported`] so remote transports can roll out
/// support incrementally.
pub trait AsyncRepoAdvancedService {
    fn load_file_blame(
        &self,
        context: RepoContext,
        rev: Option<String>,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<FileBlame, BackendError>> {
        let _ = (context, rev, path);
        unsupported_fut("load_file_blame")
    }

    fn load_file_history(
        &self,
        context: RepoContext,
        path: PathBuf,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<FileHistoryEntry>, BackendError>> {
        let _ = (context, path, limit);
        unsupported_fut("load_file_history")
    }

    fn load_line_history(
        &self,
        context: RepoContext,
        path: PathBuf,
        start_line: usize,
        end_line: usize,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<FileHistoryEntry>, BackendError>> {
        let _ = (context, path, start_line, end_line, limit);
        unsupported_fut("load_line_history")
    }

    fn load_reflog(
        &self,
        context: RepoContext,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<ReflogEntry>, BackendError>> {
        let _ = (context, limit);
        unsupported_fut("load_reflog")
    }

    fn merge_branch(
        &self,
        context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, branch);
        unsupported_fut("merge_branch")
    }

    fn abort_merge(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("abort_merge")
    }

    fn continue_merge(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("continue_merge")
    }

    fn cherry_pick_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, oid);
        unsupported_fut("cherry_pick_commit")
    }

    fn abort_cherry_pick(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("abort_cherry_pick")
    }

    fn continue_cherry_pick(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("continue_cherry_pick")
    }

    fn revert_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, oid);
        unsupported_fut("revert_commit")
    }

    fn abort_revert(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("abort_revert")
    }

    fn continue_revert(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("continue_revert")
    }

    fn reset_commit(
        &self,
        context: RepoContext,
        oid: String,
        mode: ResetMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, oid, mode);
        unsupported_fut("reset_commit")
    }

    fn apply_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, patch);
        unsupported_fut("apply_patch")
    }

    fn rewrite(
        &self,
        context: RepoContext,
        oid: String,
        operation: Rewrite,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, oid, operation, message);
        unsupported_fut("rewrite")
    }

    fn rebase_onto(
        &self,
        context: RepoContext,
        target: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, target);
        unsupported_fut("rebase_onto")
    }

    fn load_rebase_plan(
        &self,
        context: RepoContext,
        base_oid: String,
    ) -> BoxFuture<'_, Result<Vec<RebasePlanItem>, BackendError>> {
        let _ = (context, base_oid);
        unsupported_fut("load_rebase_plan")
    }

    fn execute_interactive_rebase(
        &self,
        context: RepoContext,
        base_oid: Option<String>,
        plan: Vec<RebasePlanItem>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, base_oid, plan);
        unsupported_fut("execute_interactive_rebase")
    }

    fn abort_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("abort_rebase")
    }

    fn continue_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("continue_rebase")
    }

    fn skip_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("skip_rebase")
    }

    fn bisect_status(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<BisectStatus, BackendError>> {
        let _ = context;
        Box::pin(async { Ok(BisectStatus::default()) })
    }

    fn bisect_start(
        &self,
        context: RepoContext,
        bad_rev: String,
        good_rev: String,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        let _ = (context, bad_rev, good_rev);
        unsupported_fut("bisect_start")
    }

    fn bisect_mark(
        &self,
        context: RepoContext,
        mark: BisectMark,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        let _ = (context, mark);
        unsupported_fut("bisect_mark")
    }

    fn bisect_reset(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = context;
        unsupported_fut("bisect_reset")
    }

    fn clone_repository(
        &self,
        url: String,
        destination: PathBuf,
        options: githunk_git_types::CloneOptions,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (url, destination, options);
        unsupported_fut("clone_repository")
    }

    fn init_repository(
        &self,
        path: PathBuf,
        initial_branch: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (path, initial_branch);
        unsupported_fut("init_repository")
    }
}

/// Default no-op [`AsyncRepoAdvancedService`] returning `Unsupported` for all methods.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnsupportedAdvancedService;

impl AsyncRepoAdvancedService for UnsupportedAdvancedService {}

/// Asynchronous repository file-change event stream provider.
pub trait AsyncRepoWatchService {
    fn subscribe(
        &self,
        paths: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<WatchSubscription, BackendError>> {
        let _ = paths;
        Box::pin(async { Ok(WatchSubscription::empty()) })
    }
}

/// Default no-op [`AsyncRepoWatchService`] emitting no events.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopRepoWatchService;

impl AsyncRepoWatchService for NoopRepoWatchService {}

/// Asynchronous persistence contract for review ledger records and branch bookmarks.
pub trait AsyncReviewStore {
    fn query_records(
        &self,
        query: ReviewQuery,
    ) -> BoxFuture<'_, Result<Vec<ReviewRecord>, BackendError>>;

    fn save_record(&self, record: ReviewRecord) -> BoxFuture<'_, Result<(), BackendError>>;

    fn delete_record(
        &self,
        id: String,
        created_at: i64,
    ) -> BoxFuture<'_, Result<bool, BackendError>>;

    fn load_all_records(&self) -> BoxFuture<'_, Result<Vec<ReviewRecord>, BackendError>>;

    fn find_latest_record_for_target(
        &self,
        repo_id: String,
        submodule_path: Option<String>,
        target: ReviewTarget,
    ) -> BoxFuture<'_, Result<Option<ReviewRecord>, BackendError>>;

    fn load_bookmarks(&self) -> BoxFuture<'_, Result<Vec<BranchReviewBookmark>, BackendError>>;

    fn bookmark_for(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<Option<BranchReviewBookmark>, BackendError>>;

    fn upsert_bookmark(
        &self,
        bookmark: BranchReviewBookmark,
    ) -> BoxFuture<'_, Result<(), BackendError>>;

    fn remove_bookmark(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<bool, BackendError>>;

    fn stats(&self) -> BoxFuture<'_, Result<ReviewStoreStats, BackendError>>;
}

pub fn map_review_ledger_error(err: ReviewLedgerError) -> BackendError {
    match err {
        ReviewLedgerError::Io(io_err) => BackendError::Io(io_err.to_string()),
        ReviewLedgerError::Json(json_err) => BackendError::Io(json_err.to_string()),
    }
}

#[derive(Clone, Default)]
pub struct MemoryAsyncReviewStore {
    inner: Arc<Mutex<MemoryReviewInner>>,
}

#[derive(Default)]
struct MemoryReviewInner {
    records: Vec<ReviewRecord>,
    bookmarks: Vec<BranchReviewBookmark>,
}

impl AsyncReviewStore for MemoryAsyncReviewStore {
    fn query_records(
        &self,
        query: ReviewQuery,
    ) -> BoxFuture<'_, Result<Vec<ReviewRecord>, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let guard = inner
                .lock()
                .map_err(|e| BackendError::Io(format!("memory review store poisoned: {e}")))?;
            let mut out: Vec<ReviewRecord> = guard
                .records
                .iter()
                .filter(|rec| {
                    if let Some(since) = query.since_ts
                        && rec.created_at < since
                    {
                        return false;
                    }
                    if let Some(until) = query.until_ts
                        && rec.created_at > until
                    {
                        return false;
                    }
                    if let Some(ref ids) = query.repo_ids
                        && !ids.contains(&rec.repo_id)
                    {
                        return false;
                    }
                    true
                })
                .cloned()
                .collect();
            out.sort_by_key(|r| std::cmp::Reverse(r.created_at));
            Ok(out)
        })
    }

    fn save_record(&self, record: ReviewRecord) -> BoxFuture<'_, Result<(), BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut guard = inner
                .lock()
                .map_err(|e| BackendError::Io(format!("memory review store poisoned: {e}")))?;
            if let Some(slot) = guard.records.iter_mut().find(|r| r.id == record.id) {
                *slot = record;
            } else {
                guard.records.push(record);
            }
            Ok(())
        })
    }

    fn delete_record(
        &self,
        id: String,
        _created_at: i64,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut guard = inner
                .lock()
                .map_err(|e| BackendError::Io(format!("memory review store poisoned: {e}")))?;
            let before = guard.records.len();
            guard.records.retain(|r| r.id != id);
            Ok(guard.records.len() != before)
        })
    }

    fn load_all_records(&self) -> BoxFuture<'_, Result<Vec<ReviewRecord>, BackendError>> {
        self.query_records(ReviewQuery::default())
    }

    fn find_latest_record_for_target(
        &self,
        repo_id: String,
        submodule_path: Option<String>,
        target: ReviewTarget,
    ) -> BoxFuture<'_, Result<Option<ReviewRecord>, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let guard = inner
                .lock()
                .map_err(|e| BackendError::Io(format!("memory review store poisoned: {e}")))?;
            let found = guard
                .records
                .iter()
                .filter(|rec| {
                    rec.repo_id == repo_id
                        && rec.submodule_path == submodule_path
                        && rec.target == target
                })
                .max_by_key(|rec| rec.updated_at)
                .cloned();
            Ok(found)
        })
    }

    fn load_bookmarks(&self) -> BoxFuture<'_, Result<Vec<BranchReviewBookmark>, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let guard = inner
                .lock()
                .map_err(|e| BackendError::Io(format!("memory review store poisoned: {e}")))?;
            Ok(guard.bookmarks.clone())
        })
    }

    fn bookmark_for(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<Option<BranchReviewBookmark>, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let guard = inner
                .lock()
                .map_err(|e| BackendError::Io(format!("memory review store poisoned: {e}")))?;
            Ok(guard
                .bookmarks
                .iter()
                .find(|bm| bm.repo_common_dir == common_dir && bm.branch_ref == branch_ref)
                .cloned())
        })
    }

    fn upsert_bookmark(
        &self,
        bookmark: BranchReviewBookmark,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut guard = inner
                .lock()
                .map_err(|e| BackendError::Io(format!("memory review store poisoned: {e}")))?;
            if let Some(slot) = guard.bookmarks.iter_mut().find(|bm| {
                bm.repo_common_dir == bookmark.repo_common_dir
                    && bm.branch_ref == bookmark.branch_ref
            }) {
                *slot = bookmark;
            } else {
                guard.bookmarks.push(bookmark);
            }
            Ok(())
        })
    }

    fn remove_bookmark(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut guard = inner
                .lock()
                .map_err(|e| BackendError::Io(format!("memory review store poisoned: {e}")))?;
            let before = guard.bookmarks.len();
            guard
                .bookmarks
                .retain(|bm| !(bm.repo_common_dir == common_dir && bm.branch_ref == branch_ref));
            Ok(guard.bookmarks.len() != before)
        })
    }

    fn stats(&self) -> BoxFuture<'_, Result<ReviewStoreStats, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let guard = inner
                .lock()
                .map_err(|e| BackendError::Io(format!("memory review store poisoned: {e}")))?;
            Ok(ReviewStoreStats {
                total_records: guard.records.len(),
                total_bookmarks: guard.bookmarks.len(),
            })
        })
    }
}

/// Asynchronous JSON document persistence for settings, keymaps, and workspaces.
pub trait AsyncPersistenceStore {
    fn load_settings_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>>;
    fn save_settings_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>>;
    fn load_keymap_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>>;
    fn save_keymap_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>>;
    fn load_workspaces_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>>;
    fn save_workspaces_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>>;
}

#[derive(Clone, Default)]
pub struct MemoryAsyncPersistenceStore {
    inner: Arc<Mutex<MemoryPersistenceInner>>,
}

#[derive(Default)]
struct MemoryPersistenceInner {
    settings: Option<String>,
    keymap: Option<String>,
    workspaces: Option<String>,
}

impl AsyncPersistenceStore for MemoryAsyncPersistenceStore {
    fn load_settings_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            Ok(inner
                .lock()
                .map_err(|e| BackendError::Io(e.to_string()))?
                .settings
                .clone())
        })
    }

    fn save_settings_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            inner
                .lock()
                .map_err(|e| BackendError::Io(e.to_string()))?
                .settings = Some(json);
            Ok(())
        })
    }

    fn load_keymap_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            Ok(inner
                .lock()
                .map_err(|e| BackendError::Io(e.to_string()))?
                .keymap
                .clone())
        })
    }

    fn save_keymap_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            inner
                .lock()
                .map_err(|e| BackendError::Io(e.to_string()))?
                .keymap = Some(json);
            Ok(())
        })
    }

    fn load_workspaces_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            Ok(inner
                .lock()
                .map_err(|e| BackendError::Io(e.to_string()))?
                .workspaces
                .clone())
        })
    }

    fn save_workspaces_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            inner
                .lock()
                .map_err(|e| BackendError::Io(e.to_string()))?
                .workspaces = Some(json);
            Ok(())
        })
    }
}

/// Default no-op [`AsyncRepoReadService`] returning `Unsupported` for all methods.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopRepoReadService;

impl AsyncRepoReadService for NoopRepoReadService {}

/// Default no-op [`AsyncRepoWriteService`] returning `Unsupported` for all methods.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopRepoWriteService;

impl AsyncRepoWriteService for NoopRepoWriteService {}

/// Complete per-origin repository service bundle injected by [`BackendRouter`].
#[derive(Clone)]
pub struct RepoServiceBundle {
    pub origin: RepoOrigin,
    pub capabilities: GitBackendCapabilities,
    pub read: Rc<dyn AsyncRepoReadService>,
    pub write: Rc<dyn AsyncRepoWriteService>,
    pub advanced: Rc<dyn AsyncRepoAdvancedService>,
    pub watch: Rc<dyn AsyncRepoWatchService>,
}

impl RepoServiceBundle {
    /// Builds a disconnected no-op bundle backed by local origin metadata for tests.
    pub fn noop() -> Self {
        Self {
            origin: RepoOrigin::Local,
            capabilities: GitBackendCapabilities::remote_basic(true),
            read: Rc::new(NoopRepoReadService),
            write: Rc::new(NoopRepoWriteService),
            advanced: Rc::new(UnsupportedAdvancedService),
            watch: Rc::new(NoopRepoWatchService),
        }
    }
}

/// Pluggable backend provider responsible for one or more [`RepoOrigin`]
/// schemes (e.g. Local Git, Remote SSH, Remote WebSocket, Forge VFS).
pub trait OriginBackendProvider {
    /// Stable identifier for this provider (e.g. `"local"`, `"ssh"`, `"forge-vfs"`).
    fn id(&self) -> &'static str;

    /// Returns `true` if this provider handles `origin`.
    fn supports(&self, origin: &RepoOrigin) -> bool;

    /// Synchronously returns an already-connected service bundle if available.
    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>>;

    /// Asynchronously connects or initializes a service bundle for `origin`.
    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>>;

    /// Disconnects an active origin managed by this provider.
    fn disconnect(&self, _origin: &RepoOrigin) {}

    /// Returns the current connection state for `origin`.
    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if self.resolve(origin).is_some() {
            OriginConnectionState::Local
        } else {
            OriginConnectionState::Disconnected
        }
    }

    /// Returns all origins currently connected through this provider.
    fn connected_origins(&self) -> Vec<RepoOrigin> {
        Vec::new()
    }

    /// Optional background state-change notification future (returns `false`
    /// if this provider does not emit unsolicited connection events).
    fn wait_for_state_change(&self) -> BoxFuture<'static, bool> {
        Box::pin(async { false })
    }
}

/// Multi-origin router enabling a single `AppShell` window to host mixed
/// local tabs and remote SSH/Web/Forge tabs concurrently.
pub trait BackendRouter {
    fn default_origin(&self) -> RepoOrigin;

    /// Returns `true` if this router has a provider capable of handling `origin`
    /// (even if it is not yet connected).
    fn supports(&self, origin: &RepoOrigin) -> bool {
        self.resolve(origin).is_some()
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>>;

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>>;

    fn disconnect(&self, origin: &RepoOrigin);

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState;

    fn connected_origins(&self) -> Vec<RepoOrigin>;

    /// Registers an additional [`OriginBackendProvider`] dynamically (for
    /// example, when a workbench plugin supplies its own repository backend).
    /// Routers that do not support dynamic composition ignore this call.
    fn register_provider(&self, _provider: Rc<dyn OriginBackendProvider>) {}

    /// Waits for the next asynchronous remote connection state change (such as
    /// an unexpected SSH disconnect) and returns `true` when UI state should
    /// refresh. Returns `false` if this router does not emit background events.
    fn wait_for_state_change(&self) -> BoxFuture<'static, bool> {
        Box::pin(async { false })
    }
}

/// Simple [`OriginBackendProvider`] wrapping a pre-built static [`RepoServiceBundle`].
#[derive(Clone)]
pub struct StaticOriginBackendProvider {
    id: &'static str,
    bundle: Rc<RepoServiceBundle>,
    state: OriginConnectionState,
}

impl StaticOriginBackendProvider {
    pub fn new(
        id: &'static str,
        bundle: Rc<RepoServiceBundle>,
        state: OriginConnectionState,
    ) -> Self {
        Self { id, bundle, state }
    }
}

impl OriginBackendProvider for StaticOriginBackendProvider {
    fn id(&self) -> &'static str {
        self.id
    }

    fn supports(&self, origin: &RepoOrigin) -> bool {
        self.bundle.origin.connection_key() == origin.connection_key()
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        self.supports(origin).then(|| Rc::clone(&self.bundle))
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        let resolved = self.resolve(&origin);
        Box::pin(async move {
            resolved.ok_or_else(|| {
                BackendError::Unsupported(format!(
                    "origin {} is not supported by provider {}",
                    origin.connection_key(),
                    self.id
                ))
            })
        })
    }

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if self.supports(origin) {
            self.state.clone()
        } else {
            OriginConnectionState::Disconnected
        }
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        vec![self.bundle.origin.clone()]
    }
}

/// Composable [`BackendRouter`] that dispatches each [`RepoOrigin`] to the
/// first matching registered [`OriginBackendProvider`].
///
/// Hosts register core providers (such as Local or WebSocket) at startup, and
/// plugins can register additional providers (such as Remote SSH or Forge VFS)
/// via [`BackendRouter::register_provider`] without modifying any core crate.
#[derive(Clone)]
pub struct CompositeBackendRouter {
    default_origin: RepoOrigin,
    providers: Rc<std::cell::RefCell<Vec<Rc<dyn OriginBackendProvider>>>>,
}

impl CompositeBackendRouter {
    pub fn new(default_origin: RepoOrigin) -> Self {
        Self {
            default_origin,
            providers: Rc::new(std::cell::RefCell::new(Vec::new())),
        }
    }

    pub fn with_provider(self, provider: Rc<dyn OriginBackendProvider>) -> Self {
        self.add_provider(provider);
        self
    }

    pub fn add_provider(&self, provider: Rc<dyn OriginBackendProvider>) {
        let mut list = self.providers.borrow_mut();
        if let Some(slot) = list.iter_mut().find(|p| p.id() == provider.id()) {
            *slot = provider;
        } else {
            list.push(provider);
        }
    }

    fn find_provider(&self, origin: &RepoOrigin) -> Option<Rc<dyn OriginBackendProvider>> {
        self.providers
            .borrow()
            .iter()
            .find(|p| p.supports(origin))
            .cloned()
    }
}

impl BackendRouter for CompositeBackendRouter {
    fn default_origin(&self) -> RepoOrigin {
        self.default_origin.clone()
    }

    fn supports(&self, origin: &RepoOrigin) -> bool {
        self.providers.borrow().iter().any(|p| p.supports(origin))
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        self.find_provider(origin)?.resolve(origin)
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        let provider = self.find_provider(&origin);
        Box::pin(async move {
            let Some(provider) = provider else {
                return Err(BackendError::Unsupported(format!(
                    "no backend provider registered for origin {}",
                    origin.connection_key()
                )));
            };
            provider.connect(origin).await
        })
    }

    fn disconnect(&self, origin: &RepoOrigin) {
        if let Some(provider) = self.find_provider(origin) {
            provider.disconnect(origin);
        }
    }

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        self.find_provider(origin)
            .map(|p| p.connection_state(origin))
            .unwrap_or(OriginConnectionState::Disconnected)
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        let mut origins = Vec::new();
        for provider in self.providers.borrow().iter() {
            for origin in provider.connected_origins() {
                if !origins
                    .iter()
                    .any(|o: &RepoOrigin| o.connection_key() == origin.connection_key())
                {
                    origins.push(origin);
                }
            }
        }
        origins
    }

    fn register_provider(&self, provider: Rc<dyn OriginBackendProvider>) {
        self.add_provider(provider);
    }

    fn wait_for_state_change(&self) -> BoxFuture<'static, bool> {
        let mut futures: Vec<BoxFuture<'static, bool>> = self
            .providers
            .borrow()
            .iter()
            .map(|p| p.wait_for_state_change())
            .collect();
        Box::pin(async move {
            while !futures.is_empty() {
                let (changed, _index, remaining) = futures::future::select_all(futures).await;
                if changed {
                    return true;
                }
                futures = remaining;
            }
            false
        })
    }
}

/// Simple single-origin [`BackendRouter`] wrapping a pre-built [`RepoServiceBundle`].
#[derive(Clone)]
pub struct StaticBackendRouter {
    bundle: Rc<RepoServiceBundle>,
    state: OriginConnectionState,
}

impl StaticBackendRouter {
    pub fn new(bundle: Rc<RepoServiceBundle>, state: OriginConnectionState) -> Self {
        Self { bundle, state }
    }
}

impl BackendRouter for StaticBackendRouter {
    fn default_origin(&self) -> RepoOrigin {
        self.bundle.origin.clone()
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        (self.bundle.origin.connection_key() == origin.connection_key())
            .then(|| Rc::clone(&self.bundle))
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        let resolved = self.resolve(&origin);
        Box::pin(async move {
            resolved.ok_or_else(|| {
                BackendError::Unsupported(format!(
                    "origin {} is not configured on this static router",
                    origin.connection_key()
                ))
            })
        })
    }

    fn disconnect(&self, _origin: &RepoOrigin) {}

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if self.bundle.origin.connection_key() == origin.connection_key() {
            self.state.clone()
        } else {
            OriginConnectionState::Disconnected
        }
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        vec![self.bundle.origin.clone()]
    }
}

/// Result of executing a command in a remote or demo terminal backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalCommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub cwd: String,
    pub truncated: bool,
}

/// Asynchronous terminal command executor used by Web/Demo shells to run
/// interactive commands against a remote `githunk-server` or in-memory demo.
pub trait AsyncTerminalExecutor {
    fn run_command(
        &self,
        cwd: PathBuf,
        command: String,
    ) -> BoxFuture<'_, Result<TerminalCommandOutput, BackendError>>;
}

/// Top-level backend services bundle passed into the shared `AppShell`.
#[derive(Clone)]
pub struct AppServices {
    pub router: Rc<dyn BackendRouter>,
    pub review_store: Rc<dyn AsyncReviewStore>,
    pub persistence: Rc<dyn AsyncPersistenceStore>,
    pub activity: Option<Rc<dyn AsyncActivityBackend>>,
    pub terminal: Option<Rc<dyn AsyncTerminalExecutor>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_review_ledger::{
        ReviewAuthorRef, ReviewCategory, ReviewComment, ReviewSeverity, ReviewSource, ReviewVerdict,
    };

    #[test]
    fn memory_async_review_and_persistence_stores_round_trip() {
        futures::executor::block_on(async {
            let persistence = MemoryAsyncPersistenceStore::default();
            assert_eq!(persistence.load_settings_json().await.unwrap(), None);
            persistence
                .save_settings_json("{\"zoom\":1.1}".to_owned())
                .await
                .unwrap();
            assert_eq!(
                persistence.load_settings_json().await.unwrap().as_deref(),
                Some("{\"zoom\":1.1}")
            );
            persistence
                .save_keymap_json("{\"bindings\":{}}".to_owned())
                .await
                .unwrap();
            persistence
                .save_workspaces_json("{\"tabs\":[]}".to_owned())
                .await
                .unwrap();
            assert!(persistence.load_keymap_json().await.unwrap().is_some());
            assert!(persistence.load_workspaces_json().await.unwrap().is_some());

            let reviews = MemoryAsyncReviewStore::default();
            let rec = ReviewRecord {
                id: "rev-1".to_owned(),
                source: ReviewSource::Local,
                repo_id: "r_1".to_owned(),
                submodule_path: None,
                target: ReviewTarget::Commit {
                    oid: "0123456789abcdef0123456789abcdef01234567".to_owned(),
                },
                reviewer: ReviewAuthorRef {
                    name: "Alice".to_owned(),
                    email: "alice@example.com".to_owned(),
                },
                reviewees: Vec::new(),
                verdict: ReviewVerdict::Approved,
                summary: "LGTM".to_owned(),
                comments: vec![ReviewComment {
                    id: "c1".to_owned(),
                    path: "src/lib.rs".to_owned(),
                    side: Some("modified".to_owned()),
                    start_line: Some(1),
                    end_line: Some(1),
                    code_excerpt: None,
                    severity: ReviewSeverity::Note,
                    category: ReviewCategory::General,
                    body: "Nice".to_owned(),
                    target_author: None,
                    resolved: false,
                    created_at: 100,
                }],
                total_files: 1,
                covered_commits: 1,
                covered_insertions: 1,
                covered_deletions: 0,
                created_at: 100,
                updated_at: 100,
            };
            reviews.save_record(rec.clone()).await.unwrap();
            assert_eq!(reviews.load_all_records().await.unwrap().len(), 1);
            assert!(
                reviews
                    .find_latest_record_for_target("r_1".to_owned(), None, rec.target.clone(),)
                    .await
                    .unwrap()
                    .is_some()
            );
            let bm = BranchReviewBookmark {
                repo_common_dir: PathBuf::from("/repo/.git"),
                branch_ref: "refs/heads/feat".to_owned(),
                last_reviewed_oid: "abc".to_owned(),
                base_branch: Some("main".to_owned()),
                last_review_id: "rev-1".to_owned(),
                updated_at: 101,
            };
            reviews.upsert_bookmark(bm).await.unwrap();
            assert_eq!(reviews.stats().await.unwrap().total_bookmarks, 1);
            assert!(
                reviews
                    .remove_bookmark(PathBuf::from("/repo/.git"), "refs/heads/feat".to_owned())
                    .await
                    .unwrap()
            );
            assert!(
                reviews
                    .delete_record("rev-1".to_owned(), 100)
                    .await
                    .unwrap()
            );
            assert_eq!(reviews.stats().await.unwrap().total_records, 0);
        });
    }

    #[test]
    fn static_backend_router_resolves_matching_origin_and_watch_empty_closes() {
        struct DummyRead;
        impl AsyncRepoReadService for DummyRead {}
        struct DummyWrite;
        impl AsyncRepoWriteService for DummyWrite {}

        let bundle = Rc::new(RepoServiceBundle {
            origin: RepoOrigin::Local,
            capabilities: GitBackendCapabilities::local_full(),
            read: Rc::new(DummyRead),
            write: Rc::new(DummyWrite),
            advanced: Rc::new(UnsupportedAdvancedService),
            watch: Rc::new(NoopRepoWatchService),
        });
        let router = StaticBackendRouter::new(bundle, OriginConnectionState::Local);
        assert_eq!(router.default_origin(), RepoOrigin::Local);
        assert!(router.resolve(&RepoOrigin::Local).is_some());
        assert!(router.resolve(&RepoOrigin::Demo).is_none());
        assert_eq!(router.connected_origins(), vec![RepoOrigin::Local]);

        let mut sub = WatchSubscription::empty();
        assert!(sub.events.try_recv().is_err());
    }

    #[test]
    fn composite_backend_router_dispatches_and_supports_dynamic_registration() {
        let local_bundle = Rc::new(RepoServiceBundle {
            origin: RepoOrigin::Local,
            capabilities: GitBackendCapabilities::local_full(),
            read: Rc::new(NoopRepoReadService),
            write: Rc::new(NoopRepoWriteService),
            advanced: Rc::new(UnsupportedAdvancedService),
            watch: Rc::new(NoopRepoWatchService),
        });
        let demo_bundle = Rc::new(RepoServiceBundle {
            origin: RepoOrigin::Demo,
            capabilities: GitBackendCapabilities::demo(),
            read: Rc::new(NoopRepoReadService),
            write: Rc::new(NoopRepoWriteService),
            advanced: Rc::new(UnsupportedAdvancedService),
            watch: Rc::new(NoopRepoWatchService),
        });

        let router = CompositeBackendRouter::new(RepoOrigin::Local).with_provider(Rc::new(
            StaticOriginBackendProvider::new("local", local_bundle, OriginConnectionState::Local),
        ));

        assert_eq!(router.default_origin(), RepoOrigin::Local);
        assert!(router.supports(&RepoOrigin::Local));
        assert!(!router.supports(&RepoOrigin::Demo));
        assert!(router.resolve(&RepoOrigin::Local).is_some());
        assert!(router.resolve(&RepoOrigin::Demo).is_none());
        assert_eq!(router.connected_origins(), vec![RepoOrigin::Local]);

        let router_trait: &dyn BackendRouter = &router;
        router_trait.register_provider(Rc::new(StaticOriginBackendProvider::new(
            "demo",
            demo_bundle,
            OriginConnectionState::Connected {
                server_version: "demo".to_owned(),
                read_only: false,
            },
        )));

        assert!(router.supports(&RepoOrigin::Demo));
        assert!(router.resolve(&RepoOrigin::Demo).is_some());
        assert_eq!(router.connected_origins().len(), 2);

        futures::executor::block_on(async {
            let demo = router.connect(RepoOrigin::Demo).await.unwrap();
            assert_eq!(demo.origin, RepoOrigin::Demo);
            let ssh = RepoOrigin::RemoteSsh {
                destination: "dev@missing".to_owned(),
                port: None,
                remote_binary: None,
                remote_socket: None,
                identity_file: None,
            };
            assert!(matches!(
                router.connect(ssh).await,
                Err(BackendError::Unsupported(_))
            ));
            assert!(!router.wait_for_state_change().await);
        });
    }
}
