use githunk_backend::{
    AsyncRepoReadService, BackendError, BoxFuture, CommitLineStats, GitUserIdentity,
    RangeAuthorSummary,
};
use githunk_core::{
    CommitHistory, CommitPair, CommitPatchKind, ConflictStages, FileChange, FileDiff,
    HistoryVisibility, LocalRefsSnapshot, RemoteAndTagRefsSnapshot, RepoBadgeStatus, RepoContext,
    RepoFilePreview, RepoSnapshot, RepoSummary, ResolvedRepoTarget, SnapshotRefreshTimings,
    WatchScope, oid_hex,
};
use githunk_remote_proto::convert::{
    conflict_stages_from_wire, file_change_from_wire, line_stats_from_wire, repo_context_to_wire,
    repo_summary_from_wire,
};
use githunk_remote_proto::{RpcRequest, RpcResponse};
use std::collections::HashMap;
use std::path::PathBuf;

use super::*;

impl<C: AsyncRpcCaller> AsyncRepoReadService for RpcAsyncGitService<C> {
    fn discover_repos(&self) -> BoxFuture<'_, Result<Vec<RepoSummary>, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller.call(RpcRequest::DiscoverRepos).await? {
                RpcResponse::DiscoveredRepos(repos) => {
                    Ok(repos.into_iter().map(repo_summary_from_wire).collect())
                }
                other => Err(unexpected_rpc_response("DiscoveredRepos", other)),
            }
        })
    }

    fn discover_workspace_repositories(
        &self,
        root: PathBuf,
    ) -> BoxFuture<'_, Result<Vec<PathBuf>, BackendError>> {
        self.call_paths(RpcRequest::DiscoverWorkspaceRepos {
            root: root.to_string_lossy().into_owned(),
        })
    }

    fn resolve_repository_target(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<ResolvedRepoTarget, BackendError>> {
        self.call_bytes(
            RpcRequest::ResolveRepoTarget {
                path: path.to_string_lossy().into_owned(),
            },
            "ResolvedRepoTarget",
        )
    }

    fn open_repo_context(&self, path: PathBuf) -> BoxFuture<'_, Result<RepoContext, BackendError>> {
        let caller = self.caller.clone();
        let path_str = path.to_string_lossy().into_owned();
        Box::pin(async move { rpc_open_repo(&caller, path_str).await })
    }

    fn load_snapshot_head_only(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadSnapshotHeadOnly {
                path: path.to_string_lossy().into_owned(),
            },
            "RepoSnapshot",
        )
    }

    fn load_local_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<LocalRefsSnapshot, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadLocalRefs {
                context: repo_context_to_wire(&context),
            },
            "LocalRefsSnapshot",
        )
    }

    fn load_remote_and_tag_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<RemoteAndTagRefsSnapshot, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadRemoteAndTagRefs {
                context: repo_context_to_wire(&context),
            },
            "RemoteAndTagRefsSnapshot",
        )
    }

    fn load_working_tree_snapshot(
        &self,
        snapshot: RepoSnapshot,
        scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        match encode_rpc_payload(&snapshot) {
            Ok(snapshot_bytes) => self.call_bytes(
                RpcRequest::LoadWorkingTreeSnapshot {
                    snapshot_bytes,
                    scan_other_worktrees,
                },
                "RepoSnapshot",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_snapshot_with_parents(
        &self,
        path: PathBuf,
        parent_stack: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        self.call_bytes(
            RpcRequest::LoadSnapshotWithParents {
                path: path.to_string_lossy().into_owned(),
                parent_stack: parent_stack
                    .into_iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect(),
            },
            "RepoSnapshotWithTimings",
        )
    }

    fn refresh_snapshot_scoped(
        &self,
        previous: RepoSnapshot,
        scope: WatchScope,
        scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        match encode_rpc_payload(&previous) {
            Ok(previous_bytes) => self.call_bytes(
                RpcRequest::RefreshSnapshotScoped {
                    previous_bytes,
                    scope_bits: scope.bits(),
                    scan_other_worktrees,
                },
                "RepoSnapshotWithTimings",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn git_metadata_stamp(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<u64>, BackendError>> {
        self.call_optional_u64(RpcRequest::GitMetadataStamp {
            context: repo_context_to_wire(&context),
        })
    }

    fn git_index_and_metadata_stamp(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<u64>, BackendError>> {
        self.call_optional_u64(RpcRequest::GitIndexAndMetadataStamp {
            context: repo_context_to_wire(&context),
        })
    }

    fn inspect_repo_badge_status(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoBadgeStatus, BackendError>> {
        self.call_bytes(
            RpcRequest::InspectRepoBadgeStatus {
                path: path.to_string_lossy().into_owned(),
            },
            "RepoBadgeStatus",
        )
    }

    fn load_history_first_page_fast(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            rpc_load_history(
                &caller,
                repo_path,
                Some(head),
                Some(limit),
                visibility,
                true,
            )
            .await
        })
    }

    fn load_history_page_with_visibility(
        &self,
        context: RepoContext,
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            rpc_load_history(&caller, repo_path, None, Some(limit), visibility, false).await
        })
    }

    fn load_history_with_visibility(
        &self,
        context: RepoContext,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            rpc_load_history(&caller, repo_path, None, None, visibility, false).await
        })
    }

    fn load_history_at_head_with_visibility(
        &self,
        context: RepoContext,
        head: [u8; 20],
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            rpc_load_history(&caller, repo_path, Some(head), None, visibility, false).await
        })
    }

    fn load_history_page_at_head(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            rpc_load_history(
                &caller,
                repo_path,
                Some(head),
                Some(limit),
                visibility,
                false,
            )
            .await
        })
    }

    fn load_commit_files(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let oid_str = oid_hex(&oid);
        Box::pin(async move {
            match call_logged(
                &caller,
                RpcRequest::CommitChanges {
                    repo_path,
                    oid: oid_str,
                },
            )
            .await?
            {
                RpcResponse::Changes(list) => {
                    Ok(list.into_iter().map(file_change_from_wire).collect())
                }
                other => Err(unexpected_rpc_response("Changes", other)),
            }
        })
    }

    fn load_commit_pair_files(
        &self,
        context: RepoContext,
        pair: CommitPair,
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let base_oid = oid_hex(&pair.base);
        let target_oid = oid_hex(&pair.target);
        Box::pin(async move {
            match call_logged(
                &caller,
                RpcRequest::CommitPairChanges {
                    repo_path,
                    base_oid,
                    target_oid,
                },
            )
            .await?
            {
                RpcResponse::Changes(list) => {
                    Ok(list.into_iter().map(file_change_from_wire).collect())
                }
                other => Err(unexpected_rpc_response("Changes", other)),
            }
        })
    }

    fn commit_worktree_files(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        self.call_bytes(
            RpcRequest::CommitWorktreeFiles {
                context: repo_context_to_wire(&context),
                oid,
            },
            "Vec<FileChange>",
        )
    }

    fn load_commit_patch(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        kind: CommitPatchKind,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        match encode_rpc_payload(&kind) {
            Ok(kind_bytes) => self.call_text(RpcRequest::LoadCommitPatch {
                context: repo_context_to_wire(&context),
                oid,
                kind_bytes,
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_commit_body(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::LoadCommitBody {
            context: repo_context_to_wire(&context),
            oid,
        })
    }

    fn load_worktree_file_diffs(
        &self,
        context: RepoContext,
        changes: Vec<FileChange>,
        staged: bool,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        if changes.is_empty() {
            return Box::pin(async { Ok(Vec::new()) });
        }
        match encode_rpc_payload(&changes) {
            Ok(changes_bytes) => self.call_bytes(
                RpcRequest::LoadWorktreeFileDiffs {
                    context: repo_context_to_wire(&context),
                    changes_bytes,
                    staged,
                },
                "Vec<FileDiff>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_commit_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        if changes.is_empty() {
            return Box::pin(async { Ok(Vec::new()) });
        }
        match encode_rpc_payload(&changes) {
            Ok(changes_bytes) => self.call_bytes(
                RpcRequest::LoadCommitFileDiffs {
                    context: repo_context_to_wire(&context),
                    oid,
                    changes_bytes,
                },
                "Vec<FileDiff>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_commit_pair_file_diffs(
        &self,
        context: RepoContext,
        pair: CommitPair,
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        if changes.is_empty() {
            return Box::pin(async { Ok(Vec::new()) });
        }
        match encode_rpc_payload(&changes) {
            Ok(changes_bytes) => self.call_bytes(
                RpcRequest::LoadCommitPairFileDiffs {
                    context: repo_context_to_wire(&context),
                    base_oid: pair.base,
                    target_oid: pair.target,
                    changes_bytes,
                },
                "Vec<FileDiff>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_commit_worktree_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        if changes.is_empty() {
            return Box::pin(async { Ok(Vec::new()) });
        }
        match encode_rpc_payload(&changes) {
            Ok(changes_bytes) => self.call_bytes(
                RpcRequest::LoadCommitWorktreeFileDiffs {
                    context: repo_context_to_wire(&context),
                    oid,
                    changes_bytes,
                },
                "Vec<FileDiff>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_submodule_conflict_diff(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<Option<FileDiff>, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadSubmoduleConflictDiff {
                context: repo_context_to_wire(&context),
                relative_path: githunk_util::path::to_posix_path_string(&path),
            },
            "Option<FileDiff>",
        )
    }

    fn load_conflict_stages(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<ConflictStages, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let relative_path = githunk_util::path::to_posix_path_string(&path);
        Box::pin(async move {
            match call_logged(
                &caller,
                RpcRequest::ConflictStages {
                    repo_path,
                    relative_path,
                },
            )
            .await?
            {
                RpcResponse::ConflictStages(stages) => Ok(conflict_stages_from_wire(stages)),
                other => Err(unexpected_rpc_response("ConflictStages", other)),
            }
        })
    }

    fn load_repo_file_content(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoFilePreview, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadRepoFileContent {
                context: repo_context_to_wire(&context),
                relative_path: githunk_util::path::to_posix_path_string(&path),
            },
            "RepoFilePreview",
        )
    }

    fn list_repository_files(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Vec<PathBuf>, BackendError>> {
        self.call_paths(RpcRequest::ListRepositoryFiles {
            context: repo_context_to_wire(&context),
        })
    }

    fn head_commit_message(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::HeadCommitMessage {
            context: repo_context_to_wire(&context),
        })
    }

    fn load_commit_template(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::LoadCommitTemplate {
            context: repo_context_to_wire(&context),
        })
    }

    fn load_merge_message(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::LoadMergeMessage {
            context: repo_context_to_wire(&context),
        })
    }

    fn read_git_user_identity(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<GitUserIdentity, BackendError>> {
        self.call_bytes(
            RpcRequest::ReadGitUserIdentity {
                context: repo_context_to_wire(&context),
            },
            "GitUserIdentity",
        )
    }

    fn resolve_head_hex(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move { rpc_head_hex(&caller, repo_path).await })
    }

    fn resolve_ref_hex(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::ResolveRefHex {
            context: repo_context_to_wire(&context),
            reference,
        })
    }

    fn tag_annotation(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::TagAnnotation {
            context: repo_context_to_wire(&context),
            tag,
        })
    }

    fn merge_base_oid(
        &self,
        context: RepoContext,
        left: String,
        right: String,
    ) -> BoxFuture<'_, Result<Option<[u8; 20]>, BackendError>> {
        self.call_optional_oid(RpcRequest::MergeBaseOid {
            context: repo_context_to_wire(&context),
            left,
            right,
        })
    }

    fn is_ancestor_oid(
        &self,
        context: RepoContext,
        ancestor: [u8; 20],
        descendant: [u8; 20],
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.call_bool(RpcRequest::IsAncestorOid {
            context: repo_context_to_wire(&context),
            ancestor,
            descendant,
        })
    }

    fn load_range_author_summary(
        &self,
        context: RepoContext,
        base_oid: [u8; 20],
        target_oid: [u8; 20],
        use_mailmap: bool,
    ) -> BoxFuture<'_, Result<RangeAuthorSummary, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadRangeAuthorSummary {
                context: repo_context_to_wire(&context),
                base_oid,
                target_oid,
                use_mailmap,
            },
            "RangeAuthorSummary",
        )
    }

    fn scan_repo_line_stats_for_oids(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        let caller = self.caller.clone();
        let wire_ctx = repo_context_to_wire(&context);
        Box::pin(async move {
            match call_logged(
                &caller,
                RpcRequest::ActivityScanLineStatsForOids {
                    context: wire_ctx,
                    oids,
                },
            )
            .await?
            {
                RpcResponse::LineStats(pairs) => Ok(pairs
                    .into_iter()
                    .map(|(oid, stats)| (oid, line_stats_from_wire(stats)))
                    .collect()),
                other => Err(unexpected_rpc_response("LineStats", other)),
            }
        })
    }

    fn repo_has_remotes(&self, context: RepoContext) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.call_bool(RpcRequest::RepoHasRemotes {
            context: repo_context_to_wire(&context),
        })
    }

    fn repo_has_fetchable_submodules(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.call_bool(RpcRequest::RepoHasFetchableSubmodules {
            context: repo_context_to_wire(&context),
        })
    }

    fn repo_uses_git_lfs(&self, context: RepoContext) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.call_bool(RpcRequest::RepoUsesGitLfs {
            context: repo_context_to_wire(&context),
        })
    }

    fn is_git_lfs_available(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.call_bool(RpcRequest::IsGitLfsAvailable {
            context: repo_context_to_wire(&context),
        })
    }
}
