use std::path::PathBuf;

#[cfg(not(target_family = "wasm"))]
use githunk_backend::AsyncDeliveryRunner;
use githunk_backend::{BackendError, BoxFuture};
use githunk_plugin_review_ledger::{
    AsyncReviewStore, AsyncReviewStoreError, BranchReviewBookmark, ReviewQuery, ReviewRecord,
    ReviewStoreStats, ReviewTarget,
};
use githunk_remote_client::{AsyncRpcCaller, decode_rpc_json, unexpected_rpc_response};
#[cfg(not(target_family = "wasm"))]
use githunk_remote_client::{NativeRpcCaller, RemoteClient};
#[cfg(target_family = "wasm")]
use githunk_remote_client::{WebSocketRpcCaller, WebSocketRpcClient};
use githunk_remote_proto::{RpcRequest, RpcResponse};

use crate::protocol::{
    BookmarkKeyParams, DeleteRecordParams, FindLatestParams, METHOD_BOOKMARK_FOR,
    METHOD_DELETE_RECORD, METHOD_FIND_LATEST_FOR_TARGET, METHOD_LOAD_ALL_RECORDS,
    METHOD_LOAD_BOOKMARKS, METHOD_QUERY_RECORDS, METHOD_REMOVE_BOOKMARK, METHOD_SAVE_RECORD,
    METHOD_STATS, METHOD_UPSERT_BOOKMARK, REVIEW_PLUGIN_RPC_ID,
};

fn map_backend_error(err: BackendError) -> AsyncReviewStoreError {
    match err {
        BackendError::Unsupported(msg) => AsyncReviewStoreError::Unsupported(msg),
        BackendError::Transport(msg) => AsyncReviewStoreError::Transport(msg),
        other => AsyncReviewStoreError::Io(other.to_string()),
    }
}

fn plugin_rpc_request(method: &'static str, payload: Vec<u8>) -> RpcRequest {
    RpcRequest::PluginRpc {
        plugin_id: REVIEW_PLUGIN_RPC_ID.to_owned(),
        method: method.to_owned(),
        payload,
    }
}

fn encode_json_bytes<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, AsyncReviewStoreError> {
    serde_json::to_vec(value).map_err(|e| AsyncReviewStoreError::Io(e.to_string()))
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
        method: &'static str,
        payload: Vec<u8>,
        label: &'static str,
    ) -> BoxFuture<'static, Result<T, AsyncReviewStoreError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller
                .call(plugin_rpc_request(method, payload))
                .await
                .map_err(map_backend_error)?
            {
                RpcResponse::Text(json) => decode_rpc_json(&json, label).map_err(map_backend_error),
                other => Err(map_backend_error(unexpected_rpc_response("Text", other))),
            }
        })
    }

    fn call_unit(
        &self,
        method: &'static str,
        payload: Vec<u8>,
    ) -> BoxFuture<'static, Result<(), AsyncReviewStoreError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller
                .call(plugin_rpc_request(method, payload))
                .await
                .map_err(map_backend_error)?
            {
                RpcResponse::Unit => Ok(()),
                other => Err(map_backend_error(unexpected_rpc_response("Unit", other))),
            }
        })
    }

    fn call_bool(
        &self,
        method: &'static str,
        payload: Vec<u8>,
    ) -> BoxFuture<'static, Result<bool, AsyncReviewStoreError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller
                .call(plugin_rpc_request(method, payload))
                .await
                .map_err(map_backend_error)?
            {
                RpcResponse::Bool(value) => Ok(value),
                other => Err(map_backend_error(unexpected_rpc_response("Bool", other))),
            }
        })
    }
}

impl<C: AsyncRpcCaller> AsyncReviewStore for RpcAsyncReviewStore<C> {
    fn query_records(
        &self,
        query: ReviewQuery,
    ) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>> {
        match encode_json_bytes(&query) {
            Ok(payload) => self.call_json(METHOD_QUERY_RECORDS, payload, "Vec<ReviewRecord>"),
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
        match encode_json_bytes(&record) {
            Ok(payload) => self.call_unit(METHOD_SAVE_RECORD, payload),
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
        match encode_json_bytes(&DeleteRecordParams { id, created_at }) {
            Ok(payload) => self.call_bool(METHOD_DELETE_RECORD, payload),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_all_records(&self) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>> {
        self.call_json(METHOD_LOAD_ALL_RECORDS, Vec::new(), "Vec<ReviewRecord>")
    }

    fn find_latest_record_for_target(
        &self,
        repo_id: String,
        submodule_path: Option<String>,
        target: ReviewTarget,
    ) -> BoxFuture<'_, Result<Option<ReviewRecord>, AsyncReviewStoreError>> {
        match encode_json_bytes(&FindLatestParams {
            repo_id,
            submodule_path,
            target,
        }) {
            Ok(payload) => self.call_json(
                METHOD_FIND_LATEST_FOR_TARGET,
                payload,
                "Option<ReviewRecord>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_bookmarks(
        &self,
    ) -> BoxFuture<'_, Result<Vec<BranchReviewBookmark>, AsyncReviewStoreError>> {
        self.call_json(
            METHOD_LOAD_BOOKMARKS,
            Vec::new(),
            "Vec<BranchReviewBookmark>",
        )
    }

    fn bookmark_for(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<Option<BranchReviewBookmark>, AsyncReviewStoreError>> {
        match encode_json_bytes(&BookmarkKeyParams {
            common_dir: common_dir.to_string_lossy().into_owned(),
            branch_ref,
        }) {
            Ok(payload) => {
                self.call_json(METHOD_BOOKMARK_FOR, payload, "Option<BranchReviewBookmark>")
            }
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn upsert_bookmark(
        &self,
        bookmark: BranchReviewBookmark,
    ) -> BoxFuture<'_, Result<(), AsyncReviewStoreError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        match encode_json_bytes(&bookmark) {
            Ok(payload) => self.call_unit(METHOD_UPSERT_BOOKMARK, payload),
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
        match encode_json_bytes(&BookmarkKeyParams {
            common_dir: common_dir.to_string_lossy().into_owned(),
            branch_ref,
        }) {
            Ok(payload) => self.call_bool(METHOD_REMOVE_BOOKMARK, payload),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn stats(&self) -> BoxFuture<'_, Result<ReviewStoreStats, AsyncReviewStoreError>> {
        self.call_json(METHOD_STATS, Vec::new(), "ReviewStoreStats")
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
