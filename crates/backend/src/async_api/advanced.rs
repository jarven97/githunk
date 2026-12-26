use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use githunk_core::{
    BisectMark, BisectStatus, FileBlame, FileHistoryEntry, RebasePlanItem, ReflogEntry,
    RepoContext, ResetMode, Rewrite,
};

use crate::BackendError;

use super::*;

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
        options: githunk_core::CloneOptions,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = (url, destination, options);
        unsupported_fut("clone_repository")
    }

    /// Clones a repository with optional single-shot ephemeral HTTPS credentials
    /// injected via `GIT_ASKPASS` + `-c credential.helper=`. Non-local backends
    /// default to [`Self::clone_repository`].
    fn clone_repository_with_auth(
        &self,
        url: String,
        destination: PathBuf,
        options: githunk_core::CloneOptions,
        ephemeral_auth: Option<githunk_core::EphemeralHttpAuth>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let _ = ephemeral_auth;
        self.clone_repository(url, destination, options)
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
