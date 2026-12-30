use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::{
    AsyncRepoReadService, AsyncRepoWriteService, BackendError, BoxFuture, GitBackendCapabilities,
    NoopRepoWatchService, OriginBackendProvider, OriginConnectionState, RepoServiceBundle,
    UnsupportedAdvancedService,
};
use githunk_core::{
    ChangeKind, FileChange, RemoteInfo, RepoContext, RepoOrigin, RepoSnapshot, RepoTargetKind,
    ResolvedRepoTarget, compute_snapshot_refs_fingerprint, parse_oid, sidebar_fingerprint,
};
use githunk_plugin_forge_api::{
    ForgeBranch, ForgeError, ForgeProvider, ForgeRegistry, ForgeRepoRef, ForgeTag,
};

mod diff;
mod history;
mod remotes;
mod service;
#[cfg(test)]
mod tests;

use crate::{ImmutableShaCache, VirtualWorkspaceOverlay};
use diff::virtual_change_to_kind;
use history::{AllCommitsCacheEntry, HistoryPageCacheEntry};
use remotes::{CommitSource, VirtualRemote};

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

pub(super) fn map_forge_err(err: ForgeError) -> BackendError {
    match err {
        ForgeError::Unsupported(msg) => BackendError::Unsupported(msg),
        other => BackendError::Io(other.to_string()),
    }
}

