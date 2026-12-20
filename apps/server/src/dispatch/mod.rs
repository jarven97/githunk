mod full_parity;
mod host;
mod terminal;
mod validation;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use githunk_backend::{ActivityBackend, RepoBackend};
use githunk_git_core::{GitCli, LocalActivityBackend, LocalRepoBackend, RepoContextExt};
use githunk_git_types::{CommitLineStats, CommitPair, FileDiffData, RepoContext, RepoSummary};
use githunk_plugin_remote_proto::{
    MAX_FRAME_SIZE, MAX_IN_FLIGHT, PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope, RpcError,
    RpcErrorCode, RpcRequest, RpcResponse, ServerCapabilities, WireBatchFileDiffTarget,
    WireRepoContext, canonicalize_within_root, validate_repo_relative_path, validate_root_path,
};
use githunk_plugin_review_ledger::LocalReviewStore;

use githunk_plugin_remote_proto::convert::{
    activity_repo_entry_to_wire, branch_scope_from_wire, cached_scan_from_fingerprint,
    commit_detail_to_wire, commit_history_to_wire, commit_summary_to_wire, conflict_stages_to_wire,
    file_change_to_wire, file_diff_data_to_wire, header_scan_outcome_to_wire,
    history_visibility_from_wire, line_stats_to_wire, pull_mode_from_wire, ref_info_to_wire,
    reflog_entry_to_wire, repo_context_to_wire, repo_summary_to_wire, reset_mode_from_wire,
    stash_entry_to_wire, submodule_info_to_wire, worktree_info_to_wire,
};

use self::host::{open_path_in_editor_on_host, reveal_path_on_host};
use self::validation::{
    constant_time_eq, map_backend_error, map_path_error, parse_oid_hex, validate_json_object,
    validate_ref_arg,
};

/// Maximum frame payload accepted before a connection completes authentication.
pub const MAX_UNAUTH_FRAME_SIZE: usize = 64 * 1024;
const MAX_DISCOVERED_REPOS: usize = 32;
const MAX_ACTIVITY_CACHE_REPOS: usize = 16;
const MAX_BATCH_DIFF_TARGETS: usize = 256;

#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub allowed_root: Option<PathBuf>,
    pub read_only: bool,
    pub auth_token: Option<String>,
    pub trust_repo_hooks: bool,
    pub allow_terminal: bool,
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

/// Bounded in-memory LRU cache of per-repository activity line stats so repeated
/// `ActivityScanLineStatsForOids` requests avoid re-reading disk on every call.
#[derive(Default)]
struct ActivityLineStatsLru {
    order: VecDeque<PathBuf>,
    entries: HashMap<PathBuf, HashMap<[u8; 20], CommitLineStats>>,
}

impl ActivityLineStatsLru {
    fn get_or_load(
        &mut self,
        cache_dir: &Path,
        common_dir: &Path,
    ) -> HashMap<[u8; 20], CommitLineStats> {
        if let Some(existing) = self.entries.get(common_dir).cloned() {
            self.touch(common_dir);
            return existing;
        }
        let loaded = crate::storage::load_line_stats_cache(cache_dir, common_dir);
        self.insert(common_dir.to_path_buf(), loaded.clone());
        loaded
    }

    fn insert(&mut self, common_dir: PathBuf, map: HashMap<[u8; 20], CommitLineStats>) {
        if self.entries.contains_key(&common_dir) {
            self.entries.insert(common_dir.clone(), map);
            self.touch(&common_dir);
            return;
        }
        while self.entries.len() >= MAX_ACTIVITY_CACHE_REPOS {
            if let Some(evicted) = self.order.pop_front() {
                self.entries.remove(&evicted);
            } else {
                break;
            }
        }
        self.order.push_back(common_dir.clone());
        self.entries.insert(common_dir, map);
    }

    fn touch(&mut self, common_dir: &Path) {
        if let Some(pos) = self.order.iter().position(|p| p == common_dir)
            && let Some(key) = self.order.remove(pos)
        {
            self.order.push_back(key);
        }
    }
}

/// Short cooldown window preventing multi-tab / multi-client background fetch
/// stampedes against the same repository on `githunk-server`.
const BG_FETCH_COOLDOWN: Duration = Duration::from_secs(5);

#[derive(Default)]
struct BgFetchSlot {
    in_flight: bool,
    last_completed: Option<Instant>,
}

struct BgFetchGuard {
    state: Arc<Mutex<HashMap<PathBuf, BgFetchSlot>>>,
    key: PathBuf,
    succeeded: bool,
}

impl Drop for BgFetchGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = self.state.lock() {
            let slot = map.entry(self.key.clone()).or_default();
            slot.in_flight = false;
            if self.succeeded {
                slot.last_completed = Some(Instant::now());
            }
        }
    }
}

#[derive(Clone)]
pub struct ServerState {
    config: Arc<ServerConfig>,
    cli: GitCli,
    activity: Arc<LocalActivityBackend>,
    review_store: Arc<LocalReviewStore>,
    data_dir: Arc<PathBuf>,
    line_stats_lru: Arc<Mutex<ActivityLineStatsLru>>,
    workspaces_write_lock: Arc<Mutex<()>>,
    bg_fetch_state: Arc<Mutex<HashMap<PathBuf, BgFetchSlot>>>,
    repo_write_locks: Arc<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>>,
}

