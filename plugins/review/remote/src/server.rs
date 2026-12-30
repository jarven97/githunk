use std::path::{Path, PathBuf};

use githunk_plugin_review_ledger::{
    BranchReviewBookmark, LocalReviewStore, ReviewQuery, ReviewRecord, ReviewRecordSource,
};
use githunk_remote_proto::{
    PathSafetyError, PluginRpcContext, PluginRpcHandler, RpcError, RpcErrorCode, RpcResponse,
    canonicalize_within_root, validate_repo_relative_path, validate_root_path,
};

use crate::protocol::{
    BookmarkKeyParams, DeleteRecordParams, FindLatestParams, METHOD_BOOKMARK_FOR,
    METHOD_DELETE_RECORD, METHOD_FIND_LATEST_FOR_TARGET, METHOD_LOAD_ALL_RECORDS,
    METHOD_LOAD_BOOKMARKS, METHOD_QUERY_RECORDS, METHOD_REMOVE_BOOKMARK, METHOD_SAVE_RECORD,
    METHOD_STATS, METHOD_UPSERT_BOOKMARK, REVIEW_PLUGIN_RPC_ID,
};

/// Server-side [`PluginRpcHandler`] for the review ledger plugin.
#[derive(Clone, Copy, Debug, Default)]
pub struct LocalServerReviewRpcHandler;

impl LocalServerReviewRpcHandler {
    pub fn new() -> Self {
        Self
    }
}

impl PluginRpcHandler for LocalServerReviewRpcHandler {
    fn plugin_id(&self) -> &'static str {
        REVIEW_PLUGIN_RPC_ID
    }

    fn handle(
        &self,
        method: &str,
        payload: &[u8],
        ctx: PluginRpcContext<'_>,
    ) -> Result<RpcResponse, RpcError> {
        let store = LocalReviewStore::new(ctx.scoped_data_dir.join("reviews"));
        match method {
            METHOD_QUERY_RECORDS => {
                let query: ReviewQuery = decode_json(payload, "ReviewQuery")?;
                let records = store.query_records(&query).map_err(io_err)?;
                encode_json(&records)
            }
            METHOD_SAVE_RECORD => {
                ensure_writable(ctx.read_only)?;
                let record: ReviewRecord = decode_json(payload, "ReviewRecord")?;
                validate_review_record_id(&record.id)?;
                if let Some(sub) = record.submodule_path.as_deref() {
                    validate_repo_relative_path(sub).map_err(map_path_error)?;
                }
                store.save_record(&record).map_err(io_err)?;
                Ok(RpcResponse::Unit)
            }
            METHOD_DELETE_RECORD => {
                ensure_writable(ctx.read_only)?;
                let params: DeleteRecordParams = decode_json(payload, "DeleteRecordParams")?;
                validate_review_record_id(&params.id)?;
                let deleted = store
                    .delete_record(&params.id, params.created_at)
                    .map_err(io_err)?;
                Ok(RpcResponse::Bool(deleted))
            }
            METHOD_LOAD_ALL_RECORDS => {
                let records = store.load_all_records().map_err(io_err)?;
                encode_json(&records)
            }
            METHOD_FIND_LATEST_FOR_TARGET => {
                let params: FindLatestParams = decode_json(payload, "FindLatestParams")?;
                if let Some(sub) = params.submodule_path.as_deref() {
                    validate_repo_relative_path(sub).map_err(map_path_error)?;
                }
                let found = store
                    .find_latest_record_for_target(
                        &params.repo_id,
                        params.submodule_path.as_deref(),
                        &params.target,
                    )
                    .map_err(io_err)?;
                encode_json(&found)
            }
            METHOD_LOAD_BOOKMARKS => {
                let mut bookmarks = store.load_bookmarks().map_err(io_err)?;
                if let Some(root) = ctx.allowed_root {
                    bookmarks
                        .retain(|b| canonicalize_within_root(root, &b.repo_common_dir).is_ok());
                }
                encode_json(&bookmarks)
            }
            METHOD_BOOKMARK_FOR => {
                let params: BookmarkKeyParams = decode_json(payload, "BookmarkKeyParams")?;
                let canon_dir =
                    validate_and_canonicalize_dir(ctx.allowed_root, &params.common_dir)?;
                let found = store
                    .bookmark_for(&canon_dir, &params.branch_ref)
                    .map_err(io_err)?;
                encode_json(&found)
            }
            METHOD_UPSERT_BOOKMARK => {
                ensure_writable(ctx.read_only)?;
                let mut bookmark: BranchReviewBookmark =
                    decode_json(payload, "BranchReviewBookmark")?;
                let canon_dir =
                    canonicalize_allowed_path(ctx.allowed_root, &bookmark.repo_common_dir)?;
                bookmark.repo_common_dir = canon_dir;
                store.upsert_bookmark(bookmark).map_err(io_err)?;
                Ok(RpcResponse::Unit)
            }
            METHOD_REMOVE_BOOKMARK => {
                ensure_writable(ctx.read_only)?;
                let params: BookmarkKeyParams = decode_json(payload, "BookmarkKeyParams")?;
                let canon_dir =
                    validate_and_canonicalize_dir(ctx.allowed_root, &params.common_dir)?;
                let removed = store
                    .remove_bookmark(&canon_dir, &params.branch_ref)
                    .map_err(io_err)?;
                Ok(RpcResponse::Bool(removed))
            }
            METHOD_STATS => {
                let stats = store.stats();
                encode_json(&stats)
            }
            other => Err(RpcError::new(
                RpcErrorCode::InvalidRequest,
                format!("unknown review RPC method: {other}"),
            )),
        }
    }
}

