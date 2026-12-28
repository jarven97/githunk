use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::{
    CommitHistory, FileChange, FileDiff, HistoryVisibility, LocalRefsSnapshot,
    RemoteAndTagRefsSnapshot, RepoBadgeStatus, RepoContext, RepoOrigin, RepoSnapshot, RepoSummary,
    ResetMode, ResolvedRepoTarget, SnapshotRefreshTimings, oid_hex,
};

use githunk_backend::snapshot_builder::{
    build_commit_history, build_file_diff, build_remote_snapshot, build_repo_badge_status,
    parse_oid_hex_str, split_refs,
};
use githunk_backend::{
    AsyncRepoAdvancedService, AsyncRepoReadService, AsyncRepoWriteService, BackendError, BoxFuture,
    GitBackendCapabilities, NoopRepoWatchService, RepoBackend, RepoServiceBundle,
};

use crate::DemoRepoBackend;

/// In-memory asynchronous Git service backed by [`DemoRepoBackend`].
///
/// Works identically on both native targets (tests/desktop) and `wasm32-unknown-unknown`
/// so `AppShell` can run the interactive playground without any server connection.
#[derive(Clone)]
pub struct DemoAsyncGitService {
    backend: Arc<DemoRepoBackend>,
    capabilities: GitBackendCapabilities,
}

impl Default for DemoAsyncGitService {
    fn default() -> Self {
        Self::new()
    }
}

impl DemoAsyncGitService {
    pub fn new() -> Self {
        Self::from_backend(Arc::new(DemoRepoBackend::new()))
    }

    pub fn from_backend(backend: Arc<DemoRepoBackend>) -> Self {
        Self {
            backend,
            capabilities: GitBackendCapabilities::demo(),
        }
    }

    pub fn context(&self) -> RepoContext {
        self.backend.context().clone()
    }

    pub fn into_bundle(self: Rc<Self>) -> Rc<RepoServiceBundle> {
        Rc::new(RepoServiceBundle {
            origin: RepoOrigin::Demo,
            capabilities: self.capabilities,
            read: Rc::clone(&self) as Rc<dyn AsyncRepoReadService>,
            write: Rc::clone(&self) as Rc<dyn AsyncRepoWriteService>,
            advanced: self as Rc<dyn AsyncRepoAdvancedService>,
            watch: Rc::new(NoopRepoWatchService),
        })
    }

    fn build_full_snapshot_for(
        &self,
        path: &Path,
        parent_stack: Option<Vec<PathBuf>>,
    ) -> Result<RepoSnapshot, BackendError> {
        let context = self.backend.context_for(path, parent_stack)?;
        let head_hex = self.backend.head_hex_for(&context.work_dir)?;
        let refs = self.backend.list_refs_for(&context.work_dir)?;
        let stashes = self.backend.list_stashes_for(&context.work_dir)?;
        let worktrees = self.backend.list_worktrees_for(&context.work_dir)?;
        let submodules = self.backend.list_submodules_for(&context.work_dir)?;
        let changes = self.backend.list_changes_for(&context.work_dir)?;
        Ok(build_remote_snapshot(
            context, head_hex, refs, stashes, worktrees, submodules, changes,
        ))
    }
}

impl AsyncRepoReadService for DemoAsyncGitService {
    fn try_resolve_repository_target_sync(
        &self,
        path: &Path,
    ) -> Option<Result<ResolvedRepoTarget, BackendError>> {
        Some(self.backend.resolve_target(path))
    }

