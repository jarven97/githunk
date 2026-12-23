use githunk_backend::{AsyncRepoWriteService, BackendError, BoxFuture};
use githunk_core::{
    BatchPullOutcome, BatchPullStrategy, PullMode, RepoBadgeStatus, RepoContext,
    SubmoduleConflictResolution,
};
use githunk_executor::{CancellationToken, GitExecutorPool, MutationGate};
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::stage_directory(&cli, &context, &dir).map_err(map_cli_err),
        )
    }

    fn stage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::unstage_directory(&cli, &context, &dir).map_err(map_cli_err),
        )
    }

    fn unstage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::delete_worktree_file(&context, &path).map_err(map_cli_err),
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::push_tag(&cli, &context, &remote, &tag).map_err(map_cli_err),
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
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
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::stash_drop(&cli, &context, &reference).map_err(map_cli_err),
        )
    }

    fn fetch_all(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::fetch_all(&cli, &context).map_err(map_cli_err),
        )
    }

    fn fetch_all_background(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::BackgroundFetch, move || {
            githunk_git_core::fetch_all_background(&cli, &context).map_err(map_cli_err)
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
            githunk_git_core::fetch_all_background_with_timeout(
                &cli,
                &context,
                timeout,
                cancel.as_ref(),
            )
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
            move || githunk_git_core::fetch_remote(&cli, &context, &name).map_err(map_cli_err),
        )
    }

    fn pull(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::pull(&cli, &context).map_err(map_cli_err),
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
            move || githunk_git_core::pull_with_mode(&cli, &context, mode).map_err(map_cli_err),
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
                githunk_git_core::pull_branch(
                    &cli,
                    &context,
                    &remote,
                    &remote_branch,
                    &local_branch,
                )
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
                githunk_git_core::pull_from_remote_branch_and_track(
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
            use githunk_git_core::context::RepoContextExt as _;
            if let Ok(ctx) = RepoContext::open(&path) {
                Ok(MutationGate::global().with_write(&ctx.common_dir, || {
                    githunk_git_core::batch_pull_repository(&cli, &path, strategy)
                }))
            } else {
                Ok(githunk_git_core::batch_pull_repository(
                    &cli, &path, strategy,
                ))
            }
        })
    }

    fn push(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::push(&cli, &context).map_err(map_cli_err),
        )
    }

    fn push_force(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::push_force(&cli, &context).map_err(map_cli_err),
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
                githunk_git_core::push_branch(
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
                githunk_git_core::push_branch_force(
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
                githunk_git_core::push_to_remote_branch_and_track(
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
                githunk_git_core::add_remote(&cli, &context, &name, &fetch_url, push_url.as_deref())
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
                githunk_git_core::edit_remote(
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
            move || githunk_git_core::remove_remote(&cli, &context, &name).map_err(map_cli_err),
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
                githunk_git_core::add_worktree(&cli, &context, &path, branch.as_deref(), &start)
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
            move || githunk_git_core::remove_worktree(&cli, &context, &path).map_err(map_cli_err),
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
            move || {
                githunk_git_core::remove_worktree_force(&cli, &context, &path).map_err(map_cli_err)
            },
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
                githunk_git_core::add_submodule(&cli, &context, &url, path.as_deref())
                    .map_err(map_cli_err)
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
            move || githunk_git_core::init_submodule(&cli, &context, &path).map_err(map_cli_err),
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
            move || githunk_git_core::update_submodule(&cli, &context, &path).map_err(map_cli_err),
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
            move || githunk_git_core::remove_submodule(&cli, &context, &path).map_err(map_cli_err),
        )
    }
}
