use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::{
    AsyncRepoReadService, AsyncRepoWriteService, BackendError, BoxFuture, GitBackendCapabilities,
    NoopRepoWatchService, OriginBackendProvider, OriginConnectionState, RepoServiceBundle,
    UnsupportedAdvancedService,
};
use githunk_git_types::{
    ChangeKind, CommitHistory, CommitInfo, CommitPair, CommitRefs, CompactAuthor, CompactBody,
    CompactSubject, CompactTimestamp, FileChange, FileDiff, HistoryLoadTimings, HistoryVisibility,
    LocalRefsSnapshot, RemoteAndTagRefsSnapshot, RemoteInfo, RepoContext, RepoFilePreview,
    RepoFilePreviewContent, RepoOrigin, RepoSnapshot, RepoTargetKind, ResolvedRepoTarget,
    SnapshotRefreshTimings, WatchScope, compute_snapshot_refs_fingerprint, oid_hex, parse_oid,
    sidebar_fingerprint,
};
use githunk_plugin_forge_api::{
    AtomicCommitRequest, ForgeBranch, ForgeCommit, ForgeCompareFile, ForgeError, ForgeProvider,
    ForgeRegistry, ForgeRepoRef, ForgeTag, ForgeTreeEntryKind,
};
use githunk_review_model::{DiffRow, LineKind};
use smallvec::SmallVec;

use crate::{ImmutableShaCache, VirtualFileChange, VirtualWorkspaceOverlay};

/// Stable `RepoOrigin::Virtual` provider identifier for clone-less Forge
/// repositories backed by [`ForgeOriginBackendProvider`].
pub const FORGE_VIRTUAL_PROVIDER_ID: &str = "forge-vfs";

/// Builds the canonical `locator` string embedded in [`RepoOrigin::Virtual`].
///
/// Format: `<provider_id>/<host>/<namespace>/<name>` (supports nested GitLab
/// namespaces).
pub fn forge_virtual_locator(repo: &ForgeRepoRef) -> String {
    format!(
        "{}/{}/{}/{}",
        repo.provider_id, repo.host, repo.namespace, repo.name
    )
}

/// Parses a [`forge_virtual_locator`] string back into a [`ForgeRepoRef`].
pub fn parse_forge_virtual_locator(locator: &str) -> Option<ForgeRepoRef> {
    let trimmed = locator.trim().trim_matches('/');
    let (provider_id, rest) = trimmed.split_once('/')?;
    let (host, path) = rest.split_once('/')?;
    let (namespace, name) = path.rsplit_once('/')?;
    if provider_id.is_empty() || host.is_empty() || namespace.is_empty() || name.is_empty() {
        return None;
    }
    Some(ForgeRepoRef {
        provider_id: provider_id.to_owned(),
        host: host.to_ascii_lowercase(),
        namespace: namespace.to_owned(),
        name: name.to_owned(),
    })
}

/// Constructs a [`RepoOrigin::Virtual`] for opening `repo` without cloning.
pub fn forge_virtual_origin(repo: &ForgeRepoRef, display_name: Option<String>) -> RepoOrigin {
    RepoOrigin::Virtual {
        provider_id: FORGE_VIRTUAL_PROVIDER_ID.to_owned(),
        locator: forge_virtual_locator(repo),
        display_name,
    }
}

/// Returns the deterministic virtual path shown in tabs and workspace entries
/// for a clone-less Forge repository.
pub fn forge_virtual_path(repo: &ForgeRepoRef) -> PathBuf {
    PathBuf::from(format!("/{}/{}/{}", repo.host, repo.namespace, repo.name))
}

fn forge_https_remote_url(repo: &ForgeRepoRef) -> String {
    format!(
        "https:{}{}{}/{}/{}.git",
        '/', '/', repo.host, repo.namespace, repo.name
    )
}

fn map_forge_err(err: ForgeError) -> BackendError {
    match err {
        ForgeError::Unsupported(msg) => BackendError::Unsupported(msg),
        other => BackendError::Io(other.to_string()),
    }
}

fn parse_sha_or_zero(sha: &str) -> [u8; 20] {
    parse_oid(sha).unwrap_or([0u8; 20])
}

/// Pluggable [`OriginBackendProvider`] registered by the Forge plugin so
/// `AppShell` can open remote GitHub/GitLab repositories directly via
/// [`RepoOrigin::Virtual`] without any core-to-plugin dependency.
pub struct ForgeOriginBackendProvider {
    registry: Rc<ForgeRegistry>,
    connections: RefCell<HashMap<String, Rc<RepoServiceBundle>>>,
}

impl ForgeOriginBackendProvider {
    pub fn new(registry: Rc<ForgeRegistry>) -> Self {
        Self {
            registry,
            connections: RefCell::new(HashMap::new()),
        }
    }
}

