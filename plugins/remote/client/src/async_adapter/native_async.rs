use crate::RemoteClient;
use githunk_backend::{AsyncActivityBackend, AsyncDeliveryRunner};
use githunk_core::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, CommitLineStats,
    IncrementalHeaderScanOutcome,
};
use githunk_executor::{GitExecutor, GitExecutorPool};
use std::collections::{HashMap, HashSet};

use super::*;

#[derive(Clone)]
pub struct NativeRpcCaller {
    client: RemoteClient,
    runner: Option<AsyncDeliveryRunner>,
}

impl AsyncRpcCaller for NativeRpcCaller {
    fn call(&self, request: RpcRequest) -> BoxFuture<'static, Result<RpcResponse, BackendError>> {
        let client = self.client.clone();
        let inner_rx = GitExecutor::global()
            .spawn_oneshot(GitExecutorPool::Interactive, move || client.call(request));
        if let Some(deliver) = &self.runner {
            let (tx, rx) = futures::channel::oneshot::channel();
            deliver(Box::new(move || {
                let result = futures::executor::block_on(inner_rx)
                    .map_err(|_| {
                        BackendError::Transport("remote RPC worker task dropped".to_owned())
                    })
                    .and_then(|res| res);
                let _ = tx.send(result);
            }));
            Box::pin(async move {
                rx.await.map_err(|_| {
                    BackendError::Transport("remote RPC worker task dropped".to_owned())
                })?
            })
        } else {
            Box::pin(async move {
                inner_rx.await.map_err(|_| {
                    BackendError::Transport("remote RPC worker task dropped".to_owned())
                })?
            })
        }
    }
}

/// Asynchronous adapter over [`RemoteClient`] exposing [`AsyncRepoReadService`],
/// [`AsyncRepoWriteService`], and [`AsyncRepoAdvancedService`] for native SSH/UDS origins.
pub type RemoteAsyncGitService = RpcAsyncGitService<NativeRpcCaller>;

impl RemoteAsyncGitService {
    pub fn new(
        origin: RepoOrigin,
        client: RemoteClient,
        capabilities: GitBackendCapabilities,
    ) -> Self {
        Self {
            origin,
            caller: NativeRpcCaller {
                client,
                runner: None,
            },
            capabilities,
        }
    }

    pub fn with_runner(
        origin: RepoOrigin,
        client: RemoteClient,
        capabilities: GitBackendCapabilities,
        runner: AsyncDeliveryRunner,
    ) -> Self {
        Self {
            origin,
            caller: NativeRpcCaller {
                client,
                runner: Some(runner),
            },
            capabilities,
        }
    }
}

/// Asynchronous review ledger store over [`RemoteClient`] for native SSH/UDS origins.
pub type RemoteAsyncReviewStore = RpcAsyncReviewStore<NativeRpcCaller>;

impl RemoteAsyncReviewStore {
    pub fn new(client: RemoteClient, read_only: bool) -> Self {
        Self {
            caller: NativeRpcCaller {
                client,
                runner: None,
            },
            read_only,
        }
    }

    pub fn with_runner(client: RemoteClient, read_only: bool, runner: AsyncDeliveryRunner) -> Self {
        Self {
            caller: NativeRpcCaller {
                client,
                runner: Some(runner),
            },
            read_only,
        }
    }
}

/// Asynchronous adapter exposing [`AsyncActivityBackend`] over [`RemoteClient`].
#[derive(Clone)]
pub struct RemoteAsyncActivityBackend {
    client: RemoteClient,
    runner: Option<AsyncDeliveryRunner>,
}

impl RemoteAsyncActivityBackend {
    pub fn new(client: RemoteClient) -> Self {
        Self {
            client,
            runner: None,
        }
    }

    pub fn with_runner(client: RemoteClient, runner: AsyncDeliveryRunner) -> Self {
        Self {
            client,
            runner: Some(runner),
        }
    }

    fn spawn_activity<T: Send + 'static>(
        &self,
        task: impl FnOnce(RemoteClient) -> Result<T, BackendError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let client = self.client.clone();
        let inner_rx = GitExecutor::global()
            .spawn_oneshot(GitExecutorPool::DiffAndMetadata, move || task(client));
        if let Some(deliver) = &self.runner {
            let (tx, rx) = futures::channel::oneshot::channel();
            deliver(Box::new(move || {
                let result = futures::executor::block_on(inner_rx)
                    .map_err(|_| BackendError::Transport("remote activity task dropped".to_owned()))
                    .and_then(|res| res);
                let _ = tx.send(result);
            }));
            Box::pin(async move {
                rx.await.map_err(|_| {
                    BackendError::Transport("remote activity task dropped".to_owned())
                })?
            })
        } else {
            Box::pin(async move {
                inner_rx.await.map_err(|_| {
                    BackendError::Transport("remote activity task dropped".to_owned())
                })?
            })
        }
    }
}

impl AsyncActivityBackend for RemoteAsyncActivityBackend {
    fn resolve_repositories(&self, roots: Vec<PathBuf>) -> BoxFuture<'_, Vec<ActivityRepoEntry>> {
        use githunk_backend::ActivityBackend as _;
        let fut = self.spawn_activity(move |client| {
            Ok(client.activity_backend().resolve_repositories(&roots))
        });
        Box::pin(async move { fut.await.unwrap_or_default() })
    }

    fn read_configured_user_emails(
        &self,
        repo_roots: Vec<PathBuf>,
    ) -> BoxFuture<'_, HashSet<String>> {
        use githunk_backend::ActivityBackend as _;
        let fut = self.spawn_activity(move |client| {
            Ok(client
                .activity_backend()
                .read_configured_user_emails(&repo_roots))
        });
        Box::pin(async move { fut.await.unwrap_or_default() })
    }

    fn scan_headers_incremental(
        &self,
        context: RepoContext,
        scope: ActivityBranchScope,
        use_mailmap: bool,
        cached_fingerprint: Option<u64>,
    ) -> BoxFuture<'_, Result<IncrementalHeaderScanOutcome, BackendError>> {
        use githunk_plugin_remote_proto::convert::{
            branch_scope_to_wire, header_scan_outcome_from_wire, repo_context_to_wire,
        };
        self.spawn_activity(move |client| {
            let req = RpcRequest::ActivityScanHeadersIncremental {
                context: repo_context_to_wire(&context),
                scope: branch_scope_to_wire(&scope),
                use_mailmap,
                cached_fingerprint,
            };
            match client.call(req)? {
                RpcResponse::HeaderScan(outcome) => Ok(header_scan_outcome_from_wire(outcome)),
                other => Err(BackendError::Transport(format!(
                    "expected HeaderScan response, got {other:?}"
                ))),
            }
        })
    }

    fn scan_line_stats_for_oids(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        use githunk_backend::ActivityBackend as _;
        self.spawn_activity(move |client| {
            client
                .activity_backend()
                .scan_line_stats_for_oids(&context, &oids)
        })
    }

    fn scan_line_stats_since(
        &self,
        context: RepoContext,
        scope: ActivityBranchScope,
        since_ts: Option<i64>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        use githunk_backend::ActivityBackend as _;
        self.spawn_activity(move |client| {
            client
                .activity_backend()
                .scan_line_stats_since(&context, &scope, since_ts)
        })
    }

    fn load_commits_summary(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
        use_mailmap: bool,
    ) -> BoxFuture<'_, Result<Vec<ActivityCommitDetail>, BackendError>> {
        use githunk_backend::ActivityBackend as _;
        self.spawn_activity(move |client| {
            client
                .activity_backend()
                .load_commits_summary(&context, &oids, use_mailmap)
        })
    }
}