fn ensure_writable(read_only: bool) -> Result<(), RpcError> {
    if read_only {
        Err(RpcError::new(
            RpcErrorCode::ReadOnly,
            "server is running in read-only mode",
        ))
    } else {
        Ok(())
    }
}

fn encode_json<T: serde::Serialize>(val: &T) -> Result<RpcResponse, RpcError> {
    serde_json::to_string(val)
        .map(RpcResponse::Text)
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("encode json failed: {e}")))
}

fn decode_json<T: serde::de::DeserializeOwned>(raw: &[u8], label: &str) -> Result<T, RpcError> {
    serde_json::from_slice(raw).map_err(|e| {
        RpcError::new(
            RpcErrorCode::InvalidRequest,
            format!("decode {label} json failed: {e}"),
        )
    })
}

fn io_err(err: impl std::fmt::Display) -> RpcError {
    RpcError::new(RpcErrorCode::Internal, err.to_string())
}

fn map_path_error(error: PathSafetyError) -> RpcError {
    RpcError::new(RpcErrorCode::InvalidPath, error.to_string())
}

fn canonicalize_allowed_path(
    allowed_root: Option<&Path>,
    path: &Path,
) -> Result<PathBuf, RpcError> {
    match allowed_root {
        Some(root) => canonicalize_within_root(root, path).map_err(map_path_error),
        None => githunk_util::path::canonicalize_path(path).map_err(|e| {
            RpcError::new(
                RpcErrorCode::InvalidPath,
                format!("cannot resolve path {}: {e}", path.display()),
            )
        }),
    }
}

fn validate_and_canonicalize_dir(
    allowed_root: Option<&Path>,
    raw: &str,
) -> Result<PathBuf, RpcError> {
    validate_root_path(raw).map_err(map_path_error)?;
    let canonical = canonicalize_allowed_path(allowed_root, Path::new(raw))?;
    if !canonical.is_dir() {
        return Err(RpcError::new(
            RpcErrorCode::InvalidPath,
            format!("path is not a directory: {}", canonical.display()),
        ));
    }
    Ok(canonical)
}

pub(crate) fn validate_review_record_id(id: &str) -> Result<(), RpcError> {
    if id.is_empty() || id.contains(['/', '\\', '\0']) || id.contains("..") {
        return Err(RpcError::new(
            RpcErrorCode::InvalidPath,
            "invalid review record identifier",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use githunk_backend::{BackendError, BoxFuture};
    use githunk_plugin_review_ledger::AsyncReviewStore;
    use githunk_remote_client::AsyncRpcCaller;
    use githunk_remote_proto::RpcRequest;

    use super::*;
    use crate::RpcAsyncReviewStore;

    #[derive(Clone)]
    struct LoopbackReviewCaller {
        handler: Arc<LocalServerReviewRpcHandler>,
        scoped_data_dir: PathBuf,
        allowed_root: Option<PathBuf>,
        read_only: bool,
    }

    impl AsyncRpcCaller for LoopbackReviewCaller {
        fn call(
            &self,
            request: RpcRequest,
        ) -> BoxFuture<'static, Result<RpcResponse, BackendError>> {
            let handler = Arc::clone(&self.handler);
            let data_dir = self.scoped_data_dir.clone();
            let root = self.allowed_root.clone();
            let ro = self.read_only;
            Box::pin(async move {
                let RpcRequest::PluginRpc {
                    plugin_id,
                    method,
                    payload,
                } = request
                else {
                    return Err(BackendError::Transport("expected PluginRpc".to_owned()));
                };
                assert_eq!(plugin_id, handler.plugin_id());
                handler
                    .handle(
                        &method,
                        &payload,
                        PluginRpcContext {
                            scoped_data_dir: &data_dir,
                            allowed_root: root.as_deref(),
                            read_only: ro,
                        },
                    )
                    .map_err(|e| BackendError::Transport(e.message))
            })
        }
    }

    #[test]
    fn validate_review_record_id_rejects_traversal_and_separators() {
        assert!(validate_review_record_id("rev_123-abc").is_ok());
        for bad in ["", "a/b", "a\\b", "a\0b", "../secret", "x..y"] {
            assert_eq!(
                validate_review_record_id(bad).unwrap_err().code,
                RpcErrorCode::InvalidPath
            );
        }
    }

    #[test]
    fn round_trips_stats_and_enforces_read_only() {
        let dir =
            std::env::temp_dir().join(format!("githunk-review-remote-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let handler = Arc::new(LocalServerReviewRpcHandler::new());

        let store = RpcAsyncReviewStore::new_with_caller(
            LoopbackReviewCaller {
                handler: Arc::clone(&handler),
                scoped_data_dir: dir.clone(),
                allowed_root: None,
                read_only: false,
            },
            false,
        );
        let ro_store = RpcAsyncReviewStore::new_with_caller(
            LoopbackReviewCaller {
                handler,
                scoped_data_dir: dir.clone(),
                allowed_root: None,
                read_only: true,
            },
            true,
        );

        futures::executor::block_on(async {
            let stats = store.stats().await.unwrap();
            assert_eq!(stats.total_records, 0);
            let err = ro_store
                .delete_record("rev-1".to_owned(), 0)
                .await
                .unwrap_err();
            assert!(matches!(
                err,
                githunk_plugin_review_ledger::AsyncReviewStoreError::Unsupported(_)
            ));
        });

        let _ = std::fs::remove_dir_all(&dir);
    }
}