impl ServerState {
    pub fn new(config: ServerConfig) -> Self {
        let cli = if config.trust_repo_hooks {
            GitCli::default()
        } else {
            GitCli::restricted()
        };
        let activity = Arc::new(LocalActivityBackend::new(cli.clone()));
        let data_dir = crate::storage::default_data_dir();
        let review_store = Arc::new(LocalReviewStore::new(data_dir.join("reviews")));
        Self {
            config: Arc::new(config),
            cli,
            activity,
            review_store,
            data_dir: Arc::new(data_dir),
            line_stats_lru: Arc::new(Mutex::new(ActivityLineStatsLru::default())),
            workspaces_write_lock: Arc::new(Mutex::new(())),
            bg_fetch_state: Arc::new(Mutex::new(HashMap::new())),
            repo_write_locks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Returns the per-repository write mutex keyed by canonical `common_dir`.
    /// Mutating Git RPCs targeting the same repository (including linked
    /// worktrees) serialize on this mutex, while read-only RPCs and writes to
    /// unrelated repositories run concurrently.
    pub(super) fn repo_write_lock(&self, common_dir: &Path) -> Arc<Mutex<()>> {
        let mut map = self
            .repo_write_locks
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        Arc::clone(
            map.entry(common_dir.to_path_buf())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    /// Optimistic concurrency guard for conflict resolution: verifies the
    /// target path still has unmerged entries in the Git index before writing
    /// and staging, preventing a stale session from clobbering a resolution
    /// already completed or aborted by another client.
    pub(super) fn ensure_path_is_unmerged(
        &self,
        ctx: &RepoContext,
        relative_path: &str,
    ) -> Result<(), RpcError> {
        let out = self
            .cli
            .output_unchecked(
                &ctx.work_dir,
                &["ls-files", "-u", "--", relative_path],
                None,
            )
            .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            return Err(RpcError::new(
                RpcErrorCode::GitError,
                if stderr.is_empty() {
                    format!("failed to verify conflict state for {relative_path}")
                } else {
                    stderr
                },
            ));
        }
        if out.stdout.is_empty() {
            return Err(RpcError::new(
                RpcErrorCode::GitError,
                format!(
                    "Conflict for '{relative_path}' was already resolved or aborted in another session. Refresh to view the latest state."
                ),
            ));
        }
        Ok(())
    }

    /// Attempts to claim the per-repo background fetch single-flight slot.
    /// Returns `None` when another background fetch is already running for the
    /// same `common_dir` or one completed within `BG_FETCH_COOLDOWN`.
    fn try_acquire_bg_fetch(&self, common_dir: &Path) -> Option<BgFetchGuard> {
        let mut map = self.bg_fetch_state.lock().ok()?;
        let slot = map.entry(common_dir.to_path_buf()).or_default();
        if slot.in_flight {
            return None;
        }
        if let Some(last) = slot.last_completed
            && last.elapsed() < BG_FETCH_COOLDOWN
        {
            return None;
        }
        slot.in_flight = true;
        Some(BgFetchGuard {
            state: Arc::clone(&self.bg_fetch_state),
            key: common_dir.to_path_buf(),
            succeeded: false,
        })
    }

    #[cfg(test)]
    pub fn with_data_dir(mut self, data_dir: PathBuf) -> Self {
        self.review_store = Arc::new(LocalReviewStore::new(data_dir.join("reviews")));
        self.data_dir = Arc::new(data_dir);
        self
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

        let repo_write_lock_arc = if let Some(repo_path) = mutating_repo_path(&request) {
            self.ensure_writable()?;
            let ctx = self.resolve_allowed_repo(repo_path)?;
            Some(self.repo_write_lock(&ctx.common_dir))
        } else {
            None
        };
        let _repo_write_guard = repo_write_lock_arc
            .as_ref()
            .map(|lock| lock.lock().unwrap_or_else(|e| e.into_inner()));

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
            RpcRequest::DiscoverRepos => {
                let repos = self.discover_repos_under_root();
                Ok(RpcResponse::DiscoveredRepos(
                    repos.into_iter().map(repo_summary_to_wire).collect(),
                ))
            }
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
            RpcRequest::ListRefs { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let refs = backend.list_refs().map_err(map_backend_error)?;
                Ok(RpcResponse::Refs(
                    refs.into_iter().map(ref_info_to_wire).collect(),
                ))
            }
            RpcRequest::ListStashes { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let stashes = backend.list_stashes().map_err(map_backend_error)?;
                Ok(RpcResponse::Stashes(
                    stashes.into_iter().map(stash_entry_to_wire).collect(),
                ))
            }
            RpcRequest::ListWorktrees { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let worktrees = backend.list_worktrees().map_err(map_backend_error)?;
                Ok(RpcResponse::Worktrees(
                    worktrees.into_iter().map(worktree_info_to_wire).collect(),
                ))
            }
            RpcRequest::ListSubmodules { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let submodules = backend.list_submodules().map_err(map_backend_error)?;
                Ok(RpcResponse::Submodules(
                    submodules.into_iter().map(submodule_info_to_wire).collect(),
                ))
            }
            RpcRequest::ListCommits { repo_path, limit } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let commits = backend
                    .list_commits(limit as usize)
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::Commits(
                    commits.into_iter().map(commit_summary_to_wire).collect(),
                ))
            }
            RpcRequest::FileDiff {
                repo_path,
                relative_path,
                staged,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let backend = self.open_repo_backend(&repo_path)?;
                let diff = backend
                    .file_diff(Path::new(&relative_path), staged)
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::FileDiff(file_diff_data_to_wire(diff)))
            }
            RpcRequest::CommitChanges { repo_path, oid } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let changes = backend.commit_changes(&oid).map_err(map_backend_error)?;
                Ok(RpcResponse::Changes(
                    changes.into_iter().map(file_change_to_wire).collect(),
                ))
            }
            RpcRequest::CommitFileDiff {
                repo_path,
                oid,
                relative_path,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let backend = self.open_repo_backend(&repo_path)?;
                let diff = backend
                    .commit_file_diff(&oid, Path::new(&relative_path))
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::FileDiff(file_diff_data_to_wire(diff)))
            }
            RpcRequest::BatchFileDiffs { repo_path, targets } => {
                if targets.len() > MAX_BATCH_DIFF_TARGETS {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        format!(
                            "batch diff target count {} exceeds limit {MAX_BATCH_DIFF_TARGETS}",
                            targets.len()
                        ),
                    ));
                }
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let backend = LocalRepoBackend::new(ctx.clone(), self.cli.clone());
                let mut diffs = Vec::with_capacity(targets.len());
                for target in targets {
                    let diff = match target {
                        WireBatchFileDiffTarget::Worktree {
                            relative_path,
                            staged,
                        } => {
                            validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                            backend
                                .file_diff(Path::new(&relative_path), staged)
                                .map_err(map_backend_error)?
                        }
                        WireBatchFileDiffTarget::Commit { oid, relative_path } => {
                            validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                            backend
                                .commit_file_diff(&oid, Path::new(&relative_path))
                                .map_err(map_backend_error)?
                        }
                        WireBatchFileDiffTarget::CommitPair {
                            base_oid,
                            target_oid,
                            relative_path,
                        } => {
                            validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                            let _ = parse_oid_hex(&base_oid, "base_oid")?;
                            let _ = parse_oid_hex(&target_oid, "target_oid")?;
                            build_commit_pair_file_diff(
                                &self.cli,
                                &ctx.work_dir,
                                &base_oid,
                                &target_oid,
                                relative_path,
                            )
                        }
                    };
                    diffs.push(file_diff_data_to_wire(diff));
                }
                Ok(RpcResponse::BatchFileDiffs(diffs))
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
            RpcRequest::DiscardFile {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend
                    .discard_file(Path::new(&relative_path))
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CheckoutRef {
                repo_path,
                ref_name,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&ref_name, "ref name")?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend
                    .checkout_ref(ref_name.trim())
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
                let cache_dir = crate::storage::activity_cache_dir(&self.data_dir);
                let mut cached = {
                    let mut lru = self
                        .line_stats_lru
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    lru.get_or_load(&cache_dir, &ctx.common_dir)
                };
                let missing: Vec<[u8; 20]> = oids
                    .iter()
                    .copied()
                    .filter(|oid| !cached.contains_key(oid))
                    .collect();
                if !missing.is_empty() {
                    let scanned = self
                        .activity
                        .scan_line_stats_for_oids(&ctx, &missing)
                        .map_err(map_backend_error)?;
                    if !scanned.is_empty() {
                        let mut lru = self
                            .line_stats_lru
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        let mut latest = lru.get_or_load(&cache_dir, &ctx.common_dir);
                        latest.extend(scanned);
                        if !self.config.read_only {
                            let _ = crate::storage::save_line_stats_cache(
                                &cache_dir,
                                &ctx.common_dir,
                                &latest,
                            );
                        }
                        cached = latest.clone();
                        lru.insert(ctx.common_dir.clone(), latest);
                    }
                }
                let results = oids
                    .into_iter()
                    .filter_map(|oid| cached.get(&oid).map(|s| (oid, line_stats_to_wire(*s))))
                    .collect();
                Ok(RpcResponse::LineStats(results))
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
                if !self.config.read_only && !map.is_empty() {
                    let cache_dir = crate::storage::activity_cache_dir(&self.data_dir);
                    let mut lru = self
                        .line_stats_lru
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let mut cached = lru.get_or_load(&cache_dir, &ctx.common_dir);
                    cached.extend(map.iter().map(|(&oid, &stats)| (oid, stats)));
                    let _ =
                        crate::storage::save_line_stats_cache(&cache_dir, &ctx.common_dir, &cached);
                    lru.insert(ctx.common_dir.clone(), cached);
                }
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
            RpcRequest::LoadSettings => {
                let path = crate::storage::settings_path(&self.data_dir);
                let doc = crate::storage::read_optional_utf8(&path).map_err(|e| {
                    RpcError::new(RpcErrorCode::Internal, format!("read settings failed: {e}"))
                })?;
                Ok(RpcResponse::JsonDocument(doc))
            }
            RpcRequest::SaveSettings { json } => {
                self.ensure_writable()?;
                validate_json_object(&json, "settings")?;
                let path = crate::storage::settings_path(&self.data_dir);
                crate::storage::write_atomic_bytes(&path, json.as_bytes()).map_err(|e| {
                    RpcError::new(RpcErrorCode::Internal, format!("save settings failed: {e}"))
                })?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::LoadKeymap => {
                let path = crate::storage::keymap_path(&self.data_dir);
                let doc = crate::storage::read_optional_utf8(&path).map_err(|e| {
                    RpcError::new(RpcErrorCode::Internal, format!("read keymap failed: {e}"))
                })?;
                Ok(RpcResponse::JsonDocument(doc))
            }
            RpcRequest::SaveKeymap { json } => {
                self.ensure_writable()?;
                validate_json_object(&json, "keymap")?;
                let path = crate::storage::keymap_path(&self.data_dir);
                crate::storage::write_atomic_bytes(&path, json.as_bytes()).map_err(|e| {
                    RpcError::new(RpcErrorCode::Internal, format!("save keymap failed: {e}"))
                })?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::LoadWorkspaces => {
                let path = crate::storage::workspaces_path(&self.data_dir);
                let raw = crate::storage::read_optional_utf8(&path).map_err(|e| {
                    RpcError::new(
                        RpcErrorCode::Internal,
                        format!("read workspaces failed: {e}"),
                    )
                })?;
                let result = match (raw, self.config.allowed_root.as_deref()) {
                    (Some(text), Some(root)) => Some(
                        crate::storage::filter_workspaces_json_within_root(&text, root)
                            .map_err(|e| RpcError::new(RpcErrorCode::Internal, e))?,
                    ),
                    (raw, None) => raw,
                    (None, Some(_)) => None,
                };
                Ok(RpcResponse::JsonDocument(result))
            }
            RpcRequest::SaveWorkspaces { json } => {
                self.ensure_writable()?;
                let path = crate::storage::workspaces_path(&self.data_dir);
                let _guard = self
                    .workspaces_write_lock
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let payload = if let Some(root) = self.config.allowed_root.as_deref() {
                    let existing = crate::storage::read_optional_utf8(&path).map_err(|e| {
                        RpcError::new(
                            RpcErrorCode::Internal,
                            format!("read workspaces failed: {e}"),
                        )
                    })?;
                    crate::storage::merge_workspaces_json_within_root(
                        existing.as_deref(),
                        &json,
                        root,
                    )
                    .map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, e))?
                } else {
                    validate_json_object(&json, "workspaces")?;
                    json
                };
                crate::storage::write_atomic_bytes(&path, payload.as_bytes()).map_err(|e| {
                    RpcError::new(
                        RpcErrorCode::Internal,
                        format!("save workspaces failed: {e}"),
                    )
                })?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::Fetch { repo_path } => {
                self.ensure_writable()?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend.fetch(false).map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::FetchBackground {
                repo_path,
                timeout_secs,
            } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let Some(mut guard) = self.try_acquire_bg_fetch(&ctx.common_dir) else {
                    return Ok(RpcResponse::Unit);
                };
                let repo_lock = self.repo_write_lock(&ctx.common_dir);
                let _write_guard = repo_lock.lock().unwrap_or_else(|e| e.into_inner());
                let timeout = Duration::from_secs(timeout_secs.unwrap_or(45).clamp(5, 300));
                githunk_git_core::operations::fetch_all_background_with_timeout(
                    &self.cli, &ctx, timeout, None,
                )
                .map_err(|err| RpcError::new(RpcErrorCode::GitError, err.to_string()))?;
                guard.succeeded = true;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::Pull { repo_path } => {
                self.ensure_writable()?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend.pull(false).map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::Push { repo_path } => {
                self.ensure_writable()?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend.push(false).map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StashPush { repo_path, message } => {
                self.ensure_writable()?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend
                    .stash_save(message.as_deref(), false)
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StashPop {
                repo_path,
                reference,
            } => {
                self.ensure_writable()?;
                let backend = self.open_repo_backend(&repo_path)?;
                let index = reference.as_deref().and_then(|s| {
                    let s = s.trim();
                    s.strip_prefix("stash@{")
                        .and_then(|r| r.strip_suffix('}'))
                        .unwrap_or(s)
                        .parse::<usize>()
                        .ok()
                });
                backend.stash_pop(index).map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RevealInFileManager {
                repo_path,
                rel_path,
            } => {
                self.ensure_writable()?;
                let target = self.resolve_allowed_target(&repo_path, rel_path.as_deref())?;
                reveal_path_on_host(&target)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::OpenInEditor {
                repo_path,
                rel_path,
                editor,
            } => {
                self.ensure_writable()?;
                let target = self.resolve_allowed_target(&repo_path, rel_path.as_deref())?;
                open_path_in_editor_on_host(&target, editor.as_deref())?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CreateBranch {
                repo_path,
                name,
                start_point,
                checkout,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&name, "branch name")?;
                let backend = self.open_repo_backend(&repo_path)?;
                let base = start_point
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(b) = base {
                    validate_ref_arg(b, "start point")?;
                }
                backend
                    .create_branch(name.trim(), base)
                    .map_err(map_backend_error)?;
                if checkout {
                    backend
                        .checkout_ref(name.trim())
                        .map_err(map_backend_error)?;
                }
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CreateTag {
                repo_path,
                name,
                target,
                message,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&name, "tag name")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let oid = target
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("HEAD");
                validate_ref_arg(oid, "tag target")?;
                let msg = message.as_deref().map(str::trim).filter(|s| !s.is_empty());
                githunk_git_core::operations::create_tag(&self.cli, &ctx, name.trim(), oid, msg)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StageAll { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::stage_all_changes(&self.cli, &ctx)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::UnstageAll { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::unstage_all_changes(&self.cli, &ctx)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DiscardAll { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::discard_all_changes(&self.cli, &ctx)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StagePatch { repo_path, patch } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::stage_patch(&self.cli, &ctx, &patch)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::UnstagePatch { repo_path, patch } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::unstage_patch(&self.cli, &ctx, &patch)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DiscardPatch { repo_path, patch } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::discard_patch(&self.cli, &ctx, &patch)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CommitWithOptions {
                repo_path,
                message,
                no_verify,
                amend,
            } => {
                self.ensure_writable()?;
                if message.trim().is_empty() {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        "commit message cannot be empty",
                    ));
                }
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::commit(&self.cli, &ctx, &message, no_verify, amend)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DeleteBranch { repo_path, name } => {
                self.ensure_writable()?;
                validate_ref_arg(&name, "branch name")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::delete_branch(&self.cli, &ctx, name.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RenameBranch {
                repo_path,
                from,
                to,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&from, "source branch")?;
                validate_ref_arg(&to, "target branch")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::rename_branch(
                    &self.cli,
                    &ctx,
                    from.trim(),
                    to.trim(),
                )
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DeleteTag { repo_path, name } => {
                self.ensure_writable()?;
                validate_ref_arg(&name, "tag name")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::delete_tag(&self.cli, &ctx, name.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StashApply {
                repo_path,
                reference,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&reference, "stash reference")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::stash_apply(&self.cli, &ctx, reference.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StashDrop {
                repo_path,
                reference,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&reference, "stash reference")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::stash_drop(&self.cli, &ctx, reference.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::MergeBranch { repo_path, branch } => {
                self.ensure_writable()?;
                validate_ref_arg(&branch, "branch name")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::merge_branch(&self.cli, &ctx, branch.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RebaseOnto { repo_path, target } => {
                self.ensure_writable()?;
                validate_ref_arg(&target, "rebase target")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::rebase_onto(&self.cli, &ctx, target.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CherryPick { repo_path, oid } => {
                self.ensure_writable()?;
                validate_ref_arg(&oid, "commit oid")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::cherry_pick_commit(&self.cli, &ctx, oid.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RevertCommit { repo_path, oid } => {
                self.ensure_writable()?;
                validate_ref_arg(&oid, "commit oid")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::revert_commit(&self.cli, &ctx, oid.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ResetCommit {
                repo_path,
                oid,
                mode,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&oid, "commit oid")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::reset_commit(
                    &self.cli,
                    &ctx,
                    oid.trim(),
                    reset_mode_from_wire(mode),
                )
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::PullWithMode { repo_path, mode } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::pull_with_mode(
                    &self.cli,
                    &ctx,
                    pull_mode_from_wire(mode),
                )
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::PushForce { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::push_force(&self.cli, &ctx)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ConflictStages {
                repo_path,
                relative_path,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let stages =
                    githunk_git_core::load_conflict_stages(&ctx, Path::new(&relative_path))
                        .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::ConflictStages(conflict_stages_to_wire(stages)))
            }
            RpcRequest::WriteResolvedFile {
                repo_path,
                relative_path,
                content,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                self.ensure_path_is_unmerged(&ctx, &relative_path)?;
                githunk_git_core::operations::write_resolved_file(
                    &self.cli,
                    &ctx,
                    Path::new(&relative_path),
                    &content,
                )
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CommitPairChanges {
                repo_path,
                base_oid,
                target_oid,
            } => {
                let base = parse_oid_hex(&base_oid, "base_oid")?;
                let target = parse_oid_hex(&target_oid, "target_oid")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let changes = githunk_git_core::load_commit_pair_files(
                    &ctx,
                    &self.cli,
                    CommitPair { base, target },
                )
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Changes(
                    changes.into_iter().map(file_change_to_wire).collect(),
                ))
            }
            RpcRequest::CommitPairFileDiff {
                repo_path,
                base_oid,
                target_oid,
                relative_path,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let _ = parse_oid_hex(&base_oid, "base_oid")?;
                let _ = parse_oid_hex(&target_oid, "target_oid")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let diff = build_commit_pair_file_diff(
                    &self.cli,
                    &ctx.work_dir,
                    &base_oid,
                    &target_oid,
                    relative_path,
                );
                Ok(RpcResponse::FileDiff(file_diff_data_to_wire(diff)))
            }
            RpcRequest::RunTerminalCommand { cwd, command } => {
                self.ensure_writable()?;
                self.ensure_terminal_allowed()?;
                let canonical_cwd = self.validate_and_canonicalize_dir(&cwd)?;
                let output = terminal::run_terminal_command(
                    self.config.allowed_root.as_deref(),
                    &canonical_cwd,
                    &command,
                )?;
                Ok(RpcResponse::TerminalOutput(output))
            }
            RpcRequest::ListReflog { repo_path, limit } => {
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let clamped = (limit as usize).clamp(1, 500);
                let entries = githunk_git_core::load_reflog(&ctx, &self.cli, clamped)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Reflog(
                    entries.into_iter().map(reflog_entry_to_wire).collect(),
                ))
            }
            RpcRequest::LoadHistory {
                repo_path,
                known_head,
                limit,
                visibility,
                first_page_fast,
            } => {
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let vis = history_visibility_from_wire(&visibility);
                let history = if first_page_fast
                    && let (Some(head), Some(lim)) = (known_head, limit)
                {
                    githunk_git_core::load_history_first_page_fast(
                        &ctx,
                        &self.cli,
                        head,
                        lim as usize,
                        &vis,
                    )
                } else {
                    match (known_head, limit) {
                        (Some(head), Some(lim)) => githunk_git_core::load_history_page_at_head(
                            &ctx,
                            &self.cli,
                            head,
                            lim as usize,
                            &vis,
                        ),
                        (None, Some(lim)) => githunk_git_core::load_history_page_with_visibility(
                            &ctx,
                            &self.cli,
                            lim as usize,
                            &vis,
                        ),
                        (Some(head), None) => {
                            githunk_git_core::load_history_at_head_with_visibility(
                                &ctx, &self.cli, head, &vis,
                            )
                        }
                        (None, None) => {
                            githunk_git_core::load_history_with_visibility(&ctx, &self.cli, &vis)
                        }
                    }
                }
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::CommitHistory(commit_history_to_wire(history)))
            }
            other => self.dispatch_full_parity(other),
        }
    }

    fn discover_repos_under_root(&self) -> Vec<RepoSummary> {
        let Some(allowed_root) = self.config.allowed_root.as_deref() else {
            return Vec::new();
        };
        let Ok(root) = std::fs::canonicalize(allowed_root) else {
            return Vec::new();
        };
        let mut results = Vec::new();
        if let Some(summary) = self.probe_repo_summary(&root) {
            results.push(summary);
            return results;
        }
        let Ok(entries) = std::fs::read_dir(&root) else {
            return results;
        };
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            if results.len() >= MAX_DISCOVERED_REPOS {
                break;
            }
            let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if name.starts_with('.') || name == "target" || name == "node_modules" {
                continue;
            }
            if let Some(summary) = self.probe_repo_summary(&dir) {
                results.push(summary);
            }
        }
        results
    }

    fn probe_repo_summary(&self, dir: &Path) -> Option<RepoSummary> {
        if !dir.join(".git").exists() {
            return None;
        }
        let ctx = RepoContext::open(dir).ok()?;
        let canonical = self.canonicalize_allowed_path(&ctx.work_dir).ok()?;
        self.canonicalize_allowed_path(&ctx.git_dir).ok()?;
        self.canonicalize_allowed_path(&ctx.common_dir).ok()?;
        let name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("repository")
            .to_owned();
        let head_branch = self
            .cli
            .output_unchecked(&canonical, &["symbolic-ref", "--short", "HEAD"], None)
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            .filter(|s| !s.is_empty());
        Some(RepoSummary {
            path: canonical.to_string_lossy().into_owned(),
            name,
            head_branch,
        })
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

    fn ensure_terminal_allowed(&self) -> Result<(), RpcError> {
        if !self.config.allow_terminal {
            Err(RpcError::new(
                RpcErrorCode::Unauthorized,
                "remote terminal execution is disabled (start server with --allow-terminal)",
            ))
        } else {
            Ok(())
        }
    }

    fn canonicalize_allowed_path(&self, path: &Path) -> Result<PathBuf, RpcError> {
        match self.config.allowed_root.as_deref() {
            Some(root) => canonicalize_within_root(root, path).map_err(map_path_error),
            None => std::fs::canonicalize(path).map_err(|e| {
                RpcError::new(
                    RpcErrorCode::InvalidPath,
                    format!("cannot resolve path {}: {e}", path.display()),
                )
            }),
        }
    }

    pub(crate) fn validate_and_canonicalize_dir(&self, raw: &str) -> Result<PathBuf, RpcError> {
        validate_root_path(raw).map_err(map_path_error)?;
        let canonical = self.canonicalize_allowed_path(Path::new(raw))?;
        if !canonical.is_dir() {
            return Err(RpcError::new(
                RpcErrorCode::InvalidPath,
                format!("path is not a directory: {}", canonical.display()),
            ));
        }
        Ok(canonical)
    }

    fn resolve_allowed_repo(&self, raw: &str) -> Result<RepoContext, RpcError> {
        let canonical = self.validate_and_canonicalize_dir(raw)?;
        let ctx = RepoContext::open(&canonical)
            .map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("cannot open repo: {e}")))?;
        let work_dir = self.canonicalize_allowed_path(&ctx.work_dir)?;
        let git_dir = self.canonicalize_allowed_path(&ctx.git_dir)?;
        let common_dir = self.canonicalize_allowed_path(&ctx.common_dir)?;
        let mut parent_stack = Vec::with_capacity(ctx.parent_stack.len());
        for parent in &ctx.parent_stack {
            parent_stack.push(self.canonicalize_allowed_path(parent)?);
        }
        Ok(RepoContext {
            work_dir,
            git_dir,
            common_dir,
            parent_stack,
        })
    }

    fn open_repo_backend(&self, raw: &str) -> Result<LocalRepoBackend, RpcError> {
        let ctx = self.resolve_allowed_repo(raw)?;
        Ok(LocalRepoBackend::new(ctx, self.cli.clone()))
    }

    fn resolve_allowed_target(
        &self,
        repo_path: &str,
        rel_path: Option<&str>,
    ) -> Result<PathBuf, RpcError> {
        let ctx = self.resolve_allowed_repo(repo_path)?;
        let Some(rel) = rel_path.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(ctx.work_dir);
        };
        validate_repo_relative_path(rel).map_err(map_path_error)?;
        canonicalize_within_root(&ctx.work_dir, &ctx.work_dir.join(rel)).map_err(map_path_error)
    }

    fn validate_wire_context(&self, wire: &WireRepoContext) -> Result<RepoContext, RpcError> {
        let work_dir = self.validate_and_canonicalize_dir(&wire.work_dir)?;
        let git_dir = self.validate_and_canonicalize_dir(&wire.git_dir)?;
        let common_dir = self.validate_and_canonicalize_dir(&wire.common_dir)?;
        let mut parent_stack = Vec::with_capacity(wire.parent_stack.len());
        for parent in &wire.parent_stack {
            parent_stack.push(self.validate_and_canonicalize_dir(parent)?);
        }
        Ok(RepoContext {
            work_dir,
            git_dir,
            common_dir,
            parent_stack,
        })
    }
}

fn build_commit_pair_file_diff(
    cli: &GitCli,
    work_dir: &Path,
    base_oid: &str,
    target_oid: &str,
    relative_path: String,
) -> FileDiffData {
    let old_bytes = read_git_blob(cli, work_dir, base_oid.trim(), &relative_path);
    let new_bytes = read_git_blob(cli, work_dir, target_oid.trim(), &relative_path);
    let is_binary = old_bytes.as_deref().is_some_and(|b| b.contains(&0))
        || new_bytes.as_deref().is_some_and(|b| b.contains(&0));
    if is_binary {
        FileDiffData {
            path: relative_path,
            old_content: None,
            new_content: None,
            is_binary: true,
        }
    } else {
        FileDiffData {
            path: relative_path,
            old_content: old_bytes.map(|b| String::from_utf8_lossy(&b).into_owned()),
            new_content: new_bytes.map(|b| String::from_utf8_lossy(&b).into_owned()),
            is_binary: false,
        }
    }
}

fn read_git_blob(cli: &GitCli, work_dir: &Path, oid: &str, relative_path: &str) -> Option<Vec<u8>> {
    let spec = format!("{oid}:{relative_path}");
    let out = cli
        .output_unchecked(work_dir, &["cat-file", "blob", "--", &spec], None)
        .ok()?;
    out.status.success().then_some(out.stdout)
}

/// Returns the target repository path for any mutating Git RPC that should
/// serialize under the server's per-repository write mutex.
///
/// Read-only RPCs return `None` so multiple connected clients can browse diffs,
/// history, and blame concurrently. `FetchBackground` and `BatchPullRepository`
/// acquire the same mutex inside their handlers so dedup/error semantics are
/// preserved.
fn mutating_repo_path(request: &RpcRequest) -> Option<&str> {
    match request {
        RpcRequest::StageFile { repo_path, .. }
        | RpcRequest::UnstageFile { repo_path, .. }
        | RpcRequest::DiscardFile { repo_path, .. }
        | RpcRequest::CheckoutRef { repo_path, .. }
        | RpcRequest::Commit { repo_path, .. }
        | RpcRequest::Fetch { repo_path }
        | RpcRequest::Pull { repo_path }
        | RpcRequest::Push { repo_path }
        | RpcRequest::StashPush { repo_path, .. }
        | RpcRequest::StashPop { repo_path, .. }
        | RpcRequest::CreateBranch { repo_path, .. }
        | RpcRequest::CreateTag { repo_path, .. }
        | RpcRequest::StageAll { repo_path }
        | RpcRequest::UnstageAll { repo_path }
        | RpcRequest::DiscardAll { repo_path }
        | RpcRequest::StagePatch { repo_path, .. }
        | RpcRequest::UnstagePatch { repo_path, .. }
        | RpcRequest::DiscardPatch { repo_path, .. }
        | RpcRequest::CommitWithOptions { repo_path, .. }
        | RpcRequest::DeleteBranch { repo_path, .. }
        | RpcRequest::RenameBranch { repo_path, .. }
        | RpcRequest::DeleteTag { repo_path, .. }
        | RpcRequest::StashApply { repo_path, .. }
        | RpcRequest::StashDrop { repo_path, .. }
        | RpcRequest::MergeBranch { repo_path, .. }
        | RpcRequest::RebaseOnto { repo_path, .. }
        | RpcRequest::CherryPick { repo_path, .. }
        | RpcRequest::RevertCommit { repo_path, .. }
        | RpcRequest::ResetCommit { repo_path, .. }
        | RpcRequest::PullWithMode { repo_path, .. }
        | RpcRequest::PushForce { repo_path }
        | RpcRequest::WriteResolvedFile { repo_path, .. }
        | RpcRequest::StageDirectory { repo_path, .. }
        | RpcRequest::UnstageDirectory { repo_path, .. }
        | RpcRequest::DiscardSubmoduleChanges { repo_path, .. }
        | RpcRequest::DeleteWorktreeFile { repo_path, .. }
        | RpcRequest::ResolveSubmoduleConflict { repo_path, .. }
        | RpcRequest::IgnorePattern { repo_path, .. }
        | RpcRequest::CommitSubmodule { repo_path, .. }
        | RpcRequest::CheckoutRemoteBranch { repo_path, .. }
        | RpcRequest::RestoreFileFromRevision { repo_path, .. }
        | RpcRequest::CheckoutTag { repo_path, .. }
        | RpcRequest::DeleteRemoteBranch { repo_path, .. }
        | RpcRequest::SetUpstream { repo_path, .. }
        | RpcRequest::ResetBranchToRemote { repo_path, .. }
        | RpcRequest::AnnotateTag { repo_path, .. }
        | RpcRequest::DeleteRemoteTag { repo_path, .. }
        | RpcRequest::PushTag { repo_path, .. }
        | RpcRequest::StashFile { repo_path, .. }
        | RpcRequest::StashDirectory { repo_path, .. }
        | RpcRequest::FetchRemote { repo_path, .. }
        | RpcRequest::PullBranch { repo_path, .. }
        | RpcRequest::PullFromRemoteBranchAndTrack { repo_path, .. }
        | RpcRequest::PushBranch { repo_path, .. }
        | RpcRequest::PushToRemoteBranchAndTrack { repo_path, .. }
        | RpcRequest::AddRemote { repo_path, .. }
        | RpcRequest::EditRemote { repo_path, .. }
        | RpcRequest::RemoveRemote { repo_path, .. }
        | RpcRequest::AddWorktree { repo_path, .. }
        | RpcRequest::RemoveWorktree { repo_path, .. }
        | RpcRequest::AddSubmodule { repo_path, .. }
        | RpcRequest::InitSubmodule { repo_path, .. }
        | RpcRequest::UpdateSubmodule { repo_path, .. }
        | RpcRequest::RemoveSubmodule { repo_path, .. }
        | RpcRequest::AbortMerge { repo_path }
        | RpcRequest::ContinueMerge { repo_path }
        | RpcRequest::AbortCherryPick { repo_path }
        | RpcRequest::ContinueCherryPick { repo_path }
        | RpcRequest::AbortRevert { repo_path }
        | RpcRequest::ContinueRevert { repo_path }
        | RpcRequest::ApplyPatch { repo_path, .. }
        | RpcRequest::RewriteCommit { repo_path, .. }
        | RpcRequest::ExecuteInteractiveRebase { repo_path, .. }
        | RpcRequest::AbortRebase { repo_path }
        | RpcRequest::ContinueRebase { repo_path }
        | RpcRequest::SkipRebase { repo_path }
        | RpcRequest::BisectStart { repo_path, .. }
        | RpcRequest::BisectMark { repo_path, .. }
        | RpcRequest::BisectReset { repo_path } => Some(repo_path.as_str()),
        _ => None,
    }
}

#[cfg(test)]
mod concurrency_and_conflict_tests {
    use super::*;
    use std::process::Command;

    fn run_git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .expect("spawn git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn init_conflicted_repo(root: &Path) {
        std::fs::create_dir_all(root).expect("create repo dir");
        run_git(root, &["init", "-b", "main"]);
        run_git(root, &["config", "user.name", "Test User"]);
        run_git(root, &["config", "user.email", "test@example.invalid"]);
        std::fs::write(root.join("conflict.txt"), "base\n").unwrap();
        run_git(root, &["add", "conflict.txt"]);
        run_git(root, &["commit", "-m", "base"]);

        run_git(root, &["checkout", "-b", "feature"]);
        std::fs::write(root.join("conflict.txt"), "feature\n").unwrap();
        run_git(root, &["commit", "-am", "feature change"]);

        run_git(root, &["checkout", "main"]);
        std::fs::write(root.join("conflict.txt"), "main\n").unwrap();
        run_git(root, &["commit", "-am", "main change"]);

        let merge_out = Command::new("git")
            .current_dir(root)
            .args(["merge", "feature"])
            .output()
            .expect("run git merge");
        assert!(
            !merge_out.status.success(),
            "merge must produce a conflict for test setup"
        );
    }

    #[test]
    fn repo_write_locks_share_mutex_per_repo_and_isolate_across_repos() {
        let state = ServerState::new(ServerConfig {
            allowed_root: Some(PathBuf::from("/tmp")),
            read_only: false,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        });
        let repo_a = PathBuf::from("/tmp/githunk-lock-a/.git");
        let repo_b = PathBuf::from("/tmp/githunk-lock-b/.git");

        let lock_a1 = state.repo_write_lock(&repo_a);
        let lock_a2 = state.repo_write_lock(&repo_a);
        let lock_b = state.repo_write_lock(&repo_b);

        assert!(
            Arc::ptr_eq(&lock_a1, &lock_a2),
            "same repo must share one write mutex"
        );
        assert!(
            !Arc::ptr_eq(&lock_a1, &lock_b),
            "different repos must not block each other"
        );

        let _guard_a = lock_a1.lock().unwrap();
        assert!(
            lock_a2.try_lock().is_err(),
            "second writer on same repo must serialize"
        );
        assert!(
            lock_b.try_lock().is_ok(),
            "writer on another repo must proceed concurrently"
        );
    }

    #[test]
    fn write_resolved_file_rejects_already_resolved_conflict_from_stale_session() {
        let base = std::env::temp_dir().join(format!(
            "githunk-conflict-guard-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = base.join("repo");
        init_conflicted_repo(&repo);

        let state = ServerState::new(ServerConfig {
            allowed_root: Some(base.clone()),
            read_only: false,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        });
        let session_a = state.new_session();
        let session_b = state.new_session();
        let repo_str = repo.to_string_lossy().into_owned();

        // Session A resolves and stages the conflict cleanly.
        state
            .dispatch(
                &session_a,
                RpcRequest::WriteResolvedFile {
                    repo_path: repo_str.clone(),
                    relative_path: "conflict.txt".into(),
                    content: "resolved by A\n".into(),
                },
            )
            .expect("first session should resolve active conflict");

        // Stale Session B tries to overwrite with its own resolution -> rejected.
        let err = state
            .dispatch(
                &session_b,
                RpcRequest::WriteResolvedFile {
                    repo_path: repo_str,
                    relative_path: "conflict.txt".into(),
                    content: "stale overwrite by B\n".into(),
                },
            )
            .expect_err("second session must be rejected after conflict was already resolved");
        assert_eq!(err.code, RpcErrorCode::GitError);
        assert!(
            err.message.contains("already resolved or aborted"),
            "unexpected error message: {}",
            err.message
        );

        // File content must still match Session A's resolution.
        let content = std::fs::read_to_string(repo.join("conflict.txt")).unwrap();
        assert_eq!(content, "resolved by A\n");
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod bg_fetch_dedup_tests {
    use super::*;

    fn test_server_state(read_only: bool) -> ServerState {
        ServerState::new(ServerConfig {
            allowed_root: Some(PathBuf::from("/tmp")),
            read_only,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        })
    }

    #[test]
    fn bg_fetch_single_flight_and_cooldown_deduplicate_per_repo() {
        let state = test_server_state(false);
        let repo_a = PathBuf::from("/tmp/githunk-bg-fetch-a/.git");
        let repo_b = PathBuf::from("/tmp/githunk-bg-fetch-b/.git");

        // First acquire succeeds; concurrent acquire on the same repo is deduplicated.
        let mut guard_a = state
            .try_acquire_bg_fetch(&repo_a)
            .expect("first acquire for repo A should succeed");
        assert!(
            state.try_acquire_bg_fetch(&repo_a).is_none(),
            "in-flight fetch for repo A must deduplicate"
        );
        // Independent repo is unaffected.
        let guard_b = state
            .try_acquire_bg_fetch(&repo_b)
            .expect("repo B should acquire independently");
        // Failed fetch (succeeded = false) does not trigger cooldown.
        drop(guard_b);
        assert!(
            state.try_acquire_bg_fetch(&repo_b).is_some(),
            "failed fetch should not block immediate retry"
        );

        // Successful fetch triggers short cooldown.
        guard_a.succeeded = true;
        drop(guard_a);
        assert!(
            state.try_acquire_bg_fetch(&repo_a).is_none(),
            "successful fetch should be deduplicated during cooldown window"
        );
    }

    #[test]
    fn fetch_background_is_rejected_on_read_only_server() {
        let state = test_server_state(true);
        let session = state.new_session();
        let err = state
            .dispatch(
                &session,
                RpcRequest::FetchBackground {
                    repo_path: "/tmp/any".into(),
                    timeout_secs: Some(15),
                },
            )
            .expect_err("read-only server must reject FetchBackground");
        assert_eq!(err.code, RpcErrorCode::ReadOnly);
    }
}
