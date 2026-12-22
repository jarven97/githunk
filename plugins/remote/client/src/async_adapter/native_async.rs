use crate::RemoteClient;
use githunk_backend::AsyncDeliveryRunner;
use githunk_executor::{GitExecutor, GitExecutorPool};

use super::*;

#[derive(Clone)]
pub struct NativeRpcCaller {
    client: RemoteClient,
    runner: Option<AsyncDeliveryRunner>,
}

impl NativeRpcCaller {
    fn call_on_pool(
        &self,
        pool: GitExecutorPool,
        request: RpcRequest,
    ) -> BoxFuture<'static, Result<RpcResponse, BackendError>> {
        let client = self.client.clone();
        let inner_rx = GitExecutor::global().spawn_oneshot(pool, move || client.call(request));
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

impl AsyncRpcCaller for NativeRpcCaller {
    fn call(&self, request: RpcRequest) -> BoxFuture<'static, Result<RpcResponse, BackendError>> {
        self.call_on_pool(GitExecutorPool::Interactive, request)
    }

    fn call_background(
        &self,
        request: RpcRequest,
    ) -> BoxFuture<'static, Result<RpcResponse, BackendError>> {
        self.call_on_pool(GitExecutorPool::DiffAndMetadata, request)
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

/// Asynchronous adapter exposing [`githunk_backend::AsyncActivityBackend`] over [`RemoteClient`].
pub type RemoteAsyncActivityBackend = RpcAsyncActivityBackend<NativeRpcCaller>;

impl RemoteAsyncActivityBackend {
    pub fn new(client: RemoteClient) -> Self {
        Self {
            caller: NativeRpcCaller {
                client,
                runner: None,
            },
        }
    }

    pub fn with_runner(client: RemoteClient, runner: AsyncDeliveryRunner) -> Self {
        Self {
            caller: NativeRpcCaller {
                client,
                runner: Some(runner),
            },
        }
    }
}