pub(super) fn parse_sha_or_zero(sha: &str) -> [u8; 20] {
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

            let repo_meta = provider.get_repository(&repo).await.ok();
            let preferred_default = repo_meta
                .as_ref()
                .map(|meta| meta.default_branch.as_str())
                .map(str::trim)
                .filter(|name| !name.is_empty());

            let mut branches = provider.list_branches(&repo).await.map_err(map_forge_err)?;
            if let Some(default_name) = preferred_default
                && !branches.iter().any(|b| b.name == default_name)
            {
                let head_sha = provider
                    .list_commits(&repo, default_name, 1, 1)
                    .await
                    .ok()
                    .and_then(|commits| commits.into_iter().next())
                    .map(|c| c.sha)
                    .unwrap_or_default();
                branches.insert(
                    0,
                    ForgeBranch {
                        name: default_name.to_owned(),
                        commit_sha: head_sha,
                        is_protected: false,
                    },
                );
            }
            let default_branch = pick_default_branch(&branches, preferred_default);
            let (branch_name, head_sha) = match default_branch {
                Some(branch) => (branch.name.clone(), branch.commit_sha.clone()),
                None => (
                    preferred_default.unwrap_or("main").to_owned(),
                    String::new(),
                ),
            };

            let read_only = !provider.has_token(&repo.host);
            let service = Rc::new(ForgeVirtualBackendService::new(
                Rc::clone(&self.registry),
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

pub(super) fn pick_default_branch<'a>(
    branches: &'a [ForgeBranch],
    preferred_default: Option<&str>,
) -> Option<&'a ForgeBranch> {
    if let Some(preferred) = preferred_default.map(str::trim).filter(|s| !s.is_empty())
        && let Some(found) = branches.iter().find(|b| b.name == preferred)
    {
        return Some(found);
    }
    branches
        .iter()
        .find(|b| b.name == "main")
        .or_else(|| branches.iter().find(|b| b.name == "master"))
        .or_else(|| branches.first())
}

use history::FORGE_HISTORY_MAX_UNBOUNDED_LIMIT;

pub(super) const FORGE_MAX_COMMIT_SOURCES: usize = 4_096;
pub(super) const FORGE_MAX_COMMIT_PARENTS: usize = 4_096;
pub(super) const FORGE_MAX_HISTORY_REFS: usize = 32;
pub(super) const FORGE_MAX_HISTORY_COMMITS_PER_REF: usize = 1_000;
pub(super) const FORGE_MAX_ALL_COMMITS: usize = 2_000;
pub(super) const FORGE_MAX_REMOTE_ALL_COMMITS_REMOTES: usize = 16;
pub(super) const FORGE_MAX_REMOTE_ALL_COMMITS_PER_REMOTE: usize = 1_000;

fn new_lru<K: Eq + std::hash::Hash, V>(cap: usize) -> lru::LruCache<K, V> {
    lru::LruCache::new(std::num::NonZeroUsize::new(cap.max(1)).expect("non-zero lru cap"))
}

pub(super) struct ForgeVirtualBackendService {
    pub(super) registry: Rc<ForgeRegistry>,
    pub(super) provider: Rc<dyn ForgeProvider>,
    pub(super) repo: ForgeRepoRef,
    pub(super) virtual_root: PathBuf,
    pub(super) remote_https_url: String,
    pub(super) cache: ImmutableShaCache,
    pub(super) overlay: RefCell<VirtualWorkspaceOverlay>,
    pub(super) branches_cache: RefCell<Vec<ForgeBranch>>,
    pub(super) tags_cache: RefCell<Vec<ForgeTag>>,
    extra_remotes: RefCell<Vec<VirtualRemote>>,
    commit_sources: RefCell<lru::LruCache<[u8; 20], CommitSource>>,
    commit_parents: RefCell<lru::LruCache<[u8; 20], Vec<[u8; 20]>>>,
    history_pages: RefCell<lru::LruCache<String, HistoryPageCacheEntry>>,
    all_commits_cache: RefCell<AllCommitsCacheEntry>,
    remote_all_commits_cache: RefCell<lru::LruCache<String, AllCommitsCacheEntry>>,
}

impl ForgeVirtualBackendService {
    fn new(
        registry: Rc<ForgeRegistry>,
        provider: Rc<dyn ForgeProvider>,
        repo: ForgeRepoRef,
        base_branch: String,
        base_commit_sha: String,
        initial_branches: Vec<ForgeBranch>,
    ) -> Self {
        let virtual_root = forge_virtual_path(&repo);
        let remote_https_url = forge_https_remote_url(&repo);
        Self {
            registry,
            provider,
            repo,
            virtual_root,
            remote_https_url,
            cache: ImmutableShaCache::default(),
            overlay: RefCell::new(VirtualWorkspaceOverlay::new(base_branch, base_commit_sha)),
            branches_cache: RefCell::new(initial_branches),
            tags_cache: RefCell::new(Vec::new()),
            extra_remotes: RefCell::new(Vec::new()),
            commit_sources: RefCell::new(new_lru(FORGE_MAX_COMMIT_SOURCES)),
            commit_parents: RefCell::new(new_lru(FORGE_MAX_COMMIT_PARENTS)),
            history_pages: RefCell::new(new_lru(FORGE_MAX_HISTORY_REFS)),
            all_commits_cache: RefCell::new(AllCommitsCacheEntry::default()),
            remote_all_commits_cache: RefCell::new(new_lru(FORGE_MAX_REMOTE_ALL_COMMITS_REMOTES)),
        }
    }

    pub(super) fn clear_repo_caches(&self) {
        self.cache.clear();
        self.commit_sources.borrow_mut().clear();
        self.commit_parents.borrow_mut().clear();
        self.history_pages.borrow_mut().clear();
        *self.all_commits_cache.borrow_mut() = AllCommitsCacheEntry::default();
        self.remote_all_commits_cache.borrow_mut().clear();
    }

    fn virtual_git_dir(&self) -> PathBuf {
        PathBuf::from(format!("{}/.git", self.virtual_root.to_string_lossy()))
    }

    fn repo_context(&self) -> RepoContext {
        let git_dir = self.virtual_git_dir();
        RepoContext {
            work_dir: self.virtual_root.clone(),
            git_dir: git_dir.clone(),
            common_dir: git_dir,
            parent_stack: Vec::new(),
        }
    }

    pub(super) fn resolved_target(&self) -> ResolvedRepoTarget {
        ResolvedRepoTarget {
            root_work_dir: self.virtual_root.clone(),
            active_worktree: self.virtual_root.clone(),
            parent_stack: Vec::new(),
            common_dir: self.virtual_git_dir(),
            kind: RepoTargetKind::MainWorktree,
        }
    }

    pub(super) fn overlay_file_changes(&self) -> Vec<FileChange> {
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

    pub(super) fn build_snapshot(
        &self,
        branches: &[ForgeBranch],
        tags: &[ForgeTag],
    ) -> RepoSnapshot {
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

        let extra_remotes = self.extra_remotes.borrow();
        let extra_branch_count: usize = extra_remotes.iter().map(|r| r.branches.len()).sum();
        let mut remote_branches = Vec::with_capacity(branches.len() + extra_branch_count);
        let mut branch_tips = Vec::with_capacity(branches.len() * 2 + extra_branch_count);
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

        let mut remotes = Vec::with_capacity(1 + extra_remotes.len());
        remotes.push(RemoteInfo {
            name: "origin".to_owned(),
            fetch_url: self.remote_https_url.clone(),
            push_url: None,
        });
        for remote in extra_remotes.iter() {
            remotes.push(RemoteInfo {
                name: remote.name.clone(),
                fetch_url: remote.fetch_url.clone(),
                push_url: remote.push_url.clone(),
            });
            for b in &remote.branches {
                let oid = parse_sha_or_zero(&b.commit_sha);
                let remote_branch: Arc<str> = Arc::from(format!("{}/{}", remote.name, b.name));
                branch_tips.push((Arc::clone(&remote_branch), oid));
                remote_branches.push(remote_branch);
            }
        }
        drop(extra_remotes);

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
            branch_tip_times: Vec::new(),
            tag_tips,
            branch_upstreams,
            remotes,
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
}
