use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use githunk_backend::{ActivityBackend, BackendError, RepoBackend};
use githunk_git_core::{GitCli, LocalActivityBackend, LocalRepoBackend, RepoContextExt};
use githunk_git_types::RepoContext;
use githunk_remote_proto::{
    MAX_FRAME_SIZE, MAX_IN_FLIGHT, PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope, RpcError,
    RpcErrorCode, RpcRequest, RpcResponse, ServerCapabilities, WireRepoContext,
    canonicalize_within_root, validate_repo_relative_path, validate_root_path,
};

use githunk_remote_proto::convert::{
    activity_repo_entry_to_wire, branch_scope_from_wire, cached_scan_from_fingerprint,
    commit_detail_to_wire, file_change_to_wire, header_scan_outcome_to_wire, line_stats_to_wire,
    repo_context_from_wire, repo_context_to_wire,
};

/// Maximum frame payload accepted before a connection completes authentication.
pub const MAX_UNAUTH_FRAME_SIZE: usize = 64 * 1024;

#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub allowed_root: PathBuf,
    pub read_only: bool,
    pub auth_token: Option<String>,
    pub trust_repo_hooks: bool,
}

/// Per-connection authentication state shared safely across concurrent RPC tasks.
#[derive(Clone)]
pub struct SessionAuth {
    authenticated: Arc<AtomicBool>,
}

impl SessionAuth {
    pub fn new(initially_authenticated: bool) -> Self {
        Self {
            authenticated: Arc::new(AtomicBool::new(initially_authenticated)),
        }
    }

    pub fn is_authenticated(&self) -> bool {
        self.authenticated.load(Ordering::Acquire)
    }

    pub fn mark_authenticated(&self) {
        self.authenticated.store(true, Ordering::Release);
    }
}

#[derive(Clone)]
pub struct ServerState {
    config: Arc<ServerConfig>,
    cli: GitCli,
    activity: Arc<LocalActivityBackend>,
}

impl ServerState {
    pub fn new(config: ServerConfig) -> Self {
        let cli = if config.trust_repo_hooks {
            GitCli::default()
        } else {
            GitCli::restricted()
        };
        let activity = Arc::new(LocalActivityBackend::new(cli.clone()));
        Self {
            config: Arc::new(config),
            cli,
            activity,
        }
    }

    pub fn new_session(&self) -> SessionAuth {
        SessionAuth::new(self.config.auth_token.is_none())
    }

    pub fn capabilities(&self) -> ServerCapabilities {
        ServerCapabilities {
            protocol_version: PROTOCOL_VERSION,
            server_version: env!("CARGO_PKG_VERSION").to_owned(),
            read_only: self.config.read_only,
            compression_zstd: cfg!(all(not(target_family = "wasm"))),
            max_frame_size: MAX_FRAME_SIZE as u32,
            max_in_flight: MAX_IN_FLIGHT as u32,
        }
    }

    pub fn is_authorized(&self, token: Option<&str>) -> bool {
        match &self.config.auth_token {
            None => true,
            Some(expected) => token.is_some_and(|got| constant_time_eq(expected, got)),
        }
    }

    pub fn handle_request(
        &self,
        session: &SessionAuth,
        envelope: RequestEnvelope,
    ) -> ResponseEnvelope {
        let id = envelope.id;
        let result = self.dispatch(session, envelope.request);
        ResponseEnvelope { id, result }
    }

