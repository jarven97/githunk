use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_backend::{ActivityBackend, BackendError, RepoBackend};
use githunk_git_types::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, CommitLineStats, FileChange,
    IncrementalHeaderScanOutcome, RepoActivityHeaderScan, RepoContext,
};
use githunk_remote_proto::{
    PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope, RpcError, RpcErrorCode, RpcRequest,
    RpcResponse, ServerCapabilities,
};

use githunk_remote_proto::convert::{
    activity_repo_entry_from_wire, branch_scope_to_wire, commit_detail_from_wire,
    file_change_from_wire, header_scan_outcome_from_wire, line_stats_from_wire,
    repo_context_from_wire, repo_context_to_wire,
};

/// Synchronous RPC transport implemented by native UDS/SSH clients,
/// wasm32 WebSocket bridges, and in-memory test loopbacks.
pub trait RpcTransport: Send + Sync {
    fn call(&self, request: RequestEnvelope) -> Result<ResponseEnvelope, BackendError>;
}

/// Shared RPC client wrapper managing monotonic request IDs and protocol handshakes.
#[derive(Clone)]
pub struct RemoteClient {
    transport: Arc<dyn RpcTransport>,
    next_id: Arc<AtomicU64>,
}

impl RemoteClient {
    pub fn new(transport: Arc<dyn RpcTransport>) -> Self {
        Self {
            transport,
            next_id: Arc::new(AtomicU64::new(1)),
        }
    }

    pub fn call(&self, request: RpcRequest) -> Result<RpcResponse, BackendError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let response = self.transport.call(RequestEnvelope { id, request })?;
        if response.id != id {
            return Err(BackendError::Transport(format!(
                "RPC response id mismatch: expected {id}, got {}",
                response.id
            )));
        }
        response.result.map_err(map_rpc_error)
    }

    pub fn handshake(
        &self,
        client_name: impl Into<String>,
        auth_token: Option<String>,
    ) -> Result<ServerCapabilities, BackendError> {
        match self.call(RpcRequest::Handshake {
            protocol_version: PROTOCOL_VERSION,
            client_name: client_name.into(),
            auth_token,
        })? {
            RpcResponse::Handshake(caps) => Ok(caps),
            other => Err(unexpected_response("Handshake", other)),
        }
    }

    pub fn ping(&self) -> Result<(), BackendError> {
        match self.call(RpcRequest::Ping)? {
            RpcResponse::Pong => Ok(()),
            other => Err(unexpected_response("Pong", other)),
        }
    }

    pub fn open_repo(&self, path: impl AsRef<Path>) -> Result<RepoContext, BackendError> {
        match self.call(RpcRequest::OpenRepo {
            path: path.as_ref().to_string_lossy().into_owned(),
        })? {
            RpcResponse::RepoOpened(ctx) => Ok(repo_context_from_wire(&ctx)),
            other => Err(unexpected_response("RepoOpened", other)),
        }
    }

    pub fn repo_backend(&self, context: RepoContext) -> RemoteRepoBackend {
        RemoteRepoBackend {
            client: self.clone(),
            context,
        }
    }

    pub fn activity_backend(&self) -> RemoteActivityBackend {
        RemoteActivityBackend {
            client: self.clone(),
        }
    }
}

/// Remote implementation of `RepoBackend` backed by `githunk-server`.
#[derive(Clone)]
pub struct RemoteRepoBackend {
    client: RemoteClient,
    context: RepoContext,
}

impl RemoteRepoBackend {
    fn repo_path(&self) -> String {
        self.context.work_dir.to_string_lossy().into_owned()
    }
}

impl RepoBackend for RemoteRepoBackend {
    fn context(&self) -> &RepoContext {
        &self.context
    }

    fn list_changes(&self) -> Result<Vec<FileChange>, BackendError> {
        match self.client.call(RpcRequest::ListChanges {
            repo_path: self.repo_path(),
        })? {
            RpcResponse::Changes(list) => Ok(list.into_iter().map(file_change_from_wire).collect()),
            other => Err(unexpected_response("Changes", other)),
        }
    }

    fn head_hex(&self) -> Result<Option<String>, BackendError> {
        match self.client.call(RpcRequest::HeadHex {
            repo_path: self.repo_path(),
        })? {
            RpcResponse::HeadHex(hex) => Ok(hex),
            other => Err(unexpected_response("HeadHex", other)),
        }
    }

    fn stage_file(&self, path: &Path) -> Result<(), BackendError> {
        match self.client.call(RpcRequest::StageFile {
            repo_path: self.repo_path(),
            relative_path: path.to_string_lossy().into_owned(),
        })? {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_response("Unit", other)),
        }
    }

    fn unstage_file(&self, path: &Path) -> Result<(), BackendError> {
        match self.client.call(RpcRequest::UnstageFile {
            repo_path: self.repo_path(),
            relative_path: path.to_string_lossy().into_owned(),
        })? {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_response("Unit", other)),
        }
    }

    fn commit(&self, message: &str) -> Result<(), BackendError> {
        match self.client.call(RpcRequest::Commit {
            repo_path: self.repo_path(),
            message: message.to_owned(),
        })? {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_response("Unit", other)),
        }
    }
}