impl OriginBackendProvider for ForgeOriginBackendProvider {
    fn id(&self) -> &'static str {
        FORGE_VIRTUAL_PROVIDER_ID
    }

    fn supports(&self, origin: &RepoOrigin) -> bool {
        matches!(
            origin,
            RepoOrigin::Virtual { provider_id, .. } if provider_id == FORGE_VIRTUAL_PROVIDER_ID
        )
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        self.connections
            .borrow()
            .get(&origin.connection_key())
            .cloned()
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        Box::pin(async move {
            let key = origin.connection_key();
            if let Some(existing) = self.connections.borrow().get(&key).cloned() {
                return Ok(existing);
            }

            let RepoOrigin::Virtual {
                provider_id,
                locator,
                ..
            } = &origin
            else {
                return Err(BackendError::Unsupported(format!(
                    "origin {} is not a Forge virtual origin",
                    key
                )));
            };
            if provider_id != FORGE_VIRTUAL_PROVIDER_ID {
                return Err(BackendError::Unsupported(format!(
                    "unsupported virtual provider '{provider_id}'"
                )));
            }

            let repo = parse_forge_virtual_locator(locator).ok_or_else(|| {
                BackendError::Io(format!("invalid Forge virtual locator '{locator}'"))
            })?;
            let provider = self.registry.provider(&repo.provider_id).ok_or_else(|| {
                BackendError::Unsupported(format!(
                    "Forge provider '{}' is not registered",
                    repo.provider_id
                ))
            })?;

            let branches = provider
                .list_branches(&repo)
                .await
                .map_err(map_forge_err)?;
            let default_branch = pick_default_branch(&branches);
            let (branch_name, head_sha) = match default_branch {
                Some(branch) => (branch.name.clone(), branch.commit_sha.clone()),
                None => ("main".to_owned(), String::new()),
            };

            let read_only = !provider.has_token(&repo.host);
            let service = Rc::new(ForgeVirtualBackendService::new(
                provider,
                repo,
                branch_name,
                head_sha,
                branches,
            ));
            let bundle = Rc::new(RepoServiceBundle {
                origin,
                capabilities: GitBackendCapabilities::remote_basic(read_only),
                read: Rc::clone(&service) as Rc<dyn AsyncRepoReadService>,
                write: service as Rc<dyn AsyncRepoWriteService>,
                advanced: Rc::new(UnsupportedAdvancedService),
                watch: Rc::new(NoopRepoWatchService),
            });

            self.connections
                .borrow_mut()
                .insert(key, Rc::clone(&bundle));
            Ok(bundle)
        })
    }

    fn disconnect(&self, origin: &RepoOrigin) {
        self.connections
            .borrow_mut()
            .remove(&origin.connection_key());
    }

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if let Some(bundle) = self.resolve(origin) {
            OriginConnectionState::Connected {
                server_version: "forge-vfs".to_owned(),
                read_only: bundle.capabilities.is_readonly,
            }
        } else {
            OriginConnectionState::Disconnected
        }
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        self.connections
            .borrow()
            .values()
            .map(|bundle| bundle.origin.clone())
            .collect()
    }
}

fn pick_default_branch(branches: &[ForgeBranch]) -> Option<&ForgeBranch> {
    branches
        .iter()
        .find(|b| b.name == "main")
        .or_else(|| branches.iter().find(|b| b.name == "master"))
        .or_else(|| branches.first())
}

struct ForgeVirtualBackendService {
    provider: Rc<dyn ForgeProvider>,
    repo: ForgeRepoRef,
    virtual_root: PathBuf,
    remote_https_url: String,
    cache: ImmutableShaCache,
    overlay: RefCell<VirtualWorkspaceOverlay>,
    branches_cache: RefCell<Vec<ForgeBranch>>,
    tags_cache: RefCell<Vec<ForgeTag>>,
    commit_parents: RefCell<HashMap<[u8; 20], Vec<[u8; 20]>>>,
}

impl ForgeVirtualBackendService {
    fn new(
        provider: Rc<dyn ForgeProvider>,
        repo: ForgeRepoRef,
        base_branch: String,
        base_commit_sha: String,
        initial_branches: Vec<ForgeBranch>,
    ) -> Self {
        let virtual_root = forge_virtual_path(&repo);
        let remote_https_url = forge_https_remote_url(&repo);
        Self {
            provider,
            repo,
            virtual_root,
            remote_https_url,
            cache: ImmutableShaCache::default(),
            overlay: RefCell::new(VirtualWorkspaceOverlay::new(base_branch, base_commit_sha)),
            branches_cache: RefCell::new(initial_branches),
            tags_cache: RefCell::new(Vec::new()),
            commit_parents: RefCell::new(HashMap::new()),
        }
    }

    fn repo_context(&self) -> RepoContext {
        let git_dir = self.virtual_root.join(".git");
        RepoContext {
            work_dir: self.virtual_root.clone(),
            git_dir: git_dir.clone(),
            common_dir: git_dir,
            parent_stack: Vec::new(),
        }
    }

    fn resolved_target(&self) -> ResolvedRepoTarget {
        ResolvedRepoTarget {
            root_work_dir: self.virtual_root.clone(),
            active_worktree: self.virtual_root.clone(),
            parent_stack: Vec::new(),
            common_dir: self.virtual_root.join(".git"),
            kind: RepoTargetKind::MainWorktree,
        }
    }

    fn overlay_file_changes(&self) -> Vec<FileChange> {
        let overlay = self.overlay.borrow();
        let mut by_path: BTreeMap<String, (Option<ChangeKind>, Option<ChangeKind>)> =
            BTreeMap::new();
        for (path, change) in &overlay.staged {
            let kind = virtual_change_to_kind(change);
            by_path.entry(path.clone()).or_default().0 = Some(kind);
        }
        for (path, change) in &overlay.working {
            let kind = virtual_change_to_kind(change);
            by_path.entry(path.clone()).or_default().1 = Some(kind);
        }
        by_path
            .into_iter()
            .map(|(path, (staged, unstaged))| FileChange {
                path: PathBuf::from(path),
                old_path: None,
                staged,
                unstaged,
            })
            .collect()
    }

