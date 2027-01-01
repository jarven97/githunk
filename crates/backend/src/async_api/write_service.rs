use std::path::PathBuf;
use std::time::Duration;

use githunk_core::{
    BatchPullOutcome, BatchPullStrategy, PullMode, RepoBadgeStatus, RepoContext,
    SubmoduleConflictResolution,
};
use githunk_executor::CancellationToken;

use crate::BackendError;

use super::*;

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

    fn write_worktree_file(
        &self,
        context: RepoContext,
        path: PathBuf,
        content: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, path, content);
        unsupported_fut("write_worktree_file")
    }

    fn write_worktree_file_bytes(
        &self,
        context: RepoContext,
        path: PathBuf,
        bytes: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        match String::from_utf8(bytes) {
            Ok(content) => self.write_worktree_file(context, path, content),
            Err(_) => unsupported_fut("write_worktree_file_bytes"),
        }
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

    fn push_tag_force(
        &self,
        context: RepoContext,
        remote: String,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (context, remote, tag);
        unsupported_fut("push_tag_force")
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

    /// Returns a cloned write service that injects `ephemeral_auth` into
    /// eligible HTTPS Git transport subprocesses for a single operation.
    fn with_ephemeral_http_auth(
        &self,
        ephemeral_auth: Option<githunk_core::EphemeralHttpAuth>,
    ) -> Option<std::rc::Rc<dyn AsyncRepoWriteService>> {
        let _ = ephemeral_auth;
        None
    }
}

/// Default no-op [`AsyncRepoWriteService`] returning `Unsupported` for all methods.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopRepoWriteService;

impl AsyncRepoWriteService for NoopRepoWriteService {}
