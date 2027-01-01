use std::path::PathBuf;
use std::time::Duration;

use githunk_backend::{BackendError, BoxFuture};
use githunk_core::{BatchPullOutcome, BatchPullStrategy, PullMode, RepoBadgeStatus, RepoContext};
use githunk_executor::{CancellationToken, GithunkExecutorPool, MutationGate};

use super::*;

impl LocalAsyncGitService {
    pub(super) fn fetch_all_impl(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::fetch_all(&cli, &context).map_err(map_cli_err),
        )
    }

    pub(super) fn fetch_all_background_impl(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::BackgroundFetch,
            context.common_dir.clone(),
            move || githunk_git_core::fetch_all_background(&cli, &context).map_err(map_cli_err),
        )
    }

    pub(super) fn fetch_all_background_with_timeout_impl(
        &self,
        context: RepoContext,
        timeout: Duration,
        cancel: Option<CancellationToken>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::BackgroundFetch,
            context.common_dir.clone(),
            move || {
                githunk_git_core::fetch_all_background_with_timeout(
                    &cli,
                    &context,
                    timeout,
                    cancel.as_ref(),
                )
                .map_err(map_cli_err)
            },
        )
    }

    pub(super) fn fetch_remote_impl(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::fetch_remote(&cli, &context, &name).map_err(map_cli_err),
        )
    }

    pub(super) fn pull_impl(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::pull(&cli, &context).map_err(map_cli_err),
        )
    }

    pub(super) fn pull_with_mode_impl(
        &self,
        context: RepoContext,
        mode: PullMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::pull_with_mode(&cli, &context, mode).map_err(map_cli_err),
        )
    }

    pub(super) fn pull_branch_impl(
        &self,
        context: RepoContext,
        remote: String,
        remote_branch: String,
        local_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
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

    pub(super) fn pull_from_remote_branch_and_track_impl(
        &self,
        context: RepoContext,
        mode: PullMode,
        remote: String,
        remote_branch: String,
        local_branch: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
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

    pub(super) fn batch_pull_repository_impl(
        &self,
        path: PathBuf,
        strategy: BatchPullStrategy,
    ) -> BoxFuture<'_, Result<(BatchPullOutcome, RepoBadgeStatus), BackendError>> {
        let cli = self.cli();
        self.spawn_git(GithunkExecutorPool::BackgroundFetch, move || {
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

    pub(super) fn push_impl(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::push(&cli, &context).map_err(map_cli_err),
        )
    }

    pub(super) fn push_force_impl(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::push_force(&cli, &context).map_err(map_cli_err),
        )
    }

    pub(super) fn push_branch_impl(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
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

    pub(super) fn push_branch_force_impl(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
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

    pub(super) fn push_to_remote_branch_and_track_impl(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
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

    pub(super) fn add_remote_impl(
        &self,
        context: RepoContext,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::add_remote(&cli, &context, &name, &fetch_url, push_url.as_deref())
                    .map_err(map_cli_err)
            },
        )
    }

    pub(super) fn edit_remote_impl(
        &self,
        context: RepoContext,
        current_name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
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

    pub(super) fn remove_remote_impl(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::remove_remote(&cli, &context, &name).map_err(map_cli_err),
        )
    }

    pub(super) fn add_worktree_impl(
        &self,
        context: RepoContext,
        path: PathBuf,
        branch: Option<String>,
        start: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::add_worktree(&cli, &context, &path, branch.as_deref(), &start)
                    .map_err(map_cli_err)
            },
        )
    }

    pub(super) fn remove_worktree_impl(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::remove_worktree(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    pub(super) fn remove_worktree_force_impl(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::remove_worktree_force(&cli, &context, &path).map_err(map_cli_err)
            },
        )
    }

    pub(super) fn add_submodule_impl(
        &self,
        context: RepoContext,
        url: String,
        path: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                githunk_git_core::add_submodule(&cli, &context, &url, path.as_deref())
                    .map_err(map_cli_err)
            },
        )
    }

    pub(super) fn init_submodule_impl(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::init_submodule(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    pub(super) fn update_submodule_impl(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::update_submodule(&cli, &context, &path).map_err(map_cli_err),
        )
    }

    pub(super) fn remove_submodule_impl(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GithunkExecutorPool::Interactive,
            context.common_dir.clone(),
            move || githunk_git_core::remove_submodule(&cli, &context, &path).map_err(map_cli_err),
        )
    }
}