    fn build_snapshot(&self, branches: &[ForgeBranch], tags: &[ForgeTag]) -> RepoSnapshot {
        let (branch, head_sha) = {
            let overlay = self.overlay.borrow();
            (overlay.base_branch.clone(), overlay.base_commit_sha.clone())
        };
        let head = parse_oid(&head_sha);

        let mut local_branches: Vec<Arc<str>> = branches
            .iter()
            .map(|b| Arc::<str>::from(b.name.as_str()))
            .collect();
        if !local_branches.iter().any(|b| b.as_ref() == branch) {
            local_branches.insert(0, Arc::from(branch.as_str()));
        }

        let mut remote_branches = Vec::with_capacity(branches.len());
        let mut branch_tips = Vec::with_capacity(branches.len() * 2);
        let mut branch_upstreams = Vec::with_capacity(branches.len());
        for b in branches {
            let oid = parse_sha_or_zero(&b.commit_sha);
            let local_name: Arc<str> = Arc::from(b.name.as_str());
            let remote_name: Arc<str> = Arc::from(format!("origin/{}", b.name));
            branch_tips.push((Arc::clone(&local_name), oid));
            branch_tips.push((Arc::clone(&remote_name), oid));
            branch_upstreams.push((local_name, Arc::clone(&remote_name)));
            remote_branches.push(remote_name);
        }

        let mut tag_names = Vec::with_capacity(tags.len());
        let mut tag_tips = Vec::with_capacity(tags.len());
        for t in tags {
            let name: Arc<str> = Arc::from(t.name.as_str());
            tag_names.push(Arc::clone(&name));
            tag_tips.push((name, parse_sha_or_zero(&t.commit_sha)));
        }

        let mut snapshot = RepoSnapshot {
            context: self.repo_context(),
            branch,
            head,
            merge_head: None,
            cherry_pick_head: None,
            revert_head: None,
            rebase_in_progress: false,
            bisect_in_progress: false,
            branches: local_branches,
            remote_branches,
            tags: tag_names,
            branch_tips,
            tag_tips,
            branch_upstreams,
            remotes: vec![RemoteInfo {
                name: "origin".to_owned(),
                fetch_url: self.remote_https_url.clone(),
                push_url: None,
            }],
            remote_url: Some(self.remote_https_url.clone()),
            refs_fingerprint: 0,
            sidebar_fingerprint: 0,
            remote_and_tag_refs_stamp: None,
            stashes: Vec::new(),
            worktrees: Vec::new(),
            submodules: Vec::new(),
            initialized_submodules: Vec::new(),
            changes: self.overlay_file_changes(),
        };
        snapshot.refs_fingerprint = compute_snapshot_refs_fingerprint(&snapshot);
        snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
        snapshot
    }

    async fn load_history_inner(
        &self,
        head_override: Option<[u8; 20]>,
        limit: usize,
    ) -> Result<CommitHistory, BackendError> {
        let (base_branch, base_sha) = {
            let overlay = self.overlay.borrow();
            (overlay.base_branch.clone(), overlay.base_commit_sha.clone())
        };
        let git_ref = head_override
            .map(|oid| oid_hex(&oid))
            .filter(|hex| !hex.is_empty())
            .or_else(|| (!base_sha.is_empty()).then_some(base_sha.clone()))
            .unwrap_or_else(|| base_branch.clone());

        let per_page = limit.clamp(1, 100) as u32;
        let commits = self
            .provider
            .list_commits(&self.repo, &git_ref, 1, per_page)
            .await
            .map_err(map_forge_err)?;

        let mut refs_by_oid: HashMap<[u8; 20], Vec<String>> = HashMap::new();
        for branch in self.branches_cache.borrow().iter() {
            if let Some(oid) = parse_oid(&branch.commit_sha) {
                let entry = refs_by_oid.entry(oid).or_default();
                if branch.name == base_branch {
                    entry.push(format!("HEAD -> {}", branch.name));
                } else {
                    entry.push(branch.name.clone());
                }
                entry.push(format!("origin/{}", branch.name));
            }
        }
        for tag in self.tags_cache.borrow().iter() {
            if let Some(oid) = parse_oid(&tag.commit_sha) {
                refs_by_oid
                    .entry(oid)
                    .or_default()
                    .push(format!("tag: {}", tag.name));
            }
        }

        let mut parents_map = self.commit_parents.borrow_mut();
        let mapped: Vec<CommitInfo> = commits
            .iter()
            .map(|commit| {
                let oid = parse_sha_or_zero(&commit.sha);
                let parents: SmallVec<[[u8; 20]; 1]> = commit
                    .parents
                    .iter()
                    .filter_map(|p| parse_oid(p))
                    .collect();
                parents_map.insert(oid, parents.to_vec());
                forge_commit_to_info(commit, oid, parents, refs_by_oid.remove(&oid))
            })
            .collect();

        let head = head_override
            .or_else(|| parse_oid(&base_sha))
            .or_else(|| mapped.first().map(|c| c.oid));

        Ok(CommitHistory {
            head,
            truncated: commits.len() >= per_page as usize,
            commits: mapped,
            timings: HistoryLoadTimings::default(),
        })
    }