    fn discover_repos(&self) -> BoxFuture<'_, Result<Vec<RepoSummary>, BackendError>> {
        let ctx = self.backend.context().clone();
        let name = ctx
            .work_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "githunk-playground".to_owned());
        let branch = self
            .backend
            .list_refs_for(&ctx.work_dir)
            .ok()
            .and_then(|refs| refs.into_iter().find(|r| r.is_head).map(|r| r.name));
        Box::pin(async move {
            Ok(vec![RepoSummary {
                path: ctx.work_dir.to_string_lossy().into_owned(),
                name,
                head_branch: branch,
            }])
        })
    }

    fn resolve_repository_target(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<ResolvedRepoTarget, BackendError>> {
        let res = self.backend.resolve_target(&path);
        Box::pin(async move { res })
    }

    fn open_repo_context(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoContext, BackendError>> {
        let res = self.backend.context_for(&path, None);
        Box::pin(async move { res })
    }

    fn load_snapshot_head_only(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        let res = self.build_full_snapshot_for(&path, None);
        Box::pin(async move { res })
    }

    fn load_local_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<LocalRefsSnapshot, BackendError>> {
        let res = self.backend.list_refs_for(&context.work_dir).map(|refs| {
            let split = split_refs(refs);
            LocalRefsSnapshot {
                branches: split.branches,
                branch_tips: split.branch_tips,
                branch_tip_times: Vec::new(),
                branch_upstreams: split.branch_upstreams,
            }
        });
        Box::pin(async move { res })
    }

    fn load_remote_and_tag_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<RemoteAndTagRefsSnapshot, BackendError>> {
        let res = self.backend.list_refs_for(&context.work_dir).map(|refs| {
            let split = split_refs(refs);
            RemoteAndTagRefsSnapshot {
                remote_branches: split.remote_branches,
                remote_branch_tips: split.remote_branch_tips,
                remote_branch_tip_times: Vec::new(),
                tags: split.tags,
                tag_tips: split.tag_tips,
            }
        });
        Box::pin(async move { res })
    }

    fn load_working_tree_snapshot(
        &self,
        snapshot: RepoSnapshot,
        _scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        let res = self.build_full_snapshot_for(
            &snapshot.context.work_dir,
            Some(snapshot.context.parent_stack),
        );
        Box::pin(async move { res })
    }

    fn load_snapshot_with_parents(
        &self,
        path: PathBuf,
        parent_stack: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        let res = self
            .build_full_snapshot_for(&path, Some(parent_stack))
            .map(|snapshot| {
                (
                    snapshot,
                    SnapshotRefreshTimings {
                        full_reload: true,
                        ..SnapshotRefreshTimings::default()
                    },
                )
            });
        Box::pin(async move { res })
    }

    fn refresh_snapshot_scoped(
        &self,
        previous: RepoSnapshot,
        _scope: githunk_core::WatchScope,
        _scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        let res = self
            .build_full_snapshot_for(
                &previous.context.work_dir,
                Some(previous.context.parent_stack),
            )
            .map(|snapshot| {
                (
                    snapshot,
                    SnapshotRefreshTimings {
                        full_reload: true,
                        ..SnapshotRefreshTimings::default()
                    },
                )
            });
        Box::pin(async move { res })
    }

    fn inspect_repo_badge_status(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoBadgeStatus, BackendError>> {
        let res = (|| -> Result<RepoBadgeStatus, BackendError> {
            let ctx = self.backend.context_for(&path, None)?;
            let head_hex = self.backend.head_hex_for(&ctx.work_dir)?;
            let refs = self.backend.list_refs_for(&ctx.work_dir)?;
            let changes = self.backend.list_changes_for(&ctx.work_dir)?;
            Ok(build_repo_badge_status(
                &ctx,
                head_hex.as_deref(),
                &refs,
                &changes,
            ))
        })();
        Box::pin(async move { res })
    }

    fn load_history_first_page_fast(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        _visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let res = (|| -> Result<CommitHistory, BackendError> {
            let summaries = self.backend.list_commits_for(&context.work_dir, limit)?;
            let refs = self.backend.list_refs_for(&context.work_dir)?;
            Ok(build_commit_history(Some(head), summaries, &refs, limit))
        })();
        Box::pin(async move { res })
    }

    fn load_history_page_with_visibility(
        &self,
        context: RepoContext,
        limit: usize,
        _visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let res = (|| -> Result<CommitHistory, BackendError> {
            let head = self
                .backend
                .head_hex_for(&context.work_dir)?
                .as_deref()
                .and_then(parse_oid_hex_str);
            let summaries = self.backend.list_commits_for(&context.work_dir, limit)?;
            let refs = self.backend.list_refs_for(&context.work_dir)?;
            Ok(build_commit_history(head, summaries, &refs, limit))
        })();
        Box::pin(async move { res })
    }

    fn load_history_with_visibility(
        &self,
        context: RepoContext,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        self.load_history_page_with_visibility(
            context,
            githunk_core::HISTORY_INITIAL_WINDOW,
            visibility,
        )
    }

    fn load_history_at_head_with_visibility(
        &self,
        context: RepoContext,
        head: [u8; 20],
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        self.load_history_first_page_fast(
            context,
            head,
            githunk_core::HISTORY_INITIAL_WINDOW,
            visibility,
        )
    }

    fn load_history_page_at_head(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        self.load_history_first_page_fast(context, head, limit, visibility)
    }

    fn load_commit_files(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let res = self
            .backend
            .commit_changes_for(&context.work_dir, &oid_hex(&oid));
        Box::pin(async move { res })
    }

    fn load_worktree_file_diffs(
        &self,
        context: RepoContext,
        changes: Vec<FileChange>,
        staged: bool,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        let res = (|| -> Result<Vec<FileDiff>, BackendError> {
            let mut diffs = Vec::with_capacity(changes.len());
            for change in changes {
                let data = self
                    .backend
                    .file_diff_for(&context.work_dir, &change.path, staged)?;
                diffs.push(build_file_diff(data));
            }
            Ok(diffs)
        })();
        Box::pin(async move { res })
    }

    fn load_commit_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        let res = (|| -> Result<Vec<FileDiff>, BackendError> {
            let oid_str = oid_hex(&oid);
            let mut diffs = Vec::with_capacity(changes.len());
            for change in changes {
                let data = self.backend.commit_file_diff_for(
                    &context.work_dir,
                    &oid_str,
                    &change.path,
                )?;
                diffs.push(build_file_diff(data));
            }
            Ok(diffs)
        })();
        Box::pin(async move { res })
    }

    fn resolve_head_hex(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let res = self.backend.head_hex_for(&context.work_dir);
        Box::pin(async move { res })
    }
}

impl AsyncRepoWriteService for DemoAsyncGitService {
    fn stage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.stage_file_for(&context.work_dir, &path);
        Box::pin(async move { res })
    }

    fn stage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = (|| -> Result<(), BackendError> {
            for change in self.backend.list_changes_for(&context.work_dir)? {
                if change.unstaged.is_some() {
                    self.backend.stage_file_for(&context.work_dir, &change.path)?;
                }
            }
            Ok(())
        })();
        Box::pin(async move { res })
    }

    fn unstage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.unstage_file_for(&context.work_dir, &path);
        Box::pin(async move { res })
    }

    fn unstage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = (|| -> Result<(), BackendError> {
            for change in self.backend.list_changes_for(&context.work_dir)? {
                if change.staged.is_some() {
                    self.backend
                        .unstage_file_for(&context.work_dir, &change.path)?;
                }
            }
            Ok(())
        })();
        Box::pin(async move { res })
    }

    fn discard_file_changes(
        &self,
        context: RepoContext,
        path: PathBuf,
        _is_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.discard_file_for(&context.work_dir, &path);
        Box::pin(async move { res })
    }

    fn discard_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = (|| -> Result<(), BackendError> {
            for change in self.backend.list_changes_for(&context.work_dir)? {
                if change.unstaged.is_some() {
                    self.backend
                        .discard_file_for(&context.work_dir, &change.path)?;
                }
            }
            Ok(())
        })();
        Box::pin(async move { res })
    }

    fn commit(
        &self,
        context: RepoContext,
        message: String,
        _no_verify: bool,
        _amend: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.commit_for(&context.work_dir, &message);
        Box::pin(async move { res })
    }

    fn checkout_branch(
        &self,
        context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.checkout_ref_for(&context.work_dir, &branch);
        Box::pin(async move { res })
    }

    fn checkout_remote_branch(
        &self,
        context: RepoContext,
        remote_branch: String,
        local_branch: String,
        create_tracking: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.checkout_remote_branch_for(
            &context.work_dir,
            &remote_branch,
            &local_branch,
            create_tracking,
        );
        Box::pin(async move { res })
    }

    fn reset_branch_to_remote(
        &self,
        context: RepoContext,
        remote_branch: String,
        local_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.reset_branch_to_remote_for(
            &context.work_dir,
            &remote_branch,
            &local_branch,
        );
        Box::pin(async move { res })
    }

    fn checkout_tag(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.checkout_ref_for(&context.work_dir, &tag);
        Box::pin(async move { res })
    }

    fn checkout_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.checkout_ref_for(&context.work_dir, &oid);
        Box::pin(async move { res })
    }

    fn create_branch(
        &self,
        context: RepoContext,
        name: String,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.create_branch_for(&context.work_dir, &name, &oid);
        Box::pin(async move { res })
    }
}

impl AsyncRepoAdvancedService for DemoAsyncGitService {
    fn reset_commit(
        &self,
        context: RepoContext,
        oid: String,
        mode: ResetMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self
            .backend
            .reset_commit_for(&context.work_dir, &oid, mode);
        Box::pin(async move { res })
    }
}