    fn dispatch(
        &self,
        session: &SessionAuth,
        request: RpcRequest,
    ) -> Result<RpcResponse, RpcError> {
        match &request {
            RpcRequest::Handshake { .. } | RpcRequest::Ping => {}
            _ if !session.is_authenticated() => {
                return Err(RpcError::new(
                    RpcErrorCode::Unauthorized,
                    "authentication required; send Handshake first",
                ));
            }
            _ => {}
        }

        match request {
            RpcRequest::Handshake {
                protocol_version,
                client_name: _,
                auth_token,
            } => {
                if protocol_version != PROTOCOL_VERSION {
                    return Err(RpcError::new(
                        RpcErrorCode::ProtocolMismatch,
                        format!(
                            "unsupported protocol version {protocol_version}, expected {PROTOCOL_VERSION}"
                        ),
                    ));
                }
                if !session.is_authenticated() && !self.is_authorized(auth_token.as_deref()) {
                    return Err(RpcError::new(
                        RpcErrorCode::Unauthorized,
                        "invalid or missing auth token",
                    ));
                }
                session.mark_authenticated();
                Ok(RpcResponse::Handshake(self.capabilities()))
            }
            RpcRequest::Ping => Ok(RpcResponse::Pong),
            RpcRequest::OpenRepo { path } => {
                let ctx = self.resolve_allowed_repo(&path)?;
                Ok(RpcResponse::RepoOpened(repo_context_to_wire(&ctx)))
            }
            RpcRequest::ListChanges { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let changes = backend.list_changes().map_err(map_backend_error)?;
                Ok(RpcResponse::Changes(
                    changes.into_iter().map(file_change_to_wire).collect(),
                ))
            }
            RpcRequest::HeadHex { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let head = backend.head_hex().map_err(map_backend_error)?;
                Ok(RpcResponse::HeadHex(head))
            }
            RpcRequest::StageFile {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend
                    .stage_file(Path::new(&relative_path))
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::UnstageFile {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend
                    .unstage_file(Path::new(&relative_path))
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::Commit { repo_path, message } => {
                self.ensure_writable()?;
                if message.trim().is_empty() {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        "commit message cannot be empty",
                    ));
                }
                let backend = self.open_repo_backend(&repo_path)?;
                backend.commit(&message).map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ActivityResolveRepos { roots } => {
                let mut resolved_roots = Vec::with_capacity(roots.len());
                for root in &roots {
                    resolved_roots.push(self.validate_and_canonicalize_dir(root)?);
                }
                let entries = self.activity.resolve_repositories(&resolved_roots);
                Ok(RpcResponse::ActivityRepos(
                    entries
                        .into_iter()
                        .map(activity_repo_entry_to_wire)
                        .collect(),
                ))
            }
            RpcRequest::ActivityReadUserEmails { repo_roots } => {
                let mut resolved_roots = Vec::with_capacity(repo_roots.len());
                for root in &repo_roots {
                    resolved_roots.push(self.validate_and_canonicalize_dir(root)?);
                }
                let mut emails: Vec<String> = self
                    .activity
                    .read_configured_user_emails(&resolved_roots)
                    .into_iter()
                    .collect();
                emails.sort();
                Ok(RpcResponse::UserEmails(emails))
            }
            RpcRequest::ActivityScanHeadersIncremental {
                context,
                scope,
                use_mailmap,
                cached_fingerprint,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let scope = branch_scope_from_wire(&scope);
                let cached = cached_fingerprint
                    .map(|fp| cached_scan_from_fingerprint(ctx.common_dir.clone(), fp));
                let outcome = self
                    .activity
                    .scan_headers_incremental(&ctx, &scope, use_mailmap, cached.as_ref())
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::HeaderScan(header_scan_outcome_to_wire(
                    outcome,
                )))
            }
            RpcRequest::ActivityScanLineStatsForOids { context, oids } => {
                let ctx = self.validate_wire_context(&context)?;
                let map = self
                    .activity
                    .scan_line_stats_for_oids(&ctx, &oids)
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::LineStats(
                    map.into_iter()
                        .map(|(oid, stats)| (oid, line_stats_to_wire(stats)))
                        .collect(),
                ))
            }
            RpcRequest::ActivityScanLineStatsSince {
                context,
                scope,
                since_ts,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let scope = branch_scope_from_wire(&scope);
                let map = self
                    .activity
                    .scan_line_stats_since(&ctx, &scope, since_ts)
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::LineStats(
                    map.into_iter()
                        .map(|(oid, stats)| (oid, line_stats_to_wire(stats)))
                        .collect(),
                ))
            }
            RpcRequest::ActivityLoadCommitsSummary {
                context,
                oids,
                use_mailmap,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let details = self
                    .activity
                    .load_commits_summary(&ctx, &oids, use_mailmap)
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::CommitsSummary(
                    details.into_iter().map(commit_detail_to_wire).collect(),
                ))
            }
        }
    }

    fn ensure_writable(&self) -> Result<(), RpcError> {
        if self.config.read_only {
            Err(RpcError::new(
                RpcErrorCode::ReadOnly,
                "server is running in read-only mode",
            ))
        } else {
            Ok(())
        }
    }

    fn validate_and_canonicalize_dir(&self, raw: &str) -> Result<PathBuf, RpcError> {
        validate_root_path(raw).map_err(map_path_error)?;
        canonicalize_within_root(&self.config.allowed_root, Path::new(raw)).map_err(map_path_error)
    }

    fn resolve_allowed_repo(&self, raw: &str) -> Result<RepoContext, RpcError> {
        let canonical = self.validate_and_canonicalize_dir(raw)?;
        let ctx = RepoContext::open(&canonical)
            .map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("cannot open repo: {e}")))?;
        canonicalize_within_root(&self.config.allowed_root, &ctx.work_dir)
            .map_err(map_path_error)?;
        Ok(ctx)
    }

    fn open_repo_backend(&self, raw: &str) -> Result<LocalRepoBackend, RpcError> {
        let ctx = self.resolve_allowed_repo(raw)?;
        Ok(LocalRepoBackend::new(ctx, self.cli.clone()))
    }

    fn validate_wire_context(&self, wire: &WireRepoContext) -> Result<RepoContext, RpcError> {
        let _ = self.validate_and_canonicalize_dir(&wire.work_dir)?;
        let _ = self.validate_and_canonicalize_dir(&wire.git_dir)?;
        let _ = self.validate_and_canonicalize_dir(&wire.common_dir)?;
        Ok(repo_context_from_wire(wire))
    }
}

fn map_backend_error(error: BackendError) -> RpcError {
    match error {
        BackendError::InvalidInput(msg) => RpcError::new(RpcErrorCode::InvalidRequest, msg),
        BackendError::Unsupported(msg) => RpcError::new(RpcErrorCode::InvalidRequest, msg),
        BackendError::Git(msg) => RpcError::new(RpcErrorCode::GitError, msg),
        BackendError::Io(msg) => RpcError::new(RpcErrorCode::Internal, msg),
        BackendError::Transport(msg) => RpcError::new(RpcErrorCode::Internal, msg),
    }
}

fn map_path_error(error: githunk_remote_proto::PathSafetyError) -> RpcError {
    RpcError::new(RpcErrorCode::InvalidPath, error.to_string())
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