    async fn compare_cached(
        &self,
        base_sha: &str,
        head_sha: &str,
    ) -> Result<Vec<ForgeCompareFile>, BackendError> {
        if let Some(cached) = self.cache.get_compare(base_sha, head_sha) {
            return Ok(cached);
        }
        let files = self
            .provider
            .compare_commits(&self.repo, base_sha, head_sha)
            .await
            .map_err(map_forge_err)?;
        self.cache
            .put_compare(base_sha.to_owned(), head_sha.to_owned(), files.clone());
        Ok(files)
    }

    async fn resolve_parent_hex(&self, oid: [u8; 20]) -> Option<String> {
        if let Some(parents) = self.commit_parents.borrow().get(&oid) {
            return parents.first().map(oid_hex);
        }
        let hex = oid_hex(&oid);
        if let Ok(commits) = self.provider.list_commits(&self.repo, &hex, 1, 1).await
            && let Some(first) = commits.first()
        {
            let parsed_parents: Vec<[u8; 20]> = first
                .parents
                .iter()
                .filter_map(|p| parse_oid(p))
                .collect();
            self.commit_parents
                .borrow_mut()
                .insert(oid, parsed_parents.clone());
            return parsed_parents.first().map(oid_hex);
        }
        None
    }
}

impl AsyncRepoReadService for ForgeVirtualBackendService {
    fn try_resolve_repository_target_sync(
        &self,
        _path: &Path,
    ) -> Option<Result<ResolvedRepoTarget, BackendError>> {
        Some(Ok(self.resolved_target()))
    }

