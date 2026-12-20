use githunk_backend::{AsyncRepoAdvancedService, BackendError, BoxFuture};
use githunk_core::{
    BisectMark, BisectStatus, FileBlame, FileHistoryEntry, RebasePlanItem, ReflogEntry,
    RepoContext, ResetMode, Rewrite,
};
use githunk_plugin_remote_proto::convert::{reflog_entry_from_wire, reset_mode_to_wire};
use githunk_plugin_remote_proto::{RpcRequest, RpcResponse};
use githunk_plugin_review_ledger::{
    AsyncReviewStore, BranchReviewBookmark, ReviewQuery, ReviewRecord, ReviewStoreStats,
    ReviewTarget,
};
use std::path::PathBuf;

use super::*;

impl<C: AsyncRpcCaller> AsyncRepoAdvancedService for RpcAsyncGitService<C> {
    fn load_file_blame(
        &self,
        context: RepoContext,
        rev: Option<String>,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<FileBlame, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadFileBlame {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                rev,
                relative_path: path.to_string_lossy().into_owned(),
            },
            "FileBlame",
        )
    }

    fn load_file_history(
        &self,
        context: RepoContext,
        path: PathBuf,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<FileHistoryEntry>, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadFileHistory {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                relative_path: path.to_string_lossy().into_owned(),
                limit: u32::try_from(limit).unwrap_or(u32::MAX),
            },
            "Vec<FileHistoryEntry>",
        )
    }

    fn load_line_history(
        &self,
        context: RepoContext,
        path: PathBuf,
        start_line: usize,
        end_line: usize,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<FileHistoryEntry>, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadLineHistory {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                relative_path: path.to_string_lossy().into_owned(),
                start_line: u32::try_from(start_line).unwrap_or(u32::MAX),
                end_line: u32::try_from(end_line).unwrap_or(u32::MAX),
                limit: u32::try_from(limit).unwrap_or(u32::MAX),
            },
            "Vec<FileHistoryEntry>",
        )
    }

    fn load_reflog(
        &self,
        context: RepoContext,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<ReflogEntry>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let limit_u32 = u32::try_from(limit).unwrap_or(u32::MAX);
        Box::pin(async move {
            match call_logged(
                &caller,
                RpcRequest::ListReflog {
                    repo_path,
                    limit: limit_u32,
                },
            )
            .await?
            {
                RpcResponse::Reflog(entries) => {
                    Ok(entries.into_iter().map(reflog_entry_from_wire).collect())
                }
                other => Err(unexpected_rpc_response("Reflog", other)),
            }
        })
    }

    fn merge_branch(
        &self,
        context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::MergeBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            branch,
        })
    }

    fn abort_merge(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AbortMerge {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn continue_merge(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ContinueMerge {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn cherry_pick_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CherryPick {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            oid,
        })
    }

    fn abort_cherry_pick(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AbortCherryPick {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn continue_cherry_pick(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ContinueCherryPick {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn revert_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RevertCommit {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            oid,
        })
    }

    fn abort_revert(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AbortRevert {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn continue_revert(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ContinueRevert {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn reset_commit(
        &self,
        context: RepoContext,
        oid: String,
        mode: ResetMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ResetCommit {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            oid,
            mode: reset_mode_to_wire(mode),
        })
    }

    fn apply_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ApplyPatch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            patch,
        })
    }

    fn rewrite(
        &self,
        context: RepoContext,
        oid: String,
        operation: Rewrite,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        match encode_rpc_payload(&operation) {
            Ok(operation_bytes) => self.call_unit(RpcRequest::RewriteCommit {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                oid,
                operation_bytes,
                message,
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn rebase_onto(
        &self,
        context: RepoContext,
        target: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RebaseOnto {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            target,
        })
    }

    fn load_rebase_plan(
        &self,
        context: RepoContext,
        base_oid: String,
    ) -> BoxFuture<'_, Result<Vec<RebasePlanItem>, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadRebasePlan {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                base_oid,
            },
            "Vec<RebasePlanItem>",
        )
    }

    fn execute_interactive_rebase(
        &self,
        context: RepoContext,
        base_oid: Option<String>,
        plan: Vec<RebasePlanItem>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        match encode_rpc_payload(&plan) {
            Ok(plan_bytes) => self.call_unit(RpcRequest::ExecuteInteractiveRebase {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                base_oid,
                plan_bytes,
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn abort_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AbortRebase {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn continue_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ContinueRebase {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn skip_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::SkipRebase {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn bisect_status(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<BisectStatus, BackendError>> {
        self.call_bytes(
            RpcRequest::BisectStatus {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
            },
            "BisectStatus",
        )
    }

    fn bisect_start(
        &self,
        context: RepoContext,
        bad_rev: String,
        good_rev: String,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        self.call_write_text(RpcRequest::BisectStart {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            bad_rev,
            good_rev,
        })
    }

    fn bisect_mark(
        &self,
        context: RepoContext,
        mark: BisectMark,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        match encode_rpc_payload(&mark) {
            Ok(mark_bytes) => self.call_write_text(RpcRequest::BisectMark {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                mark_bytes,
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn bisect_reset(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::BisectReset {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn clone_repository(
        &self,
        url: String,
        destination: PathBuf,
        options: githunk_core::CloneOptions,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CloneRepository {
            url,
            destination: destination.to_string_lossy().into_owned(),
            branch: options.branch.clone(),
            recursive: options.recursive,
            options: Some(options),
        })
    }

    fn init_repository(
        &self,
        path: PathBuf,
        initial_branch: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::InitRepository {
            path: path.to_string_lossy().into_owned(),
            initial_branch,
        })
    }
}

/// Unified asynchronous RPC review ledger store shared between Native (SSH/UDS)
/// and Web (WebSocket) transports.
#[derive(Clone)]
pub struct RpcAsyncReviewStore<C: AsyncRpcCaller> {
    pub(super) caller: C,
    pub(super) read_only: bool,
}

impl<C: AsyncRpcCaller> RpcAsyncReviewStore<C> {
    fn ensure_writable<T: 'static>(&self) -> Option<BoxFuture<'static, Result<T, BackendError>>> {
        if self.read_only {
            Some(Box::pin(async {
                Err(BackendError::Unsupported(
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
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller.call(request).await? {
                RpcResponse::Text(json) => decode_rpc_json(&json, label),
                other => Err(unexpected_rpc_response("Text", other)),
            }
        })
    }
}

impl<C: AsyncRpcCaller> AsyncReviewStore for RpcAsyncReviewStore<C> {
    fn query_records(
        &self,
        query: ReviewQuery,
    ) -> BoxFuture<'_, Result<Vec<ReviewRecord>, BackendError>> {
        match encode_rpc_json(&query) {
            Ok(query_json) => self.call_json(
                RpcRequest::ReviewQueryRecords { query_json },
                "Vec<ReviewRecord>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn save_record(&self, record: ReviewRecord) -> BoxFuture<'_, Result<(), BackendError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        match encode_rpc_json(&record) {
            Ok(record_json) => Box::pin(async move {
                match caller
                    .call(RpcRequest::ReviewSaveRecord { record_json })
                    .await?
                {
                    RpcResponse::Unit => Ok(()),
                    other => Err(unexpected_rpc_response("Unit", other)),
                }
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn delete_record(
        &self,
        id: String,
        created_at: i64,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller
                .call(RpcRequest::ReviewDeleteRecord { id, created_at })
                .await?
            {
                RpcResponse::Bool(deleted) => Ok(deleted),
                other => Err(unexpected_rpc_response("Bool", other)),
            }
        })
    }

    fn load_all_records(&self) -> BoxFuture<'_, Result<Vec<ReviewRecord>, BackendError>> {
        self.call_json(RpcRequest::ReviewLoadAllRecords, "Vec<ReviewRecord>")
    }

    fn find_latest_record_for_target(
        &self,
        repo_id: String,
        submodule_path: Option<String>,
        target: ReviewTarget,
    ) -> BoxFuture<'_, Result<Option<ReviewRecord>, BackendError>> {
        match encode_rpc_json(&target) {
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

    fn load_bookmarks(&self) -> BoxFuture<'_, Result<Vec<BranchReviewBookmark>, BackendError>> {
        self.call_json(RpcRequest::ReviewLoadBookmarks, "Vec<BranchReviewBookmark>")
    }

    fn bookmark_for(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<Option<BranchReviewBookmark>, BackendError>> {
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
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        match encode_rpc_json(&bookmark) {
            Ok(bookmark_json) => Box::pin(async move {
                match caller
                    .call(RpcRequest::ReviewUpsertBookmark { bookmark_json })
                    .await?
                {
                    RpcResponse::Unit => Ok(()),
                    other => Err(unexpected_rpc_response("Unit", other)),
                }
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn remove_bookmark(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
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
                .await?
            {
                RpcResponse::Bool(removed) => Ok(removed),
                other => Err(unexpected_rpc_response("Bool", other)),
            }
        })
    }

    fn stats(&self) -> BoxFuture<'_, Result<ReviewStoreStats, BackendError>> {
        self.call_json(RpcRequest::ReviewStats, "ReviewStoreStats")
    }
}
