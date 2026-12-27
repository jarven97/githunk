use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_core::{
    CommitHistory, CommitPair, CommitPatchKind, ConflictStages, FileChange, FileDiff,
    HistoryVisibility, LocalRefsSnapshot, RemoteAndTagRefsSnapshot, RepoBadgeStatus, RepoContext,
    RepoFilePreview, RepoSnapshot, RepoSummary, ResolvedRepoTarget, SnapshotRefreshTimings,
    WatchScope,
};

use crate::{BackendError, CommitLineStats, RangeAuthorSummary};

use super::*;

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

    #[allow(clippy::type_complexity)]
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

    /// Lazily reads a raw Git blob by OID up to `max_bytes` (used by media/PDF/office
    /// renderers so large objects are never loaded eagerly into memory).
    fn load_blob_bytes(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        max_bytes: u64,
    ) -> BoxFuture<'_, Result<Arc<Vec<u8>>, BackendError>> {
        let _ = (context, oid, max_bytes);
        unsupported_fut("load_blob_bytes")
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

/// Default no-op [`AsyncRepoReadService`] returning `Unsupported` for all methods.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopRepoReadService;

impl AsyncRepoReadService for NoopRepoReadService {}
