use githunk_backend::{AsyncRepoWriteService, BackendError, BoxFuture};
use githunk_core::{
    BatchPullOutcome, BatchPullStrategy, PullMode, RepoBadgeStatus, RepoContext,
    SubmoduleConflictResolution,
};
use githunk_executor::CancellationToken;
use githunk_remote_proto::RpcRequest;
use githunk_remote_proto::convert::pull_mode_to_wire;
use std::path::PathBuf;
use std::time::Duration;

use super::*;

impl<C: AsyncRpcCaller> AsyncRepoWriteService for RpcAsyncGitService<C> {
    fn stage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StageFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
        })
    }

    fn stage_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StageDirectory {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_dir: githunk_util::path::to_posix_path_string(&dir),
        })
    }

    fn stage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StageAll {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn stage_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StagePatch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            patch,
        })
    }

    fn unstage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::UnstageFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
        })
    }

    fn unstage_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::UnstageDirectory {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_dir: githunk_util::path::to_posix_path_string(&dir),
        })
    }

    fn unstage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::UnstageAll {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn unstage_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::UnstagePatch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            patch,
        })
    }

    fn discard_file_changes(
        &self,
        context: RepoContext,
        path: PathBuf,
        _is_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DiscardFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
        })
    }

    fn discard_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DiscardAll {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn discard_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DiscardPatch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            patch,
        })
    }

    fn discard_submodule_changes(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DiscardSubmoduleChanges {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
        })
    }

    fn delete_worktree_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DeleteWorktreeFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
        })
    }

    fn write_worktree_file(
        &self,
        context: RepoContext,
        path: PathBuf,
        content: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::WriteWorktreeFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
            content,
        })
    }

    fn write_resolved_file(
        &self,
        context: RepoContext,
        path: PathBuf,
        content: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::WriteResolvedFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
            content,
        })
    }

    fn resolve_submodule_conflict(
        &self,
        context: RepoContext,
        path: PathBuf,
        resolution: SubmoduleConflictResolution,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        match encode_rpc_payload(&resolution) {
            Ok(resolution_bytes) => self.call_unit(RpcRequest::ResolveSubmoduleConflict {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                relative_path: githunk_util::path::to_posix_path_string(&path),
                resolution_bytes,
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn ignore_pattern(
        &self,
        context: RepoContext,
        pattern: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::IgnorePattern {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            pattern,
        })
    }

    fn commit(
        &self,
        context: RepoContext,
        message: String,
        no_verify: bool,
        amend: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        if no_verify || amend {
            self.call_unit(RpcRequest::CommitWithOptions {
                repo_path,
                message,
                no_verify,
                amend,
            })
        } else {
            self.call_unit(RpcRequest::Commit { repo_path, message })
        }
    }

    fn commit_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
        message: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CommitSubmodule {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
            message,
        })
    }

    fn checkout_branch(
        &self,
        context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CheckoutRef {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            ref_name: branch,
        })
    }

    fn checkout_remote_branch(
        &self,
        context: RepoContext,
        remote_branch: String,
        local_branch: String,
        create_tracking: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CheckoutRemoteBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote_branch,
            local_branch,
            create_tracking,
        })
    }

    fn checkout_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CheckoutRef {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            ref_name: oid,
        })
    }

    fn restore_file_from_revision(
        &self,
        context: RepoContext,
        revision: String,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RestoreFileFromRevision {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            revision,
            relative_path: githunk_util::path::to_posix_path_string(&path),
        })
    }

    fn checkout_tag(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CheckoutTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            tag,
        })
    }

    fn create_branch(
        &self,
        context: RepoContext,
        name: String,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CreateBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
            start_point: (!oid.trim().is_empty()).then_some(oid),
            checkout: false,
        })
    }

    fn delete_branch(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DeleteBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
        })
    }

    fn delete_remote_branch(
        &self,
        context: RepoContext,
        remote: String,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DeleteRemoteBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            branch,
        })
    }

    fn rename_branch(
        &self,
        context: RepoContext,
        from: String,
        to: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RenameBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            from,
            to,
        })
    }

    fn set_upstream(
        &self,
        context: RepoContext,
        tracking: String,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::SetUpstream {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            tracking,
            branch,
        })
    }

    fn reset_branch_to_remote(
        &self,
        context: RepoContext,
        remote_branch: String,
        local_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ResetBranchToRemote {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote_branch,
            local_branch,
        })
    }

    fn create_tag(
        &self,
        context: RepoContext,
        name: String,
        oid: String,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CreateTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
            target: (!oid.trim().is_empty()).then_some(oid),
            message,
        })
    }

    fn annotate_tag(
        &self,
        context: RepoContext,
        tag: String,
        message: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AnnotateTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            tag,
            message,
        })
    }

    fn delete_tag(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DeleteTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name: tag,
        })
    }

    fn delete_remote_tag(
        &self,
        context: RepoContext,
        remote: String,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DeleteRemoteTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            tag,
        })
    }

    fn push_tag(
        &self,
        context: RepoContext,
        remote: String,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PushTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            tag,
        })
    }

    fn push_tag_force(
        &self,
        context: RepoContext,
        remote: String,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PushTagForce {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            tag,
        })
    }

    fn stash_push(
        &self,
        context: RepoContext,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashPush {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            message,
        })
    }

    fn stash_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
        })
    }

    fn stash_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
        message: Option<String>,
        include_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashDirectory {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_dir: githunk_util::path::to_posix_path_string(&dir),
            message,
            include_untracked,
        })
    }

    fn stash_pop(
        &self,
        context: RepoContext,
        reference: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashPop {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            reference,
        })
    }

    fn stash_apply(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashApply {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            reference,
        })
    }

    fn stash_drop(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashDrop {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            reference,
        })
    }

    fn fetch_all(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::Fetch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn fetch_all_background(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::FetchBackground {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            timeout_secs: None,
        })
    }

    fn fetch_all_background_with_timeout(
        &self,
        context: RepoContext,
        timeout: Duration,
        _cancel: Option<CancellationToken>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::FetchBackground {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            timeout_secs: Some(timeout.as_secs().max(1)),
        })
    }

    fn fetch_remote(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::FetchRemote {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
        })
    }

    fn pull(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::Pull {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn pull_with_mode(
        &self,
        context: RepoContext,
        mode: PullMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PullWithMode {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            mode: pull_mode_to_wire(mode),
        })
    }

    fn pull_branch(
        &self,
        context: RepoContext,
        remote: String,
        remote_branch: String,
        local_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PullBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            remote_branch,
            local_branch,
        })
    }

    fn pull_from_remote_branch_and_track(
        &self,
        context: RepoContext,
        mode: PullMode,
        remote: String,
        remote_branch: String,
        local_branch: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PullFromRemoteBranchAndTrack {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            mode: pull_mode_to_wire(mode),
            remote,
            remote_branch,
            local_branch,
        })
    }

    fn batch_pull_repository(
        &self,
        path: PathBuf,
        strategy: BatchPullStrategy,
    ) -> BoxFuture<'_, Result<(BatchPullOutcome, RepoBadgeStatus), BackendError>> {
        match encode_rpc_payload(&strategy) {
            Ok(strategy_bytes) => self.call_write_bytes(
                RpcRequest::BatchPullRepository {
                    path: path.to_string_lossy().into_owned(),
                    strategy_bytes,
                },
                "BatchPullOutcome",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn push(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::Push {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn push_force(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PushForce {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn push_branch(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PushBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            local_branch,
            remote_branch,
            force: false,
        })
    }

    fn push_branch_force(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PushBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            local_branch,
            remote_branch,
            force: true,
        })
    }

    fn push_to_remote_branch_and_track(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PushToRemoteBranchAndTrack {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            local_branch,
            remote_branch,
        })
    }

    fn add_remote(
        &self,
        context: RepoContext,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AddRemote {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
            fetch_url,
            push_url,
        })
    }

    fn edit_remote(
        &self,
        context: RepoContext,
        current_name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::EditRemote {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            current_name,
            new_name,
            fetch_url,
            push_url,
        })
    }

    fn remove_remote(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RemoveRemote {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
        })
    }

    fn add_worktree(
        &self,
        context: RepoContext,
        path: PathBuf,
        branch: Option<String>,
        start: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AddWorktree {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            worktree_path: path.to_string_lossy().into_owned(),
            branch,
            start,
        })
    }

    fn remove_worktree(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RemoveWorktree {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            worktree_path: path.to_string_lossy().into_owned(),
            force: false,
        })
    }

    fn remove_worktree_force(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RemoveWorktree {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            worktree_path: path.to_string_lossy().into_owned(),
            force: true,
        })
    }

    fn add_submodule(
        &self,
        context: RepoContext,
        url: String,
        path: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AddSubmodule {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            url,
            path: path.map(|p| githunk_util::path::to_posix_str(&p).into_owned()),
        })
    }

    fn init_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::InitSubmodule {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
        })
    }

    fn update_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::UpdateSubmodule {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
        })
    }

    fn remove_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RemoveSubmodule {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: githunk_util::path::to_posix_path_string(&path),
        })
    }
}
