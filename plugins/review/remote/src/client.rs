use std::path::PathBuf;

#[cfg(not(target_family = "wasm"))]
use githunk_backend::AsyncDeliveryRunner;
use githunk_backend::{BackendError, BoxFuture};
use githunk_plugin_remote_client::{
    AsyncRpcCaller, decode_rpc_json, encode_rpc_json, unexpected_rpc_response,
};
#[cfg(not(target_family = "wasm"))]
use githunk_plugin_remote_client::{NativeRpcCaller, RemoteClient};
#[cfg(target_family = "wasm")]
use githunk_plugin_remote_client::{WebSocketRpcCaller, WebSocketRpcClient};
use githunk_plugin_remote_proto::{RpcRequest, RpcResponse};
use githunk_plugin_review_ledger::{
    AsyncReviewStore, AsyncReviewStoreError, BranchReviewBookmark, ReviewQuery, ReviewRecord,
    ReviewStoreStats, ReviewTarget,
};

fn map_backend_error(err: BackendError) -> AsyncReviewStoreError {
    match err {
        BackendError::Unsupported(msg) => AsyncReviewStoreError::Unsupported(msg),
        BackendError::Transport(msg) => AsyncReviewStoreError::Transport(msg),
        other => AsyncReviewStoreError::Io(other.to_string()),
    }
}

/// Unified asynchronous RPC review ledger store shared between Native (SSH/UDS)
/// and Web (WebSocket) transports.
#[derive(Clone)]
pub struct RpcAsyncReviewStore<C: AsyncRpcCaller> {
    caller: C,
    read_only: bool,
}

impl<C: AsyncRpcCaller> RpcAsyncReviewStore<C> {
    pub fn new_with_caller(caller: C, read_only: bool) -> Self {
        Self { caller, read_only }
    }

    fn ensure_writable<T: 'static>(
        &self,
    ) -> Option<BoxFuture<'static, Result<T, AsyncReviewStoreError>>> {
        if self.read_only {
            Some(Box::pin(async {
                Err(AsyncReviewStoreError::Unsupported(
                    "remote server is in read-only mode".to_owned(),
                ))
            }))
        } else {
            None
        }
    }

    fn call_json<T: serde::de::DeserializeOwned + 'static>(
        &self,
        request: RpcRequest,
        label: &'static str,
    ) -> BoxFuture<'static, Result<T, AsyncReviewStoreError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller.call(request).await.map_err(map_backend_error)? {
                RpcResponse::Text(json) => decode_rpc_json(&json, label).map_err(map_backend_error),
                other => Err(map_backend_error(unexpected_rpc_response("Text", other))),
            }
        })
    }
}

