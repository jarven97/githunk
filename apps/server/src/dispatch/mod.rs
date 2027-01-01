mod activity;
mod core;
mod full_parity;
mod host;
mod pty_sessions;
mod terminal;
#[cfg(test)]
mod tests;
mod validation;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use githunk_backend::{ActivityBackend, CommitLineStats, RepoBackend};
use githunk_core::{CommitPair, FileDiffData, RepoContext, RepoSummary};
use githunk_git_core::{GitCli, RepoContextExt};
use githunk_local_backend::{LocalActivityBackend, LocalRepoBackend};
use githunk_remote_proto::{
    MAX_FRAME_SIZE, MAX_IN_FLIGHT, PROTOCOL_VERSION, PluginRpcContext, PluginRpcHandler,
    RequestEnvelope, ResponseEnvelope, RpcError, RpcErrorCode, RpcRequest, RpcResponse,
    ServerCapabilities, WireBatchFileDiffTarget, WireRepoContext, canonicalize_within_root,
    validate_repo_relative_path, validate_root_path,
};

use githunk_remote_proto::convert::{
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
pub(super) const MAX_DISCOVERED_REPOS: usize = 32;
pub(super) const MAX_ACTIVITY_CACHE_REPOS: usize = 16;
pub(super) const MAX_BATCH_DIFF_TARGETS: usize = 256;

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

/// Bounded in-memory LRU cache of per-repository activity line stats backed by
/// `lru::LruCache` and `Arc` so hits return in O(1) without cloning the map.
pub(super) struct ActivityLineStatsLru {
    entries: lru::LruCache<PathBuf, Arc<HashMap<[u8; 20], CommitLineStats>>>,
}

impl Default for ActivityLineStatsLru {
    fn default() -> Self {
        let cap = std::num::NonZeroUsize::new(MAX_ACTIVITY_CACHE_REPOS).expect("non-zero capacity");
        Self {
            entries: lru::LruCache::new(cap),
        }
    }
}

impl ActivityLineStatsLru {
    pub(super) fn get_or_load(
        &mut self,
        cache_dir: &Path,
        common_dir: &Path,
    ) -> Arc<HashMap<[u8; 20], CommitLineStats>> {
        if let Some(existing) = self.entries.get(common_dir) {
            return Arc::clone(existing);
        }
        let loaded = Arc::new(crate::storage::load_line_stats_cache(cache_dir, common_dir));
        self.entries
            .put(common_dir.to_path_buf(), Arc::clone(&loaded));
        loaded
    }

    pub(super) fn insert(
        &mut self,
        common_dir: PathBuf,
        map: Arc<HashMap<[u8; 20], CommitLineStats>>,
    ) {
        self.entries.put(common_dir, map);
    }
}

const MAX_TRACKED_REPO_ENTRIES: usize = 128;

/// Short cooldown window preventing multi-tab / multi-client background fetch
/// stampedes against the same repository on `githunk-server`.
pub(super) const BG_FETCH_COOLDOWN: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct BgFetchSlot {
    in_flight: bool,
    last_completed: Option<Instant>,
}

pub(super) struct BgFetchGuard {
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
    plugin_rpc_handlers: HashMap<&'static str, Arc<dyn PluginRpcHandler>>,
    data_dir: Arc<PathBuf>,
    scoped_data_dir: Arc<PathBuf>,
    line_stats_lru: Arc<Mutex<ActivityLineStatsLru>>,
    workspaces_write_lock: Arc<Mutex<()>>,
    settings_write_lock: Arc<Mutex<()>>,
    bg_fetch_state: Arc<Mutex<HashMap<PathBuf, BgFetchSlot>>>,
    repo_write_locks: Arc<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>>,
    pty_sessions: Arc<pty_sessions::PtySessionManager>,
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
        let scoped_data_dir =
            crate::storage::scoped_data_dir(&data_dir, config.allowed_root.as_deref());
        Self {
            config: Arc::new(config),
            cli,
            activity,
            plugin_rpc_handlers: HashMap::new(),
            data_dir: Arc::new(data_dir),
            scoped_data_dir: Arc::new(scoped_data_dir),
            line_stats_lru: Arc::new(Mutex::new(ActivityLineStatsLru::default())),
            workspaces_write_lock: Arc::new(Mutex::new(())),
            settings_write_lock: Arc::new(Mutex::new(())),
            bg_fetch_state: Arc::new(Mutex::new(HashMap::new())),
            repo_write_locks: Arc::new(Mutex::new(HashMap::new())),
            pty_sessions: Arc::new(pty_sessions::PtySessionManager::default()),
        }
    }

    /// Registers a server-side plugin RPC handler routed by its `plugin_id()`.
    #[allow(dead_code)]
    pub fn with_plugin_rpc(mut self, handler: impl PluginRpcHandler + 'static) -> Self {
        self.plugin_rpc_handlers
            .insert(handler.plugin_id(), Arc::new(handler));
        self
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
        if !map.contains_key(common_dir) && map.len() >= MAX_TRACKED_REPO_ENTRIES {
            map.retain(|_, lock| Arc::strong_count(lock) > 1);
        }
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
    pub(super) fn try_acquire_bg_fetch(&self, common_dir: &Path) -> Option<BgFetchGuard> {
        let mut map = self.bg_fetch_state.lock().ok()?;
        if !map.contains_key(common_dir) && map.len() >= MAX_TRACKED_REPO_ENTRIES {
            map.retain(|_, slot| {
                slot.in_flight
                    || slot
                        .last_completed
                        .is_some_and(|at| at.elapsed() < BG_FETCH_COOLDOWN)
            });
        }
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
        let scoped =
            crate::storage::scoped_data_dir(&data_dir, self.config.allowed_root.as_deref());
        self.scoped_data_dir = Arc::new(scoped);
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

    pub(super) fn discover_repos_under_root(&self) -> Vec<RepoSummary> {
        let Some(allowed_root) = self.config.allowed_root.as_deref() else {
            return Vec::new();
        };
        let Ok(root) = githunk_util::path::canonicalize_path(allowed_root) else {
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

    pub(super) fn probe_repo_summary(&self, dir: &Path) -> Option<RepoSummary> {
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
        let head_branch = githunk_git_core::open_repo_uncached(&canonical)
            .ok()
            .and_then(|repo| {
                repo.head_name()
                    .ok()
                    .flatten()
                    .map(|name| name.shorten().to_string())
            })
            .filter(|s| !s.is_empty());
        Some(RepoSummary {
            path: canonical.to_string_lossy().into_owned(),
            name,
            head_branch,
        })
    }

    pub(super) fn ensure_writable(&self) -> Result<(), RpcError> {
        if self.config.read_only {
            Err(RpcError::new(
                RpcErrorCode::ReadOnly,
                "server is running in read-only mode",
            ))
        } else {
            Ok(())
        }
    }

    pub(super) fn ensure_terminal_allowed(&self) -> Result<(), RpcError> {
        if !self.config.allow_terminal {
            Err(RpcError::new(
                RpcErrorCode::Unauthorized,
                "remote terminal execution is disabled (start server with --allow-terminal)",
            ))
        } else {
            Ok(())
        }
    }

    pub(super) fn canonicalize_allowed_path(&self, path: &Path) -> Result<PathBuf, RpcError> {
        match self.config.allowed_root.as_deref() {
            Some(root) => canonicalize_within_root(root, path).map_err(map_path_error),
            None => githunk_util::path::canonicalize_path(path).map_err(|e| {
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

    pub(super) fn resolve_allowed_repo(&self, raw: &str) -> Result<RepoContext, RpcError> {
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

    pub(super) fn open_repo_backend(&self, raw: &str) -> Result<LocalRepoBackend, RpcError> {
        let ctx = self.resolve_allowed_repo(raw)?;
        Ok(LocalRepoBackend::new(ctx, self.cli.clone()))
    }

    pub(super) fn resolve_allowed_target(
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

    pub(super) fn validate_wire_context(
        &self,
        wire: &WireRepoContext,
    ) -> Result<RepoContext, RpcError> {
        let work_dir = self.validate_and_canonicalize_dir(&wire.work_dir)?;
        let resolved = self.resolve_allowed_repo(&wire.work_dir)?;
        let git_dir = self.validate_and_canonicalize_dir(&wire.git_dir)?;
        let common_dir = self.validate_and_canonicalize_dir(&wire.common_dir)?;
        if work_dir != resolved.work_dir
            || git_dir != resolved.git_dir
            || common_dir != resolved.common_dir
        {
            return Err(RpcError::new(
                RpcErrorCode::InvalidPath,
                "wire repository context does not match resolved git repository",
            ));
        }
        let mut parent_stack = Vec::with_capacity(wire.parent_stack.len());
        for parent in &wire.parent_stack {
            let parent_ctx = self.resolve_allowed_repo(parent)?;
            parent_stack.push(parent_ctx.work_dir);
        }
        Ok(RepoContext {
            work_dir: resolved.work_dir,
            git_dir: resolved.git_dir,
            common_dir: resolved.common_dir,
            parent_stack,
        })
    }
}

pub(super) fn build_commit_pair_file_diff(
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

pub(super) fn read_git_blob(
    cli: &GitCli,
    work_dir: &Path,
    oid: &str,
    relative_path: &str,
) -> Option<Vec<u8>> {
    let spec = format!("{oid}:{relative_path}");
    if let Some(bytes) = githunk_git_core::read_blob_bytes_by_spec(
        work_dir,
        &spec,
        githunk_core::diff_engine::MAX_DIFF_BYTES,
    ) {
        return Some(bytes);
    }
    let size_out = cli
        .output_unchecked(work_dir, &["cat-file", "-s", "--", &spec], None)
        .ok()?;
    if !size_out.status.success() {
        return None;
    }
    let size = String::from_utf8_lossy(&size_out.stdout)
        .trim()
        .parse::<usize>()
        .ok()?;
    if size > githunk_core::diff_engine::MAX_DIFF_BYTES {
        return None;
    }
    let out = cli
        .output_capped(
            work_dir,
            &["cat-file", "blob", "--", &spec],
            None,
            githunk_core::diff_engine::MAX_DIFF_BYTES,
        )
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
pub(super) fn mutating_repo_path(request: &RpcRequest) -> Option<&str> {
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
        | RpcRequest::WriteWorktreeFile { repo_path, .. }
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
        | RpcRequest::PushTagForce { repo_path, .. }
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
