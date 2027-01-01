use githunk_backend::{AsyncRepoWriteService, BackendError, BoxFuture};
use githunk_core::{
    BatchPullOutcome, BatchPullStrategy, PullMode, RepoBadgeStatus, RepoContext,
    SubmoduleConflictResolution,
};
use githunk_executor::{CancellationToken, GithunkExecutorPool};
use std::path::PathBuf;
use std::time::Duration;

use super::*;

impl AsyncRepoWriteService for LocalAsyncGitService {
    fn stage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::stage_file(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    fn stage_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::stage_directory(&cli, &context, &dir).map_err(map_cli_err),
        )
    }

    fn stage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::stage_all_changes(&cli, &context).map_err(map_cli_err),
        )
    }

    fn stage_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::stage_patch(&cli, &context, &patch).map_err(map_cli_err),
        )
    }

    fn unstage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::unstage_file(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    fn unstage_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::unstage_directory(&cli, &context, &dir).map_err(map_cli_err),
        )
    }

    fn unstage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::unstage_all_changes(&cli, &context).map_err(map_cli_err),
        )
    }

    fn unstage_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::unstage_patch(&cli, &context, &patch).map_err(map_cli_err),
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::discard_file_changes(&cli, &context, &path, is_untracked)
                    .map_err(map_cli_err)
            },
        )
    }

    fn discard_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::discard_all_changes(&cli, &context).map_err(map_cli_err),
        )
    }

    fn discard_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::discard_patch(&cli, &context, &patch).map_err(map_cli_err),
        )
    }

    fn discard_submodule_changes(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::discard_submodule_changes(&cli, &context, &path)
                    .map_err(map_cli_err)
            },
        )
    }

    fn delete_worktree_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::delete_worktree_file(&context, &path).map_err(map_cli_err),
        )
    }

    fn write_worktree_file(
        &self,
        context: RepoContext,
        path: PathBuf,
        content: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::write_worktree_file(&context, &path, &content)
                    .map_err(map_cli_err)
            },
        )
    }

    fn write_worktree_file_bytes(
        &self,
        context: RepoContext,
        path: PathBuf,
        bytes: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::write_worktree_file_bytes(&context, &path, &bytes)
                    .map_err(map_cli_err)
            },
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::write_resolved_file(&cli, &context, &path, &content)
                    .map_err(map_cli_err)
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::resolve_submodule_conflict(&cli, &context, &path, resolution)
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::ignore_pattern(&context, &pattern).map_err(map_cli_err),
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::commit(&cli, &context, &message, no_verify, amend)
                    .map_err(map_cli_err)
            },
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::commit_submodule(&cli, &context, &path, &message)
                    .map_err(map_cli_err)
            },
        )
    }

    fn checkout_branch(
        &self,
        context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::checkout_branch(&cli, &context, &branch).map_err(map_cli_err),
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::checkout_remote_branch(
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::checkout_commit(&cli, &context, &oid).map_err(map_cli_err),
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                let rev = revision.trim();
                if rev.is_empty() || rev.starts_with('-') || rev.contains(['\0', '\n', '\r']) {
                    return Err(BackendError::InvalidInput(format!(
                        "invalid revision: {revision}"
                    )));
                }
                githunk_git_core::resolve_worktree_path(&context.work_dir, &path)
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::checkout_tag(&cli, &context, &tag).map_err(map_cli_err),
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::create_branch(&cli, &context, &name, &oid).map_err(map_cli_err)
            },
        )
    }

    fn delete_branch(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::delete_branch(&cli, &context, &name).map_err(map_cli_err),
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::delete_remote_branch(&cli, &context, &remote, &branch)
                    .map_err(map_cli_err)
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::rename_branch(&cli, &context, &from, &to).map_err(map_cli_err)
            },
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::set_upstream(&cli, &context, &tracking, &branch)
                    .map_err(map_cli_err)
            },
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::reset_branch_to_remote(
                    &cli,
                    &context,
                    &remote_branch,
                    &local_branch,
                )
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::create_tag(&cli, &context, &name, &oid, message.as_deref())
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::annotate_tag(&cli, &context, &tag, &message).map_err(map_cli_err)
            },
        )
    }

    fn delete_tag(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::delete_tag(&cli, &context, &tag).map_err(map_cli_err),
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::delete_remote_tag(&cli, &context, &remote, &tag)
                    .map_err(map_cli_err)
            },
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::push_tag(&cli, &context, &remote, &tag).map_err(map_cli_err),
        )
    }

    fn push_tag_force(
        &self,
        context: RepoContext,
        remote: String,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::push_tag_force(&cli, &context, &remote, &tag).map_err(map_cli_err)
            },
        )
    }

    fn stash_push(
        &self,
        context: RepoContext,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::stash_push(&cli, &context, message.as_deref())
                    .map_err(map_cli_err)
            },
        )
    }

    fn stash_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::stash_file(&cli, &context, &path).map_err(map_cli_err),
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::stash_directory(
                    &cli,
                    &context,
                    &dir,
                    message.as_deref(),
                    include_untracked,
                )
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
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::stash_pop(&cli, &context, reference.as_deref())
                    .map_err(map_cli_err)
            },
        )
    }

    fn stash_apply(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::stash_apply(&cli, &context, &reference).map_err(map_cli_err),
        )
    }

    fn stash_drop(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::stash_drop(&cli, &context, &reference).map_err(map_cli_err),
        )
    }

    fn fetch_all(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.fetch_all_impl(context)
    }

    fn fetch_all_background(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.fetch_all_background_impl(context)
    }

    fn fetch_all_background_with_timeout(
        &self,
        context: RepoContext,
        timeout: Duration,
        cancel: Option<CancellationToken>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.fetch_all_background_with_timeout_impl(context, timeout, cancel)
    }

    fn fetch_remote(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.fetch_remote_impl(context, name)
    }

    fn pull(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.pull_impl(context)
    }

    fn pull_with_mode(
        &self,
        context: RepoContext,
        mode: PullMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.pull_with_mode_impl(context, mode)
    }

    fn pull_branch(
        &self,
        context: RepoContext,
        remote: String,
        remote_branch: String,
        local_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.pull_branch_impl(context, remote, remote_branch, local_branch)
    }

    fn pull_from_remote_branch_and_track(
        &self,
        context: RepoContext,
        mode: PullMode,
        remote: String,
        remote_branch: String,
        local_branch: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.pull_from_remote_branch_and_track_impl(
            context,
            mode,
            remote,
            remote_branch,
            local_branch,
        )
    }

    fn batch_pull_repository(
        &self,
        path: PathBuf,
        strategy: BatchPullStrategy,
    ) -> BoxFuture<'_, Result<(BatchPullOutcome, RepoBadgeStatus), BackendError>> {
        self.batch_pull_repository_impl(path, strategy)
    }

    fn push(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.push_impl(context)
    }

    fn push_force(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.push_force_impl(context)
    }

    fn push_branch(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.push_branch_impl(context, remote, local_branch, remote_branch)
    }

    fn push_branch_force(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.push_branch_force_impl(context, remote, local_branch, remote_branch)
    }

    fn push_to_remote_branch_and_track(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.push_to_remote_branch_and_track_impl(context, remote, local_branch, remote_branch)
    }

    fn add_remote(
        &self,
        context: RepoContext,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.add_remote_impl(context, name, fetch_url, push_url)
    }

    fn edit_remote(
        &self,
        context: RepoContext,
        current_name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.edit_remote_impl(context, current_name, new_name, fetch_url, push_url)
    }

    fn remove_remote(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.remove_remote_impl(context, name)
    }

    fn add_worktree(
        &self,
        context: RepoContext,
        path: PathBuf,
        branch: Option<String>,
        start: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.add_worktree_impl(context, path, branch, start)
    }

    fn remove_worktree(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.remove_worktree_impl(context, path)
    }

    fn remove_worktree_force(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.remove_worktree_force_impl(context, path)
    }

    fn add_submodule(
        &self,
        context: RepoContext,
        url: String,
        path: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.add_submodule_impl(context, url, path)
    }

    fn init_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.init_submodule_impl(context, path)
    }

    fn update_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.update_submodule_impl(context, path)
    }

    fn remove_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.remove_submodule_impl(context, path)
    }

    fn with_ephemeral_http_auth(
        &self,
        ephemeral_auth: Option<githunk_core::EphemeralHttpAuth>,
    ) -> Option<std::rc::Rc<dyn AsyncRepoWriteService>> {
        Some(std::rc::Rc::new(self.with_ephemeral_auth(ephemeral_auth)))
    }
}
