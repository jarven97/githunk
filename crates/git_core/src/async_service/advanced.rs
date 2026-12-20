use githunk_backend::{AsyncRepoAdvancedService, BackendError, BoxFuture};
use githunk_core::{
    BisectMark, BisectStatus, FileBlame, FileHistoryEntry, RebasePlanItem, ReflogEntry,
    RepoContext, ResetMode, Rewrite,
};
use githunk_executor::GitExecutorPool;
use std::path::PathBuf;

use super::*;

impl AsyncRepoAdvancedService for LocalAsyncGitService {
    fn load_file_blame(
        &self,
        context: RepoContext,
        rev: Option<String>,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<FileBlame, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_file_blame(&context, &cli, rev.as_deref(), &path).map_err(map_cli_err)
        })
    }

    fn load_file_history(
        &self,
        context: RepoContext,
        path: PathBuf,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<FileHistoryEntry>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_file_history(&context, &cli, &path, limit).map_err(map_cli_err)
        })
    }

    fn load_line_history(
        &self,
        context: RepoContext,
        path: PathBuf,
        start_line: usize,
        end_line: usize,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<FileHistoryEntry>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_line_history(&context, &cli, &path, start_line, end_line, limit)
                .map_err(map_cli_err)
        })
    }

    fn load_reflog(
        &self,
        context: RepoContext,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<ReflogEntry>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_reflog(&context, &cli, limit).map_err(map_cli_err)
        })
    }

    fn merge_branch(
        &self,
        context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::merge_branch(&cli, &context, &branch).map_err(map_cli_err),
        )
    }

    fn abort_merge(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::abort_merge(&cli, &context).map_err(map_cli_err),
        )
    }

    fn continue_merge(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::continue_merge(&cli, &context).map_err(map_cli_err),
        )
    }

    fn cherry_pick_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::cherry_pick_commit(&cli, &context, &oid).map_err(map_cli_err),
        )
    }

    fn abort_cherry_pick(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::abort_cherry_pick(&cli, &context).map_err(map_cli_err),
        )
    }

    fn continue_cherry_pick(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::continue_cherry_pick(&cli, &context).map_err(map_cli_err),
        )
    }

    fn revert_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::revert_commit(&cli, &context, &oid).map_err(map_cli_err),
        )
    }

    fn abort_revert(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::abort_revert(&cli, &context).map_err(map_cli_err),
        )
    }

    fn continue_revert(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::continue_revert(&cli, &context).map_err(map_cli_err),
        )
    }

    fn reset_commit(
        &self,
        context: RepoContext,
        oid: String,
        mode: ResetMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::reset_commit(&cli, &context, &oid, mode).map_err(map_cli_err),
        )
    }

    fn apply_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::apply_patch(&cli, &context, &patch).map_err(map_cli_err),
        )
    }

    fn rewrite(
        &self,
        context: RepoContext,
        oid: String,
        operation: Rewrite,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::rewrite(&cli, &context, &oid, operation, message.as_deref())
                    .map_err(map_rewrite_err)
            },
        )
    }

    fn rebase_onto(
        &self,
        context: RepoContext,
        target: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::rebase_onto(&cli, &context, &target).map_err(map_cli_err),
        )
    }

    fn load_rebase_plan(
        &self,
        context: RepoContext,
        base_oid: String,
    ) -> BoxFuture<'_, Result<Vec<RebasePlanItem>, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            crate::load_rebase_plan(&cli, &context, &base_oid).map_err(map_rewrite_err)
        })
    }

    fn execute_interactive_rebase(
        &self,
        context: RepoContext,
        base_oid: Option<String>,
        plan: Vec<RebasePlanItem>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || {
                crate::execute_interactive_rebase(&cli, &context, base_oid.as_deref(), &plan)
                    .map_err(map_rewrite_err)
            },
        )
    }

    fn abort_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::abort_rebase(&cli, &context).map_err(map_cli_err),
        )
    }

    fn continue_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::continue_rebase(&cli, &context).map_err(map_cli_err),
        )
    }

    fn skip_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::skip_rebase(&cli, &context).map_err(map_cli_err),
        )
    }

    fn bisect_status(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<BisectStatus, BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::DiffAndMetadata, move || {
            Ok(crate::bisect_status(&context, &cli))
        })
    }

    fn bisect_start(
        &self,
        context: RepoContext,
        bad_rev: String,
        good_rev: String,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::bisect_start(&cli, &context, &bad_rev, &good_rev).map_err(map_cli_err),
        )
    }

    fn bisect_mark(
        &self,
        context: RepoContext,
        mark: BisectMark,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::bisect_mark(&cli, &context, mark).map_err(map_cli_err),
        )
    }

    fn bisect_reset(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git_write(
            GitExecutorPool::Interactive,
            context.common_dir.clone(),
            move || crate::bisect_reset(&cli, &context).map_err(map_cli_err),
        )
    }

    fn clone_repository(
        &self,
        url: String,
        destination: PathBuf,
        options: githunk_core::CloneOptions,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::Interactive, move || {
            crate::clone_repository_with_options(&cli, &url, &destination, &options)
                .map_err(map_cli_err)
        })
    }

    fn init_repository(
        &self,
        path: PathBuf,
        initial_branch: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let cli = self.cli();
        self.spawn_git(GitExecutorPool::Interactive, move || {
            crate::init_repository(&cli, &path, initial_branch.as_deref()).map_err(map_cli_err)
        })
    }
}
