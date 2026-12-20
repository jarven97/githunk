use std::collections::{HashMap, HashSet};

use githunk_backend::{AsyncActivityBackend, AsyncPersistenceStore};
use githunk_core::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, CommitLineStats,
    IncrementalHeaderScanOutcome,
};

use crate::wasm::WebSocketRpcClient;

use super::*;

#[derive(Clone)]
pub struct WebSocketRpcCaller {
    client: Rc<WebSocketRpcClient>,
}

impl AsyncRpcCaller for WebSocketRpcCaller {
    fn call(&self, request: RpcRequest) -> BoxFuture<'static, Result<RpcResponse, BackendError>> {
        let client = Rc::clone(&self.client);
        Box::pin(async move { client.call(request).await })
    }

    fn subscribe_watch(
        &self,
        paths: Vec<PathBuf>,
    ) -> BoxFuture<'static, Result<WatchSubscription, BackendError>> {
        let client = Rc::clone(&self.client);
        Box::pin(async move { client.subscribe_watch(paths).await })
    }
}

/// Browser WebSocket implementation of [`AsyncRepoReadService`],
/// [`AsyncRepoWriteService`], [`AsyncRepoAdvancedService`], and
/// [`AsyncRepoWatchService`] for `apps/web`.
pub type WebSocketAsyncGitService = RpcAsyncGitService<WebSocketRpcCaller>;

impl WebSocketAsyncGitService {
    pub fn new(
        origin: RepoOrigin,
        client: Rc<WebSocketRpcClient>,
        capabilities: GitBackendCapabilities,
    ) -> Self {
        Self {
            origin,
            caller: WebSocketRpcCaller { client },
            capabilities,
        }
    }
}

/// Browser WebSocket implementation of [`AsyncReviewStore`] for `apps/web`.
pub type WebSocketAsyncReviewStore = RpcAsyncReviewStore<WebSocketRpcCaller>;

impl WebSocketAsyncReviewStore {
    pub fn new(client: Rc<WebSocketRpcClient>, read_only: bool) -> Self {
        Self {
            caller: WebSocketRpcCaller { client },
            read_only,
        }
    }
}

/// Browser WebSocket implementation of [`AsyncActivityBackend`].
#[derive(Clone)]
pub struct WebSocketAsyncActivityBackend {
    client: Rc<WebSocketRpcClient>,
}

impl WebSocketAsyncActivityBackend {
    pub fn new(client: Rc<WebSocketRpcClient>) -> Self {
        Self { client }
    }
}

impl AsyncActivityBackend for WebSocketAsyncActivityBackend {
    fn resolve_repositories(&self, roots: Vec<PathBuf>) -> BoxFuture<'_, Vec<ActivityRepoEntry>> {
        let client = Rc::clone(&self.client);
        let root_strings: Vec<String> = roots
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        Box::pin(async move {
            client
                .activity_resolve_repos(root_strings)
                .await
                .unwrap_or_default()
        })
    }

    fn read_configured_user_emails(
        &self,
        repo_roots: Vec<PathBuf>,
    ) -> BoxFuture<'_, HashSet<String>> {
        let client = Rc::clone(&self.client);
        let root_strings: Vec<String> = repo_roots
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        Box::pin(async move {
            client
                .activity_read_user_emails(root_strings)
                .await
                .unwrap_or_default()
        })
    }

    fn scan_headers_incremental(
        &self,
        context: RepoContext,
        scope: ActivityBranchScope,
        use_mailmap: bool,
        cached_fingerprint: Option<u64>,
    ) -> BoxFuture<'_, Result<IncrementalHeaderScanOutcome, BackendError>> {
        let client = Rc::clone(&self.client);
        Box::pin(async move {
            client
                .activity_scan_headers_incremental(
                    &context,
                    &scope,
                    use_mailmap,
                    cached_fingerprint,
                )
                .await
        })
    }

    fn scan_line_stats_for_oids(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        let client = Rc::clone(&self.client);
        Box::pin(async move {
            client
                .activity_scan_line_stats_for_oids(&context, oids)
                .await
        })
    }

    fn scan_line_stats_since(
        &self,
        context: RepoContext,
        scope: ActivityBranchScope,
        since_ts: Option<i64>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        let client = Rc::clone(&self.client);
        Box::pin(async move {
            client
                .activity_scan_line_stats_since(&context, &scope, since_ts)
                .await
        })
    }

    fn load_commits_summary(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
        use_mailmap: bool,
    ) -> BoxFuture<'_, Result<Vec<ActivityCommitDetail>, BackendError>> {
        let client = Rc::clone(&self.client);
        Box::pin(async move {
            client
                .activity_load_commits_summary(&context, oids, use_mailmap)
                .await
        })
    }
}

/// Browser WebSocket implementation of [`AsyncPersistenceStore`].
#[derive(Clone)]
pub struct WebSocketAsyncPersistenceStore {
    client: Rc<WebSocketRpcClient>,
    read_only: bool,
}

impl WebSocketAsyncPersistenceStore {
    pub fn new(client: Rc<WebSocketRpcClient>, read_only: bool) -> Self {
        Self { client, read_only }
    }
}

impl AsyncPersistenceStore for WebSocketAsyncPersistenceStore {
    fn load_settings_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let client = Rc::clone(&self.client);
        Box::pin(async move { client.load_settings_json().await })
    }

    fn save_settings_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
        if self.read_only {
            return Box::pin(async { Ok(()) });
        }
        let client = Rc::clone(&self.client);
        Box::pin(async move { client.save_settings_json(json).await })
    }

    fn load_keymap_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let client = Rc::clone(&self.client);
        Box::pin(async move { client.load_keymap_json().await })
    }

    fn save_keymap_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
        if self.read_only {
            return Box::pin(async { Ok(()) });
        }
        let client = Rc::clone(&self.client);
        Box::pin(async move { client.save_keymap_json(json).await })
    }

    fn load_workspaces_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let client = Rc::clone(&self.client);
        Box::pin(async move { client.load_workspaces_json().await })
    }

    fn save_workspaces_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
        if self.read_only {
            return Box::pin(async { Ok(()) });
        }
        let client = Rc::clone(&self.client);
        Box::pin(async move { client.save_workspaces_json(json).await })
    }
}

/// Browser WebSocket implementation of [`githunk_backend::AsyncTerminalExecutor`].
#[derive(Clone)]
pub struct WebSocketAsyncTerminalExecutor {
    client: Rc<WebSocketRpcClient>,
    read_only: bool,
}

impl WebSocketAsyncTerminalExecutor {
    pub fn new(client: Rc<WebSocketRpcClient>, read_only: bool) -> Self {
        Self { client, read_only }
    }
}

impl githunk_backend::AsyncTerminalExecutor for WebSocketAsyncTerminalExecutor {
    fn run_command(
        &self,
        cwd: PathBuf,
        command: String,
    ) -> BoxFuture<'_, Result<githunk_backend::TerminalCommandOutput, BackendError>> {
        if self.read_only {
            return Box::pin(async {
                Err(BackendError::Unsupported(
                    "remote server is in read-only mode".to_owned(),
                ))
            });
        }
        let client = Rc::clone(&self.client);
        let cwd_str = cwd.to_string_lossy().into_owned();
        Box::pin(async move { client.run_terminal_command(&cwd_str, &command).await })
    }
}