/// Remote implementation of `ActivityBackend` backed by `githunk-server`.
#[derive(Clone)]
pub struct RemoteActivityBackend {
    client: RemoteClient,
}

impl ActivityBackend for RemoteActivityBackend {
    fn resolve_repositories(&self, roots: &[PathBuf]) -> Vec<ActivityRepoEntry> {
        let req = RpcRequest::ActivityResolveRepos {
            roots: roots
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
        };
        match self.client.call(req) {
            Ok(RpcResponse::ActivityRepos(entries)) => entries
                .into_iter()
                .map(activity_repo_entry_from_wire)
                .collect(),
            Ok(_) | Err(_) => Vec::new(),
        }
    }

    fn read_configured_user_emails(&self, repo_roots: &[PathBuf]) -> HashSet<String> {
        let req = RpcRequest::ActivityReadUserEmails {
            repo_roots: repo_roots
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
        };
        match self.client.call(req) {
            Ok(RpcResponse::UserEmails(emails)) => emails.into_iter().collect(),
            Ok(_) | Err(_) => HashSet::new(),
        }
    }

    fn scan_headers_incremental(
        &self,
        context: &RepoContext,
        scope: &ActivityBranchScope,
        use_mailmap: bool,
        cached: Option<&RepoActivityHeaderScan>,
    ) -> Result<IncrementalHeaderScanOutcome, BackendError> {
        let req = RpcRequest::ActivityScanHeadersIncremental {
            context: repo_context_to_wire(context),
            scope: branch_scope_to_wire(scope),
            use_mailmap,
            cached_fingerprint: cached.map(|c| c.refs_fingerprint),
        };
        match self.client.call(req)? {
            RpcResponse::HeaderScan(outcome) => Ok(header_scan_outcome_from_wire(outcome)),
            other => Err(unexpected_response("HeaderScan", other)),
        }
    }

    fn scan_line_stats_for_oids(
        &self,
        context: &RepoContext,
        oids: &[[u8; 20]],
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError> {
        let req = RpcRequest::ActivityScanLineStatsForOids {
            context: repo_context_to_wire(context),
            oids: oids.to_vec(),
        };
        match self.client.call(req)? {
            RpcResponse::LineStats(pairs) => Ok(pairs
                .into_iter()
                .map(|(oid, stats)| (oid, line_stats_from_wire(stats)))
                .collect()),
            other => Err(unexpected_response("LineStats", other)),
        }
    }

    fn scan_line_stats_since(
        &self,
        context: &RepoContext,
        scope: &ActivityBranchScope,
        since_ts: Option<i64>,
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError> {
        let req = RpcRequest::ActivityScanLineStatsSince {
            context: repo_context_to_wire(context),
            scope: branch_scope_to_wire(scope),
            since_ts,
        };
        match self.client.call(req)? {
            RpcResponse::LineStats(pairs) => Ok(pairs
                .into_iter()
                .map(|(oid, stats)| (oid, line_stats_from_wire(stats)))
                .collect()),
            other => Err(unexpected_response("LineStats", other)),
        }
    }

    fn load_commits_summary(
        &self,
        context: &RepoContext,
        oids: &[[u8; 20]],
        use_mailmap: bool,
    ) -> Result<Vec<ActivityCommitDetail>, BackendError> {
        let req = RpcRequest::ActivityLoadCommitsSummary {
            context: repo_context_to_wire(context),
            oids: oids.to_vec(),
            use_mailmap,
        };
        match self.client.call(req)? {
            RpcResponse::CommitsSummary(list) => {
                Ok(list.into_iter().map(commit_detail_from_wire).collect())
            }
            other => Err(unexpected_response("CommitsSummary", other)),
        }
    }
}

pub(crate) fn map_rpc_error(error: RpcError) -> BackendError {
    match error.code {
        RpcErrorCode::InvalidRequest | RpcErrorCode::InvalidPath => {
            BackendError::InvalidInput(error.message)
        }
        RpcErrorCode::ReadOnly | RpcErrorCode::Unauthorized => {
            BackendError::Unsupported(error.message)
        }
        RpcErrorCode::ProtocolMismatch | RpcErrorCode::Internal => {
            BackendError::Transport(error.message)
        }
        RpcErrorCode::NotFound | RpcErrorCode::GitError => BackendError::Git(error.message),
    }
}

fn unexpected_response(expected: &str, got: RpcResponse) -> BackendError {
    BackendError::Transport(format!("expected {expected} response, got {got:?}"))
}
