use githunk_backend::{
    AsyncRepoReadService, BackendError, BoxFuture, GitUserIdentity, RefreshSnapshotRequest,
    RefreshSnapshotSmartOutcome,
};
use githunk_core::{
    CommitHistory, CommitLineStats, CommitPair, CommitPatchKind, ConflictStages, FileChange,
    FileDiff, HistoryLoadTimings, HistoryVisibility, LocalRefsSnapshot, RangeAuthorSummary,
    RemoteAndTagRefsSnapshot, RepoBadgeStatus, RepoContext, RepoFilePreview, RepoSnapshot,
    ResolvedRepoTarget, SnapshotRefreshTimings, WatchScope,
};
use githunk_executor::{GitExecutorPool, MutationGate};
use githunk_git_core::error::SnapshotError;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::*;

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
        use githunk_git_core::context::RepoContextExt as _;
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            RepoContext::open(&path).map_err(map_context_err)
        })
    }

    fn load_snapshot_head_only(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            githunk_git_core::load_snapshot_head_only(&path).map_err(map_snapshot_err)
        })
    }

    fn load_local_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<LocalRefsSnapshot, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            githunk_git_core::load_local_refs(&context, &cli).map_err(map_snapshot_err)
        })
    }

    fn load_remote_and_tag_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<RemoteAndTagRefsSnapshot, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            githunk_git_core::load_remote_and_tag_refs(&context, &cli).map_err(map_snapshot_err)
        })
    }

    fn load_working_tree_snapshot(
        &self,
        snapshot: RepoSnapshot,
        scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::RepoLoad, move || {
            githunk_git_core::load_working_tree_snapshot_with_options(
                snapshot,
                &cli,
                scan_other_worktrees,
            )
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
            githunk_git_core::load_snapshot_with_parents_with_timings(&path, parent_stack, &cli)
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
            githunk_git_core::refresh_snapshot_scoped_with_timings(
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
        use githunk_git_core::context::RepoContextExt as _;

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
                    let (current_git_stamp, current_meta_stamp) =
                        githunk_git_core::git_stamps(&prev.context);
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
                        githunk_git_core::refresh_snapshot_scoped_with_timings(
                            &prev,
                            watch_scope,
                            scan_other_worktrees,
                            &cli,
                        )?
                    }
                    (Some(prev), None)
                        if !scan_other_worktrees && prev.context.work_dir == path =>
                    {
                        githunk_git_core::refresh_snapshot_scoped_with_timings(
                            &prev,
                            WatchScope::ALL,
                            false,
                            &cli,
                        )?
                    }
                    _ => githunk_git_core::load_snapshot_with_parents_with_timings(
                        &path,
                        parent_stack,
                        &cli,
                    )?,
                };
                let post_stamp_started = std::time::Instant::now();
                let (git_stamp, meta_stamp) = githunk_git_core::git_stamps(&snapshot.context);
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
            Ok(githunk_git_core::git_metadata_stamp(&context))
        })
    }

    fn git_index_and_metadata_stamp(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<u64>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(githunk_git_core::git_index_and_metadata_stamp(&context))
        })
    }

    fn git_stamps(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(Option<u64>, Option<u64>), BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(githunk_git_core::git_stamps(&context))
        })
    }

    fn inspect_repo_badge_status(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoBadgeStatus, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(githunk_git_core::inspect_repo_badge_status_with_cli(
                &path, &cli,
            ))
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
            let mut history = githunk_git_core::load_history_first_page_fast(
                &context,
                &cli,
                head,
                limit,
                &visibility,
            )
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
            let mut history = githunk_git_core::load_history_page_with_visibility(
                &context,
                &cli,
                limit,
                &visibility,
            )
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
            let mut history =
                githunk_git_core::load_history_with_visibility(&context, &cli, &visibility)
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
            let mut history = githunk_git_core::load_history_at_head_with_visibility(
                &context,
                &cli,
                head,
                &visibility,
            )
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
            let mut history = githunk_git_core::load_history_page_at_head(
                &context,
                &cli,
                head,
                limit,
                &visibility,
            )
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
            githunk_git_core::load_commit_files(&context, &cli, oid).map_err(map_history_err)
        })
    }

    fn load_commit_pair_files(
        &self,
        context: RepoContext,
        pair: CommitPair,
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::load_commit_pair_files(&context, &cli, pair).map_err(map_history_err)
        })
    }

    fn commit_worktree_files(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::commit_worktree_files(&context, &cli, oid).map_err(map_history_err)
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
            githunk_git_core::load_commit_patch(&context, &cli, oid, kind)
                .map_err(map_commit_action_err)
        })
    }

    fn load_commit_body(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(githunk_git_core::load_commit_body(&context, oid))
        })
    }

    fn load_worktree_file_diffs(
        &self,
        context: RepoContext,
        changes: Vec<FileChange>,
        staged: bool,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::load_worktree_file_diffs(&context, &changes, staged)
                .map_err(map_diff_err)
        })
    }

    fn load_commit_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::load_commit_file_diffs(&context, &oid, &changes).map_err(map_diff_err)
        })
    }

    fn load_commit_pair_file_diffs(
        &self,
        context: RepoContext,
        pair: CommitPair,
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::load_commit_pair_file_diffs(&context, pair, &changes)
                .map_err(map_diff_err)
        })
    }

    fn load_commit_worktree_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::load_commit_worktree_file_diffs(&context, &oid, &changes)
                .map_err(map_diff_err)
        })
    }

    fn load_submodule_conflict_diff(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<Option<FileDiff>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::load_submodule_conflict_diff(&context, &path).map_err(map_diff_err)
        })
    }

    fn load_conflict_stages(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<ConflictStages, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::load_conflict_stages(&context, &path).map_err(map_diff_err)
        })
    }

    fn load_repo_file_content(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoFilePreview, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::load_repo_file_content(&context, &path).map_err(map_diff_err)
        })
    }

    fn load_blob_bytes(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        max_bytes: u64,
    ) -> BoxFuture<'_, Result<std::sync::Arc<Vec<u8>>, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::load_blob_bytes(&context.git_dir, oid, max_bytes)
                .map_err(BackendError::Io)
        })
    }

    fn list_repository_files(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Vec<PathBuf>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::list_repository_files(&cli, &context).map_err(map_cli_err)
        })
    }

    fn head_commit_message(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::head_commit_message(&cli, &context).map_err(map_cli_err)
        })
    }

    fn load_commit_template(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            githunk_git_core::load_commit_template(&cli, &context).map_err(map_cli_err)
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
            if let Some(hex) = githunk_git_core::operations::resolve_head_hex(&context) {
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
            if let Some(hex) = githunk_git_core::operations::resolve_ref_hex(&context, trimmed) {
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
            githunk_git_core::tag_annotation(&cli, &context, &tag).map_err(map_cli_err)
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
            githunk_git_core::merge_base_oid(&context, &cli, &left, &right)
                .map_err(map_activity_err)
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
            githunk_git_core::is_ancestor_oid(&context, &cli, ancestor, descendant)
                .map_err(map_activity_err)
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
            githunk_git_core::load_range_author_summary(
                &context,
                &cli,
                base_oid,
                target_oid,
                use_mailmap,
            )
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
            githunk_git_core::scan_repo_line_stats_for_oids(&context, &cli, &oids)
                .map_err(map_activity_err)
        })
    }

    fn repo_has_remotes(&self, context: RepoContext) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(githunk_git_core::repo_has_remotes(&context))
        })
    }

    fn repo_has_fetchable_submodules(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(githunk_git_core::repo_has_fetchable_submodules(&context))
        })
    }

    fn repo_uses_git_lfs(&self, context: RepoContext) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(githunk_git_core::repo_uses_git_lfs(&context.work_dir))
        })
    }

    fn is_git_lfs_available(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(githunk_git_core::is_git_lfs_available(
                &cli,
                &context.work_dir,
            ))
        })
    }

    fn evict_repo_cache(&self, work_dir: &Path, common_dir: Option<&Path>) {
        githunk_git_core::evict_cached_repo(work_dir, common_dir);
        self.refresh_slots.lock().remove(work_dir);
        if let Some(common_dir) = common_dir {
            MutationGate::global().evict(common_dir);
        }
    }
}
