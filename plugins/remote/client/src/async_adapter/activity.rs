use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use githunk_backend::{AsyncActivityBackend, BackendError, BoxFuture};
use githunk_core::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, CommitLineStats,
    IncrementalHeaderScanOutcome, RepoContext,
};
use githunk_plugin_remote_proto::convert::{
    activity_repo_entry_from_wire, branch_scope_to_wire, commit_detail_from_wire,
    header_scan_outcome_from_wire, line_stats_from_wire, repo_context_to_wire,
};
use githunk_plugin_remote_proto::{RpcRequest, RpcResponse};

use super::{AsyncRpcCaller, unexpected_rpc_response};

/// Transport-agnostic asynchronous [`AsyncActivityBackend`] shared by native
/// SSH/UDS (`RemoteClient`) and browser WebSocket (`WebSocketRpcClient`) adapters.
#[derive(Clone)]
pub struct RpcAsyncActivityBackend<C: AsyncRpcCaller> {
    pub(crate) caller: C,
}

impl<C: AsyncRpcCaller> RpcAsyncActivityBackend<C> {
    fn map_line_stats(
        response: RpcResponse,
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError> {
        match response {
            RpcResponse::LineStats(pairs) => Ok(pairs
                .into_iter()
                .map(|(oid, stats)| (oid, line_stats_from_wire(stats)))
                .collect()),
            other => Err(unexpected_rpc_response("LineStats", other)),
        }
    }
}

impl<C: AsyncRpcCaller> AsyncActivityBackend for RpcAsyncActivityBackend<C> {
    fn resolve_repositories(&self, roots: Vec<PathBuf>) -> BoxFuture<'_, Vec<ActivityRepoEntry>> {
        let caller = self.caller.clone();
        let root_strings: Vec<String> = roots
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        Box::pin(async move {
            match caller
                .call_background(RpcRequest::ActivityResolveRepos {
                    roots: root_strings,
                })
                .await
            {
                Ok(RpcResponse::ActivityRepos(entries)) => entries
                    .into_iter()
                    .map(activity_repo_entry_from_wire)
                    .collect(),
                _ => Vec::new(),
            }
        })
    }

    fn read_configured_user_emails(
        &self,
        repo_roots: Vec<PathBuf>,
    ) -> BoxFuture<'_, HashSet<String>> {
        let caller = self.caller.clone();
        let root_strings: Vec<String> = repo_roots
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        Box::pin(async move {
            match caller
                .call_background(RpcRequest::ActivityReadUserEmails {
                    repo_roots: root_strings,
                })
                .await
            {
                Ok(RpcResponse::UserEmails(emails)) => emails.into_iter().collect(),
                _ => HashSet::new(),
            }
        })
    }

    fn scan_headers_incremental(
        &self,
        context: RepoContext,
        scope: ActivityBranchScope,
        use_mailmap: bool,
        cached_fingerprint: Option<u64>,
    ) -> BoxFuture<'_, Result<IncrementalHeaderScanOutcome, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller
                .call_background(RpcRequest::ActivityScanHeadersIncremental {
                    context: repo_context_to_wire(&context),
                    scope: branch_scope_to_wire(&scope),
                    use_mailmap,
                    cached_fingerprint,
                })
                .await?
            {
                RpcResponse::HeaderScan(outcome) => Ok(header_scan_outcome_from_wire(outcome)),
                other => Err(unexpected_rpc_response("HeaderScan", other)),
            }
        })
    }

    fn scan_line_stats_for_oids(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            let response = caller
                .call_background(RpcRequest::ActivityScanLineStatsForOids {
                    context: repo_context_to_wire(&context),
                    oids,
                })
                .await?;
            Self::map_line_stats(response)
        })
    }

    fn scan_line_stats_since(
        &self,
        context: RepoContext,
        scope: ActivityBranchScope,
        since_ts: Option<i64>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            let response = caller
                .call_background(RpcRequest::ActivityScanLineStatsSince {
                    context: repo_context_to_wire(&context),
                    scope: branch_scope_to_wire(&scope),
                    since_ts,
                })
                .await?;
            Self::map_line_stats(response)
        })
    }

    fn load_commits_summary(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
        use_mailmap: bool,
    ) -> BoxFuture<'_, Result<Vec<ActivityCommitDetail>, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller
                .call_background(RpcRequest::ActivityLoadCommitsSummary {
                    context: repo_context_to_wire(&context),
                    oids,
                    use_mailmap,
                })
                .await?
            {
                RpcResponse::CommitsSummary(details) => {
                    Ok(details.into_iter().map(commit_detail_from_wire).collect())
                }
                other => Err(unexpected_rpc_response("CommitsSummary", other)),
            }
        })
    }
}
