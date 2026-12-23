use std::path::{Path, PathBuf};

use githunk_plugin_remote_proto::{
    PathSafetyError, RpcError, RpcErrorCode, RpcRequest, RpcResponse, canonicalize_within_root,
    validate_repo_relative_path, validate_root_path,
};
use githunk_plugin_review_ledger::{
    BranchReviewBookmark, LocalReviewStore, ReviewQuery, ReviewRecord, ReviewRecordSource,
    ReviewTarget,
};

/// Server-side RPC handler for the review ledger plugin.
pub struct LocalServerReviewRpcHandler {
    store: LocalReviewStore,
}

impl LocalServerReviewRpcHandler {
    pub fn new(reviews_dir: PathBuf) -> Self {
        Self {
            store: LocalReviewStore::new(reviews_dir),
        }
    }

    pub fn handle_request(
        &self,
        request: RpcRequest,
        allowed_root: Option<&Path>,
        read_only: bool,
    ) -> Result<RpcResponse, RpcError> {
        match request {
            RpcRequest::ReviewQueryRecords { query_json } => {
                let query: ReviewQuery = decode_json(&query_json, "ReviewQuery")?;
                let records = self.store.query_records(&query).map_err(io_err)?;
                encode_json(&records)
            }
            RpcRequest::ReviewSaveRecord { record_json } => {
                ensure_writable(read_only)?;
                let record: ReviewRecord = decode_json(&record_json, "ReviewRecord")?;
                validate_review_record_id(&record.id)?;
                if let Some(sub) = record.submodule_path.as_deref() {
                    validate_repo_relative_path(sub).map_err(map_path_error)?;
                }
                self.store.save_record(&record).map_err(io_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ReviewDeleteRecord { id, created_at } => {
                ensure_writable(read_only)?;
                validate_review_record_id(&id)?;
                let deleted = self.store.delete_record(&id, created_at).map_err(io_err)?;
                Ok(RpcResponse::Bool(deleted))
            }
            RpcRequest::ReviewLoadAllRecords => {
                let records = self.store.load_all_records().map_err(io_err)?;
                encode_json(&records)
            }
            RpcRequest::ReviewFindLatestForTarget {
                repo_id,
                submodule_path,
                target_json,
            } => {
                if let Some(sub) = submodule_path.as_deref() {
                    validate_repo_relative_path(sub).map_err(map_path_error)?;
                }
                let target: ReviewTarget = decode_json(&target_json, "ReviewTarget")?;
                let found = self
                    .store
                    .find_latest_record_for_target(&repo_id, submodule_path.as_deref(), &target)
                    .map_err(io_err)?;
                encode_json(&found)
            }
            RpcRequest::ReviewLoadBookmarks => {
                let mut bookmarks = self.store.load_bookmarks().map_err(io_err)?;
                if let Some(root) = allowed_root {
                    bookmarks
                        .retain(|b| canonicalize_within_root(root, &b.repo_common_dir).is_ok());
                }
                encode_json(&bookmarks)
            }
            RpcRequest::ReviewBookmarkFor {
                common_dir,
                branch_ref,
            } => {
                let canon_dir = validate_and_canonicalize_dir(allowed_root, &common_dir)?;
                let found = self
                    .store
                    .bookmark_for(&canon_dir, &branch_ref)
                    .map_err(io_err)?;
                encode_json(&found)
            }
            RpcRequest::ReviewUpsertBookmark { bookmark_json } => {
                ensure_writable(read_only)?;
                let mut bookmark: BranchReviewBookmark =
                    decode_json(&bookmark_json, "BranchReviewBookmark")?;
                let canon_dir = canonicalize_allowed_path(allowed_root, &bookmark.repo_common_dir)?;
                bookmark.repo_common_dir = canon_dir;
                self.store.upsert_bookmark(bookmark).map_err(io_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ReviewRemoveBookmark {
                common_dir,
                branch_ref,
            } => {
                ensure_writable(read_only)?;
                let canon_dir = validate_and_canonicalize_dir(allowed_root, &common_dir)?;
                let removed = self
                    .store
                    .remove_bookmark(&canon_dir, &branch_ref)
                    .map_err(io_err)?;
                Ok(RpcResponse::Bool(removed))
            }
            RpcRequest::ReviewStats => {
                let stats = self.store.stats();
                encode_json(&stats)
            }
            other => Err(RpcError::new(
                RpcErrorCode::Internal,
                format!("unhandled review RPC request: {other:?}"),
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

fn decode_json<T: serde::de::DeserializeOwned>(raw: &str, label: &str) -> Result<T, RpcError> {
    serde_json::from_str(raw).map_err(|e| {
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
        None => std::fs::canonicalize(path).map_err(|e| {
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
    use githunk_plugin_remote_client::AsyncRpcCaller;
    use githunk_plugin_review_ledger::AsyncReviewStore;

    use super::*;
    use crate::RpcAsyncReviewStore;

    #[derive(Clone)]
    struct LoopbackReviewCaller {
        handler: Arc<LocalServerReviewRpcHandler>,
        allowed_root: Option<PathBuf>,
        read_only: bool,
    }

    impl AsyncRpcCaller for LoopbackReviewCaller {
        fn call(
            &self,
            request: RpcRequest,
        ) -> BoxFuture<'static, Result<RpcResponse, BackendError>> {
            let handler = Arc::clone(&self.handler);
            let root = self.allowed_root.clone();
            let ro = self.read_only;
            Box::pin(async move {
                handler
                    .handle_request(request, root.as_deref(), ro)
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
        let handler = Arc::new(LocalServerReviewRpcHandler::new(dir.clone()));

        let store = RpcAsyncReviewStore::new_with_caller(
            LoopbackReviewCaller {
                handler: Arc::clone(&handler),
                allowed_root: None,
                read_only: false,
            },
            false,
        );
        let ro_store = RpcAsyncReviewStore::new_with_caller(
            LoopbackReviewCaller {
                handler,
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