impl<C: AsyncRpcCaller> AsyncReviewStore for RpcAsyncReviewStore<C> {
    fn query_records(
        &self,
        query: ReviewQuery,
    ) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>> {
        match encode_rpc_json(&query).map_err(map_backend_error) {
            Ok(query_json) => self.call_json(
                RpcRequest::ReviewQueryRecords { query_json },
                "Vec<ReviewRecord>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn save_record(
        &self,
        record: ReviewRecord,
    ) -> BoxFuture<'_, Result<(), AsyncReviewStoreError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        match encode_rpc_json(&record).map_err(map_backend_error) {
            Ok(record_json) => Box::pin(async move {
                match caller
                    .call(RpcRequest::ReviewSaveRecord { record_json })
                    .await
                    .map_err(map_backend_error)?
                {
                    RpcResponse::Unit => Ok(()),
                    other => Err(map_backend_error(unexpected_rpc_response("Unit", other))),
                }
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn delete_record(
        &self,
        id: String,
        created_at: i64,
    ) -> BoxFuture<'_, Result<bool, AsyncReviewStoreError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller
                .call(RpcRequest::ReviewDeleteRecord { id, created_at })
                .await
                .map_err(map_backend_error)?
            {
                RpcResponse::Bool(deleted) => Ok(deleted),
                other => Err(map_backend_error(unexpected_rpc_response("Bool", other))),
            }
        })
    }

    fn load_all_records(&self) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>> {
        self.call_json(RpcRequest::ReviewLoadAllRecords, "Vec<ReviewRecord>")
    }

    fn find_latest_record_for_target(
        &self,
        repo_id: String,
        submodule_path: Option<String>,
        target: ReviewTarget,
    ) -> BoxFuture<'_, Result<Option<ReviewRecord>, AsyncReviewStoreError>> {
        match encode_rpc_json(&target).map_err(map_backend_error) {
            Ok(target_json) => self.call_json(
                RpcRequest::ReviewFindLatestForTarget {
                    repo_id,
                    submodule_path,
                    target_json,
                },
                "Option<ReviewRecord>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_bookmarks(
        &self,
    ) -> BoxFuture<'_, Result<Vec<BranchReviewBookmark>, AsyncReviewStoreError>> {
        self.call_json(RpcRequest::ReviewLoadBookmarks, "Vec<BranchReviewBookmark>")
    }

    fn bookmark_for(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<Option<BranchReviewBookmark>, AsyncReviewStoreError>> {
        self.call_json(
            RpcRequest::ReviewBookmarkFor {
                common_dir: common_dir.to_string_lossy().into_owned(),
                branch_ref,
            },
            "Option<BranchReviewBookmark>",
        )
    }

    fn upsert_bookmark(
        &self,
        bookmark: BranchReviewBookmark,
    ) -> BoxFuture<'_, Result<(), AsyncReviewStoreError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        match encode_rpc_json(&bookmark).map_err(map_backend_error) {
            Ok(bookmark_json) => Box::pin(async move {
                match caller
                    .call(RpcRequest::ReviewUpsertBookmark { bookmark_json })
                    .await
                    .map_err(map_backend_error)?
                {
                    RpcResponse::Unit => Ok(()),
                    other => Err(map_backend_error(unexpected_rpc_response("Unit", other))),
                }
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn remove_bookmark(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<bool, AsyncReviewStoreError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller
                .call(RpcRequest::ReviewRemoveBookmark {
                    common_dir: common_dir.to_string_lossy().into_owned(),
                    branch_ref,
                })
                .await
                .map_err(map_backend_error)?
            {
                RpcResponse::Bool(removed) => Ok(removed),
                other => Err(map_backend_error(unexpected_rpc_response("Bool", other))),
            }
        })
    }

    fn stats(&self) -> BoxFuture<'_, Result<ReviewStoreStats, AsyncReviewStoreError>> {
        self.call_json(RpcRequest::ReviewStats, "ReviewStoreStats")
    }
}

/// Asynchronous review ledger store over [`RemoteClient`] for native SSH/UDS origins.
#[cfg(not(target_family = "wasm"))]
pub type RemoteAsyncReviewStore = RpcAsyncReviewStore<NativeRpcCaller>;

#[cfg(not(target_family = "wasm"))]
impl RemoteAsyncReviewStore {
    pub fn new(client: RemoteClient, read_only: bool) -> Self {
        Self::new_with_caller(NativeRpcCaller::new(client, None), read_only)
    }

    pub fn with_runner(client: RemoteClient, read_only: bool, runner: AsyncDeliveryRunner) -> Self {
        Self::new_with_caller(NativeRpcCaller::new(client, Some(runner)), read_only)
    }
}

/// Browser WebSocket implementation of [`AsyncReviewStore`] for `apps/web`.
#[cfg(target_family = "wasm")]
pub type WebSocketAsyncReviewStore = RpcAsyncReviewStore<WebSocketRpcCaller>;

#[cfg(target_family = "wasm")]
impl WebSocketAsyncReviewStore {
    pub fn new(client: std::rc::Rc<WebSocketRpcClient>, read_only: bool) -> Self {
        Self::new_with_caller(WebSocketRpcCaller::new(client), read_only)
    }
}