    fn resolve_repository_target(
        &self,
        _path: PathBuf,
    ) -> BoxFuture<'_, Result<ResolvedRepoTarget, BackendError>> {
        let target = self.resolved_target();
        Box::pin(async move { Ok(target) })
    }

    fn open_repo_context(&self, _path: PathBuf) -> BoxFuture<'_, Result<RepoContext, BackendError>> {
        let ctx = self.repo_context();
        Box::pin(async move { Ok(ctx) })
    }

    fn load_snapshot_head_only(
        &self,
        _path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        Box::pin(async move {
            let branches = self.branches_cache.borrow().clone();
            let tags = self.tags_cache.borrow().clone();
            Ok(self.build_snapshot(&branches, &tags))
        })
    }

    fn load_local_refs(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<LocalRefsSnapshot, BackendError>> {
        Box::pin(async move {
            let branches = self
                .provider
                .list_branches(&self.repo)
                .await
                .map_err(map_forge_err)?;
            *self.branches_cache.borrow_mut() = branches.clone();

            let mut names = Vec::with_capacity(branches.len());
            let mut tips = Vec::with_capacity(branches.len());
            let mut upstreams = Vec::with_capacity(branches.len());
            for branch in &branches {
                let name: Arc<str> = Arc::from(branch.name.as_str());
                let remote: Arc<str> = Arc::from(format!("origin/{}", branch.name));
                names.push(Arc::clone(&name));
                tips.push((Arc::clone(&name), parse_sha_or_zero(&branch.commit_sha)));
                upstreams.push((name, remote));
            }
            Ok(LocalRefsSnapshot {
                branches: names,
                branch_tips: tips,
                branch_upstreams: upstreams,
            })
        })
    }

    fn load_remote_and_tag_refs(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<RemoteAndTagRefsSnapshot, BackendError>> {
        Box::pin(async move {
            let branches = {
                let cached = self.branches_cache.borrow().clone();
                if cached.is_empty() {
                    let fetched = self
                        .provider
                        .list_branches(&self.repo)
                        .await
                        .map_err(map_forge_err)?;
                    *self.branches_cache.borrow_mut() = fetched.clone();
                    fetched
                } else {
                    cached
                }
            };
            let tags = self
                .provider
                .list_tags(&self.repo)
                .await
                .unwrap_or_default();
            *self.tags_cache.borrow_mut() = tags.clone();

            let mut remote_branches = Vec::with_capacity(branches.len());
            let mut remote_branch_tips = Vec::with_capacity(branches.len());
            for branch in &branches {
                let name: Arc<str> = Arc::from(format!("origin/{}", branch.name));
                remote_branches.push(Arc::clone(&name));
                remote_branch_tips.push((name, parse_sha_or_zero(&branch.commit_sha)));
            }

            let mut tag_names = Vec::with_capacity(tags.len());
            let mut tag_tips = Vec::with_capacity(tags.len());
            for tag in &tags {
                let name: Arc<str> = Arc::from(tag.name.as_str());
                tag_names.push(Arc::clone(&name));
                tag_tips.push((name, parse_sha_or_zero(&tag.commit_sha)));
            }

            Ok(RemoteAndTagRefsSnapshot {
                remote_branches,
                remote_branch_tips,
                tags: tag_names,
                tag_tips,
            })
        })
    }

    fn load_working_tree_snapshot(
        &self,
        mut snapshot: RepoSnapshot,
        _scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        Box::pin(async move {
            snapshot.changes = self.overlay_file_changes();
            snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
            Ok(snapshot)
        })
    }

    fn load_snapshot_with_parents(
        &self,
        _path: PathBuf,
        _parent_stack: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        Box::pin(async move {
            let branches = self
                .provider
                .list_branches(&self.repo)
                .await
                .map_err(map_forge_err)?;
            *self.branches_cache.borrow_mut() = branches.clone();

            let tags = self
                .provider
                .list_tags(&self.repo)
                .await
                .unwrap_or_default();
            *self.tags_cache.borrow_mut() = tags.clone();

            let snapshot = self.build_snapshot(&branches, &tags);
            Ok((
                snapshot,
                SnapshotRefreshTimings {
                    full_reload: true,
                    ..SnapshotRefreshTimings::default()
                },
            ))
        })
    }

    fn refresh_snapshot_scoped(
        &self,
        _previous: RepoSnapshot,
        _scope: WatchScope,
        _scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        self.load_snapshot_with_parents(self.virtual_root.clone(), Vec::new())
    }

    fn load_history_first_page_fast(
        &self,
        _context: RepoContext,
        head: [u8; 20],
        limit: usize,
        _visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        Box::pin(async move { self.load_history_inner(Some(head), limit).await })
    }

    fn load_history_page_with_visibility(
        &self,
        _context: RepoContext,
        limit: usize,
        _visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        Box::pin(async move { self.load_history_inner(None, limit).await })
    }

    fn load_history_with_visibility(
        &self,
        _context: RepoContext,
        _visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        Box::pin(async move { self.load_history_inner(None, 100).await })
    }

    fn load_history_at_head_with_visibility(
        &self,
        _context: RepoContext,
        head: [u8; 20],
        _visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        Box::pin(async move { self.load_history_inner(Some(head), 100).await })
    }

    fn load_history_page_at_head(
        &self,
        _context: RepoContext,
        head: [u8; 20],
        limit: usize,
        _visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        Box::pin(async move { self.load_history_inner(Some(head), limit).await })
    }

    fn load_commit_files(
        &self,
        _context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        Box::pin(async move {
            let Some(parent_hex) = self.resolve_parent_hex(oid).await else {
                return Ok(Vec::new());
            };
            let head_hex = oid_hex(&oid);
            let files = self.compare_cached(&parent_hex, &head_hex).await?;
            Ok(files.iter().map(compare_file_to_change).collect())
        })
    }

    fn load_commit_pair_files(
        &self,
        _context: RepoContext,
        pair: CommitPair,
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        Box::pin(async move {
            let base_hex = oid_hex(&pair.base);
            let target_hex = oid_hex(&pair.target);
            let files = self.compare_cached(&base_hex, &target_hex).await?;
            Ok(files.iter().map(compare_file_to_change).collect())
        })
    }

    fn load_worktree_file_diffs(
        &self,
        _context: RepoContext,
        changes: Vec<FileChange>,
        staged: bool,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        Box::pin(async move {
            let overlay = self.overlay.borrow();
            let mut out = Vec::with_capacity(changes.len());
            for change in changes {
                let path_str = change.path.to_string_lossy();
                let diff = if staged {
                    overlay.diff_staged_file(&path_str)
                } else {
                    overlay.diff_working_file(&path_str)
                };
                if let Some(diff) = diff {
                    out.push(build_file_diff(
                        change.path,
                        change.old_path,
                        &diff.patch,
                        diff.added,
                        diff.removed,
                    ));
                }
            }
            Ok(out)
        })
    }

    fn load_commit_file_diffs(
        &self,
        _context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        Box::pin(async move {
            let Some(parent_hex) = self.resolve_parent_hex(oid).await else {
                return Ok(Vec::new());
            };
            let head_hex = oid_hex(&oid);
            let files = self.compare_cached(&parent_hex, &head_hex).await?;
            Ok(filter_and_build_compare_diffs(&files, &changes))
        })
    }

    fn load_commit_pair_file_diffs(
        &self,
        _context: RepoContext,
        pair: CommitPair,
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        Box::pin(async move {
            let base_hex = oid_hex(&pair.base);
            let target_hex = oid_hex(&pair.target);
            let files = self.compare_cached(&base_hex, &target_hex).await?;
            Ok(filter_and_build_compare_diffs(&files, &changes))
        })
    }

    fn list_repository_files(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<Vec<PathBuf>, BackendError>> {
        Box::pin(async move {
            let sha = self.overlay.borrow().base_commit_sha.clone();
            if sha.is_empty() {
                return Ok(Vec::new());
            }
            let entries = if let Some(cached) = self.cache.get_tree(&sha) {
                cached
            } else {
                let fetched = self
                    .provider
                    .get_tree(&self.repo, &sha)
                    .await
                    .map_err(map_forge_err)?;
                self.cache.put_tree(sha, fetched.clone());
                fetched
            };
            let mut paths: Vec<PathBuf> = entries
                .into_iter()
                .filter(|entry| entry.kind == ForgeTreeEntryKind::Blob)
                .map(|entry| PathBuf::from(entry.path))
                .collect();
            paths.sort();
            Ok(paths)
        })
    }

    fn load_repo_file_content(
        &self,
        _context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoFilePreview, BackendError>> {
        Box::pin(async move {
            let path_str = path.to_string_lossy().to_string();
            let (overlay_hit, sha) = {
                let overlay = self.overlay.borrow();
                (
                    overlay
                        .overlay_content(&path_str)
                        .map(|opt| opt.map(str::to_owned)),
                    overlay.base_commit_sha.clone(),
                )
            };

            let text = match overlay_hit {
                Some(Some(content)) => content,
                Some(None) => {
                    return Ok(RepoFilePreview {
                        path,
                        size_bytes: 0,
                        content: RepoFilePreviewContent::Missing,
                    });
                }
                None => {
                    if let Some(cached) = self.cache.get_blob(&sha, &path_str) {
                        cached
                    } else {
                        let fetched = self
                            .provider
                            .get_blob(&self.repo, &path_str, &sha)
                            .await
                            .map_err(map_forge_err)?;
                        self.cache
                            .put_blob(sha, path_str.clone(), fetched.clone());
                        fetched
                    }
                }
            };

            let size_bytes = text.len() as u64;
            let line_count = text.lines().count();
            let is_markdown = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
                });
            Ok(RepoFilePreview {
                path,
                size_bytes,
                content: RepoFilePreviewContent::Text {
                    text: Arc::new(text),
                    line_count,
                    is_markdown,
                },
            })
        })
    }

    fn resolve_head_hex(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let sha = self.overlay.borrow().base_commit_sha.clone();
        Box::pin(async move { Ok((!sha.is_empty()).then_some(sha)) })
    }

    fn repo_has_remotes(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        Box::pin(async { Ok(true) })
    }
}

impl AsyncRepoWriteService for ForgeVirtualBackendService {
    fn stage_file(
        &self,
        _context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.overlay
            .borrow_mut()
            .stage_file(&path.to_string_lossy());
        Box::pin(async { Ok(()) })
    }

    fn stage_all_changes(&self, _context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.overlay.borrow_mut().stage_all();
        Box::pin(async { Ok(()) })
    }

    fn unstage_file(
        &self,
        _context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.overlay
            .borrow_mut()
            .unstage_file(&path.to_string_lossy());
        Box::pin(async { Ok(()) })
    }

    fn unstage_all_changes(&self, _context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let mut overlay = self.overlay.borrow_mut();
        let staged = std::mem::take(&mut overlay.staged);
        overlay.working.extend(staged);
        Box::pin(async { Ok(()) })
    }

    fn discard_file_changes(
        &self,
        _context: RepoContext,
        path: PathBuf,
        _is_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.overlay
            .borrow_mut()
            .discard_working(&path.to_string_lossy());
        Box::pin(async { Ok(()) })
    }

    fn discard_all_changes(&self, _context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.overlay.borrow_mut().discard_all();
        Box::pin(async { Ok(()) })
    }

    fn commit(
        &self,
        _context: RepoContext,
        message: String,
        _no_verify: bool,
        _amend: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        Box::pin(async move {
            if message.trim().is_empty() {
                return Err(BackendError::Io("commit message cannot be empty".into()));
            }
            let (branch, expected_parent_sha, actions) = {
                let overlay = self.overlay.borrow();
                (
                    overlay.base_branch.clone(),
                    overlay.base_commit_sha.clone(),
                    overlay.staged_atomic_actions(),
                )
            };
            if actions.is_empty() {
                return Err(BackendError::Io("no staged changes to commit".into()));
            }
            let result = self
                .provider
                .commit_files_atomic(
                    &self.repo,
                    AtomicCommitRequest {
                        branch,
                        expected_parent_sha,
                        message,
                        actions,
                    },
                )
                .await
                .map_err(map_forge_err)?;

            let mut overlay = self.overlay.borrow_mut();
            let new_sha = result.commit_sha;
            for (path, change) in &overlay.staged {
                if let Some(text) = change.new_text() {
                    self.cache
                        .put_blob(new_sha.clone(), path.clone(), text.to_owned());
                }
            }
            overlay.base_commit_sha = new_sha;
            overlay.staged.clear();
            Ok(())
        })
    }

    fn checkout_branch(
        &self,
        _context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        Box::pin(async move {
            if self.overlay.borrow().is_dirty() {
                return Err(BackendError::Io(
                    "virtual workspace has uncommitted edits; commit or discard before switching branches"
                        .into(),
                ));
            }
            let branches = self
                .provider
                .list_branches(&self.repo)
                .await
                .map_err(map_forge_err)?;
            *self.branches_cache.borrow_mut() = branches.clone();
            let target = branches
                .into_iter()
                .find(|b| b.name == branch)
                .ok_or_else(|| BackendError::Io(format!("branch '{branch}' not found")))?;
            let mut overlay = self.overlay.borrow_mut();
            overlay.base_branch = target.name;
            overlay.base_commit_sha = target.commit_sha;
            Ok(())
        })
    }
}

fn virtual_change_to_kind(change: &VirtualFileChange) -> ChangeKind {
    match change {
        VirtualFileChange::Create { .. } => ChangeKind::Added,
        VirtualFileChange::Modify { .. } => ChangeKind::Modified,
        VirtualFileChange::Delete { .. } => ChangeKind::Deleted,
    }
}

fn forge_commit_to_info(
    commit: &ForgeCommit,
    oid: [u8; 20],
    parents: SmallVec<[[u8; 20]; 1]>,
    refs: Option<Vec<String>>,
) -> CommitInfo {
    let mut lines = commit.message.lines();
    let subject = lines.next().unwrap_or("").trim().to_owned();
    let body = lines.collect::<Vec<_>>().join("\n").trim().to_owned();
    CommitInfo {
        oid,
        parents,
        author: CompactAuthor::new(commit.author_name.as_str(), commit.author_email.as_str()),
        authored_at: CompactTimestamp::from(commit.timestamp.as_str()),
        subject: CompactSubject::from(subject),
        body: CompactBody::from(body),
        refs: CommitRefs::from(refs.unwrap_or_default()),
    }
}

fn compare_file_to_change(file: &ForgeCompareFile) -> FileChange {
    let kind = match file.status.as_str() {
        "added" | "new" => ChangeKind::Added,
        "removed" | "deleted" => ChangeKind::Deleted,
        _ => ChangeKind::Modified,
    };
    FileChange {
        path: PathBuf::from(&file.path),
        old_path: file.previous_path.as_ref().map(PathBuf::from),
        staged: Some(kind),
        unstaged: None,
    }
}

fn filter_and_build_compare_diffs(
    files: &[ForgeCompareFile],
    requested: &[FileChange],
) -> Vec<FileDiff> {
    files
        .iter()
        .filter(|file| {
            requested.is_empty()
                || requested
                    .iter()
                    .any(|change| change.path.to_string_lossy() == file.path)
        })
        .map(|file| {
            let patch = file.patch.as_deref().unwrap_or("");
            build_file_diff(
                PathBuf::from(&file.path),
                file.previous_path.as_ref().map(PathBuf::from),
                patch,
                file.additions,
                file.deletions,
            )
        })
        .collect()
}

fn build_file_diff(
    path: PathBuf,
    old_path: Option<PathBuf>,
    patch: &str,
    added: u32,
    removed: u32,
) -> FileDiff {
    let rows = parse_unified_patch_rows(&path, patch, added, removed);
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    patch.hash(&mut hasher);
    let patch_arc = Arc::new(patch.to_owned());
    FileDiff {
        path,
        old_path,
        rows: Arc::new(rows),
        patch: Arc::clone(&patch_arc),
        full_patch: patch_arc,
        added,
        removed,
        fingerprint: hasher.finish(),
        submodule: None,
        image: None,
        markdown_preview: None,
        markdown_before: None,
        conflict_stages: None,
    }
}

fn parse_unified_patch_rows(path: &Path, patch: &str, added: u32, removed: u32) -> Vec<DiffRow> {
    let mut rows = vec![DiffRow::FileHeader {
        path: path.to_path_buf(),
        added,
        removed,
        is_viewed: false,
    }];
    let mut old_line: u32 = 0;
    let mut new_line: u32 = 0;
    let mut hunk_idx: usize = 0;

    for line in patch.lines() {
        if line.starts_with("--- ") || line.starts_with("+++ ") || line.starts_with("diff --git") {
            continue;
        }
        if line.starts_with("@@") {
            if let Some((o, n)) = parse_hunk_header_starts(line) {
                old_line = o;
                new_line = n;
            }
            rows.push(DiffRow::HunkHeader {
                hunk_idx,
                header_text: line.to_owned(),
                can_stage: false,
            });
            hunk_idx += 1;
        } else if let Some(rest) = line.strip_prefix('+') {
            rows.push(DiffRow::CodeLine {
                old_line: None,
                new_line: Some(new_line),
                kind: LineKind::Added,
                content: Arc::from(rest),
                word_highlights: SmallVec::new(),
            });
            new_line = new_line.saturating_add(1);
        } else if let Some(rest) = line.strip_prefix('-') {
            rows.push(DiffRow::CodeLine {
                old_line: Some(old_line),
                new_line: None,
                kind: LineKind::Removed,
                content: Arc::from(rest),
                word_highlights: SmallVec::new(),
            });
            old_line = old_line.saturating_add(1);
        } else {
            let content = line.strip_prefix(' ').unwrap_or(line);
            rows.push(DiffRow::CodeLine {
                old_line: Some(old_line),
                new_line: Some(new_line),
                kind: LineKind::Context,
                content: Arc::from(content),
                word_highlights: SmallVec::new(),
            });
            old_line = old_line.saturating_add(1);
            new_line = new_line.saturating_add(1);
        }
    }
    rows
}

fn parse_hunk_header_starts(header: &str) -> Option<(u32, u32)> {
    let inner = header.strip_prefix("@@")?.split("@@").next()?.trim();
    let mut parts = inner.split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;
    let old_start = old_part.split(',').next()?.parse::<u32>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<u32>().ok()?;
    Some((old_start, new_start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Arc;

    use githunk_backend::{BackendRouter, CompositeBackendRouter};
    use githunk_plugin_forge_api::http::{
        ForgeFuture, ForgeHttpRequest, ForgeHttpResponse, ForgeHttpTransport,
    };
    use githunk_plugin_forge_github::GitHubForgeProvider;
    use parking_lot::RwLock;

    struct MockTransport {
        responses: RwLock<VecDeque<ForgeHttpResponse>>,
    }

    impl MockTransport {
        fn new(responses: Vec<ForgeHttpResponse>) -> Self {
            Self {
                responses: RwLock::new(responses.into()),
            }
        }
    }

    impl ForgeHttpTransport for MockTransport {
        fn send(&self, _request: ForgeHttpRequest) -> ForgeFuture<ForgeHttpResponse> {
            let resp = self
                .responses
                .write()
                .pop_front()
                .expect("unexpected extra HTTP request");
            Box::pin(async move { Ok(resp) })
        }
    }

    #[test]
    fn locator_roundtrips_standard_and_nested_gitlab_groups() {
        let host = ["gitlab", "example"].join(".");
        let repo = ForgeRepoRef {
            provider_id: "gitlab".to_owned(),
            host: host.clone(),
            namespace: "org/platform/core".to_owned(),
            name: "githunk".to_owned(),
        };
        let locator = forge_virtual_locator(&repo);
        assert_eq!(locator, format!("gitlab/{host}/org/platform/core/githunk"));
        assert_eq!(parse_forge_virtual_locator(&locator), Some(repo.clone()));
        assert_eq!(
            forge_virtual_path(&repo),
            PathBuf::from(format!("/{host}/org/platform/core/githunk"))
        );
    }

    #[test]
    fn composite_router_connects_forge_virtual_origin_and_loads_repo_views() {
        let sha_head = "1111111111111111111111111111111111111111";
        let sha_parent = "2222222222222222222222222222222222222222";
        let transport = Arc::new(MockTransport::new(vec![
            ForgeHttpResponse {
                status: 200,
                body: format!(
                    r#"[{{"name":"main","commit":{{"sha":"{sha_head}"}},"protected":true}},{{"name":"dev","commit":{{"sha":"{sha_parent}"}},"protected":false}}]"#
                ),
            },
            ForgeHttpResponse {
                status: 200,
                body: format!(
                    r#"[{{"sha":"{sha_head}","commit":{{"message":"feat: initial\n\nbody line","author":{{"name":"Jarven","email":"jarven@example.com","date":"2026-12-20T00:00:00Z"}}}},"parents":[{{"sha":"{sha_parent}"}}]}}]"#
                ),
            },
            ForgeHttpResponse {
                status: 200,
                body: r#"{"tree":[{"path":"README.md","type":"blob","sha":"b1","size":12,"mode":"100644"},{"path":"src","type":"tree","sha":"t1","mode":"040000"}]}"#
                    .into(),
            },
            ForgeHttpResponse {
                status: 200,
                body: "# GitHunk\nHello virtual repo\n".into(),
            },
            ForgeHttpResponse {
                status: 200,
                body: r#"{"files":[{"filename":"README.md","status":"modified","additions":1,"deletions":1,"patch":"@@ -1,1 +1,1 @@\n-old\n+new"}]}"#
                    .into(),
            },
            ForgeHttpResponse {
                status: 200,
                body: format!(
                    r#"[{{"name":"main","commit":{{"sha":"{sha_head}"}},"protected":true}},{{"name":"dev","commit":{{"sha":"{sha_parent}"}},"protected":false}}]"#
                ),
            },
        ]));

        let mut registry = ForgeRegistry::new();
        registry.register(Rc::new(GitHubForgeProvider::with_transport(
            transport as Arc<dyn ForgeHttpTransport>,
        )));
        let provider = Rc::new(ForgeOriginBackendProvider::new(Rc::new(registry)));
        let router = CompositeBackendRouter::new(RepoOrigin::Local).with_provider(provider);

        let gh_host = ["github", "com"].join(".");
        let repo = ForgeRepoRef {
            provider_id: "github".to_owned(),
            host: gh_host.clone(),
            namespace: "jarven97".to_owned(),
            name: "githunk".to_owned(),
        };
        let origin = forge_virtual_origin(&repo, Some("GitHub".to_owned()));
        let path = forge_virtual_path(&repo);
        assert!(router.supports(&origin));

        futures::executor::block_on(async {
            let bundle = router.connect(origin.clone()).await.expect("connect forge");
            assert_eq!(bundle.origin, origin);
            assert!(bundle.capabilities.is_readonly);

            let snapshot = bundle
                .read
                .load_snapshot_head_only(path.clone())
                .await
                .expect("head snapshot");
            assert_eq!(snapshot.branch, "main");
            assert_eq!(snapshot.remotes.len(), 1);
            let remote_url = snapshot.remote_url.as_deref().unwrap();
            assert!(remote_url.contains(&gh_host));
            assert!(remote_url.contains("jarven97/githunk"));

            let history = bundle
                .read
                .load_history_page_with_visibility(
                    snapshot.context.clone(),
                    20,
                    HistoryVisibility::default(),
                )
                .await
                .expect("history");
            assert_eq!(history.commits.len(), 1);
            assert_eq!(history.commits[0].subject.as_str(), "feat: initial");

            let files = bundle
                .read
                .list_repository_files(snapshot.context.clone())
                .await
                .expect("tree files");
            assert_eq!(files, vec![PathBuf::from("README.md")]);

            let preview = bundle
                .read
                .load_repo_file_content(snapshot.context.clone(), PathBuf::from("README.md"))
                .await
                .expect("file preview");
            assert!(matches!(
                preview.content,
                RepoFilePreviewContent::Text { is_markdown: true, .. }
            ));

            let oid = parse_oid(sha_head).unwrap();
            let diffs = bundle
                .read
                .load_commit_file_diffs(snapshot.context.clone(), oid, Vec::new())
                .await
                .expect("commit diffs");
            assert_eq!(diffs.len(), 1);
            assert_eq!(diffs[0].added, 1);
            assert_eq!(diffs[0].removed, 1);
            assert!(diffs[0].rows.len() >= 4);

            bundle
                .write
                .checkout_branch(snapshot.context.clone(), "dev".to_owned())
                .await
                .expect("checkout dev");
            let updated = bundle
                .read
                .load_snapshot_head_only(path)
                .await
                .expect("updated snapshot");
            assert_eq!(updated.branch, "dev");
        });
    }
}
