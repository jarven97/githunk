use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::context::RepoContext;
use crate::status::FileChange;

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteInfo {
    pub name: String,
    pub fetch_url: String,
    pub push_url: Option<String>,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeInfo {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub is_current: bool,
    pub is_main: bool,
    pub uncommitted_changes: usize,
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub struct StashInfo {
    pub oid: [u8; 20],
    pub reference: String,
    pub subject: String,
}

/// Sub-stage duration breakdown (in milliseconds) captured during snapshot
/// loading or incremental refresh so performance logs can attribute latency
/// across refs, working-tree status, stashes, submodules, and worktrees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRefreshTimings {
    pub full_reload: bool,
    pub refs_ms: u64,
    pub remote_tags_skipped: bool,
    pub status_ms: u64,
    pub stashes_ms: u64,
    pub submodules_ms: u64,
    pub worktrees_ms: u64,
}

impl SnapshotRefreshTimings {
    pub fn format_breakdown(&self) -> String {
        let mode = if self.full_reload { "full" } else { "scoped" };
        let refs_tag = if self.remote_tags_skipped {
            "[local-only]"
        } else {
            ""
        };
        format!(
            "mode={mode}, refs={}ms{refs_tag}, status={}ms, stashes={}ms, submodules={}ms, worktrees={}ms",
            self.refs_ms, self.status_ms, self.stashes_ms, self.submodules_ms, self.worktrees_ms,
        )
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LocalRefsSnapshot {
    pub branches: Vec<Arc<str>>,
    pub branch_tips: Vec<(Arc<str>, [u8; 20])>,
    #[serde(default)]
    pub branch_tip_times: Vec<(Arc<str>, i64)>,
    pub branch_upstreams: Vec<(Arc<str>, Arc<str>)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RemoteAndTagRefsSnapshot {
    pub remote_branches: Vec<Arc<str>>,
    pub remote_branch_tips: Vec<(Arc<str>, [u8; 20])>,
    #[serde(default)]
    pub remote_branch_tip_times: Vec<(Arc<str>, i64)>,
    pub tags: Vec<Arc<str>>,
    pub tag_tips: Vec<(Arc<str>, [u8; 20])>,
}

/// Active multi-step Git operation state detected from `.git/` sentinel files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RepoOperationBadge {
    Merging,
    Rebasing,
    CherryPicking,
    Reverting,
    Bisecting,
}

/// Lightweight, read-only status summary for a repository card in the Workbench (Hub).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoBadgeStatus {
    /// True when the path does not exist on disk or is no longer a valid Git repository.
    pub missing: bool,
    /// Current branch name when HEAD is symbolic (including unborn branches).
    pub branch: Option<String>,
    /// Short commit OID when HEAD is detached.
    pub detached_short_oid: Option<String>,
    /// True when the repository has no commits yet (`HEAD` points to an unborn branch).
    pub is_unborn: bool,
    /// True when this checkout is a linked worktree (`git_dir != common_dir`).
    pub is_linked_worktree: bool,
    /// Active merge / rebase / cherry-pick / revert / bisect operation, if any.
    pub operation: Option<RepoOperationBadge>,
    /// True when the current branch has a configured upstream tracking ref that resolves.
    pub has_upstream: bool,
    /// Commits reachable from `HEAD` but not from its upstream tracking branch.
    pub ahead: usize,
    /// Commits reachable from upstream tracking branch but not from `HEAD`.
    pub behind: usize,
    /// Number of files with staged changes (excluding conflicted files).
    pub staged: usize,
    /// Number of tracked files with unstaged working-tree changes (excluding conflicted files).
    pub unstaged: usize,
    /// Number of untracked files.
    pub untracked: usize,
    /// Number of unmerged/conflicted files.
    pub conflicted: usize,
}

impl RepoBadgeStatus {
    pub fn is_clean(&self) -> bool {
        !self.missing
            && self.staged == 0
            && self.unstaged == 0
            && self.untracked == 0
            && self.conflicted == 0
    }

    pub fn total_changes(&self) -> usize {
        self.staged + self.unstaged + self.untracked + self.conflicted
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RepoSnapshot {
    pub context: RepoContext,
    pub branch: String,
    pub head: Option<[u8; 20]>,
    /// Commit OID from `.git/MERGE_HEAD` when a merge or pull is in progress.
    pub merge_head: Option<[u8; 20]>,
    /// Commit OID from `.git/CHERRY_PICK_HEAD` when a cherry-pick is in progress.
    pub cherry_pick_head: Option<[u8; 20]>,
    /// Commit OID from `.git/REVERT_HEAD` when a revert is in progress.
    pub revert_head: Option<[u8; 20]>,
    /// Whether a rebase is currently stopped mid-way (`.git/rebase-merge` or `.git/rebase-apply`).
    pub rebase_in_progress: bool,
    /// Whether a `git bisect` session is currently active (`.git/BISECT_START`).
    pub bisect_in_progress: bool,
    pub branches: Vec<Arc<str>>,
    pub remote_branches: Vec<Arc<str>>,
    pub tags: Vec<Arc<str>>,
    /// The commit each local (`main`) and remote (`origin/main`) branch points
    /// at, so a branch can be operated on through the commit it references.
    pub branch_tips: Vec<(Arc<str>, [u8; 20])>,
    /// Commit Unix timestamp (seconds) for local and remote branch tips, used
    /// for recency-based sorting in the sidebar.
    #[serde(default)]
    pub branch_tip_times: Vec<(Arc<str>, i64)>,
    /// The commit each tag resolves to, with annotated tags peeled, so the
    /// sidebar can select the commit behind a tag without asking git again.
    pub tag_tips: Vec<(Arc<str>, [u8; 20])>,
    /// Local-to-remote tracking pairs (`("main", "origin/main")`).
    pub branch_upstreams: Vec<(Arc<str>, Arc<str>)>,
    /// Configured git remotes in this repository, including those without refs yet.
    pub remotes: Vec<RemoteInfo>,
    pub remote_url: Option<String>,
    pub refs_fingerprint: u64,
    pub sidebar_fingerprint: u64,
    /// Stamp over `packed-refs`, `refs/remotes/*`, and `refs/tags/*` captured
    /// when remote branches and tags were last loaded, so local-only refreshes
    /// (commit, stash, checkout) can skip re-scanning remote and tag refs.
    pub remote_and_tag_refs_stamp: Option<u64>,
    pub stashes: Vec<StashInfo>,
    pub worktrees: Vec<WorktreeInfo>,
    pub submodules: Vec<String>,
    pub initialized_submodules: Vec<String>,
    pub changes: Vec<FileChange>,
}

impl RepoSnapshot {
    /// Returns whether two snapshots represent identical repository state for
    /// sidebar, history, and working-tree views (assuming `changes` are sorted
    /// in the same order).
    pub fn is_equivalent_to(&self, other: &Self) -> bool {
        self.context.work_dir == other.context.work_dir
            && self.context.git_dir == other.context.git_dir
            && self.context.common_dir == other.context.common_dir
            && self.branch == other.branch
            && self.head == other.head
            && self.merge_head == other.merge_head
            && self.cherry_pick_head == other.cherry_pick_head
            && self.revert_head == other.revert_head
            && self.rebase_in_progress == other.rebase_in_progress
            && self.bisect_in_progress == other.bisect_in_progress
            && self.refs_fingerprint == other.refs_fingerprint
            && self.sidebar_fingerprint == other.sidebar_fingerprint
            && self.remote_url == other.remote_url
            && self.remotes == other.remotes
            && self.stashes == other.stashes
            && self.worktrees == other.worktrees
            && self.submodules == other.submodules
            && self.initialized_submodules == other.initialized_submodules
            && self.changes == other.changes
    }

    /// The commit a branch, remote branch or tag resolves to, when the
    /// snapshot read that ref. Used by the sidebar to jump to the commit
    /// behind the row the user clicked.
    pub fn ref_tip(&self, name: &str) -> Option<[u8; 20]> {
        self.branch_tips
            .iter()
            .chain(self.tag_tips.iter())
            .find(|(candidate, _)| candidate.as_ref() == name)
            .map(|(_, oid)| *oid)
    }

    /// The commit a `stash@{n}` reference points at.
    pub fn stash_tip(&self, reference: &str) -> Option<[u8; 20]> {
        self.stashes
            .iter()
            .find(|stash| stash.reference == reference)
            .map(|stash| stash.oid)
    }
}

pub fn compute_snapshot_refs_fingerprint(snapshot: &RepoSnapshot) -> u64 {
    compute_snapshot_refs_fingerprint_with_stash_log(snapshot, None)
}

pub fn compute_snapshot_refs_fingerprint_with_stash_log(
    snapshot: &RepoSnapshot,
    stash_log_bytes: Option<&[u8]>,
) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    snapshot.branches.hash(&mut hasher);
    snapshot.remote_branches.hash(&mut hasher);
    snapshot.tags.hash(&mut hasher);
    snapshot.branch_tips.hash(&mut hasher);
    snapshot.tag_tips.hash(&mut hasher);
    if let Some(stash_log) = stash_log_bytes {
        b"logs/refs/stash".hash(&mut hasher);
        stash_log.hash(&mut hasher);
    }
    hasher.finish()
}

pub fn sidebar_fingerprint(snapshot: &RepoSnapshot) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    snapshot.refs_fingerprint.hash(&mut hasher);
    snapshot.branch.hash(&mut hasher);
    snapshot.merge_head.hash(&mut hasher);
    snapshot.cherry_pick_head.hash(&mut hasher);
    snapshot.revert_head.hash(&mut hasher);
    snapshot.branches.hash(&mut hasher);
    snapshot.remote_branches.hash(&mut hasher);
    snapshot.tags.hash(&mut hasher);
    snapshot.branch_tip_times.hash(&mut hasher);
    snapshot.branch_upstreams.hash(&mut hasher);
    snapshot.remotes.hash(&mut hasher);
    snapshot.stashes.hash(&mut hasher);
    for worktree in &snapshot.worktrees {
        worktree.path.hash(&mut hasher);
        worktree.branch.hash(&mut hasher);
        worktree.is_current.hash(&mut hasher);
        worktree.is_main.hash(&mut hasher);
        worktree.ahead.hash(&mut hasher);
        worktree.behind.hash(&mut hasher);
    }
    snapshot.submodules.hash(&mut hasher);
    snapshot.initialized_submodules.hash(&mut hasher);
    hasher.finish()
}

/// Merges a freshly loaded [`LocalRefsSnapshot`] into an existing [`RepoSnapshot`]
/// while preserving any remote branches, tags, or working-tree state already present.
pub fn apply_local_refs(snapshot: &mut RepoSnapshot, local: LocalRefsSnapshot) {
    let remote_set: std::collections::HashSet<&str> =
        snapshot.remote_branches.iter().map(Arc::as_ref).collect();
    let mut merged_tips: Vec<(Arc<str>, [u8; 20])> = snapshot
        .branch_tips
        .iter()
        .filter(|(name, _)| remote_set.contains(name.as_ref()))
        .cloned()
        .collect();
    merged_tips.extend(local.branch_tips);
    merged_tips.sort_unstable();
    merged_tips.dedup();

    let mut merged_tip_times: Vec<(Arc<str>, i64)> = snapshot
        .branch_tip_times
        .iter()
        .filter(|(name, _)| remote_set.contains(name.as_ref()))
        .cloned()
        .collect();
    merged_tip_times.extend(local.branch_tip_times);
    merged_tip_times.sort_unstable();
    merged_tip_times.dedup_by(|a, b| a.0 == b.0);

    let mut branches = local.branches;
    if !branches.iter().any(|b| b.as_ref() == snapshot.branch) {
        branches.insert(0, Arc::from(snapshot.branch.as_str()));
    }
    snapshot.branches = branches;
    snapshot.branch_tips = merged_tips;
    snapshot.branch_tip_times = merged_tip_times;
    snapshot.branch_upstreams = local.branch_upstreams;
    snapshot.refs_fingerprint = compute_snapshot_refs_fingerprint(snapshot);
    snapshot.sidebar_fingerprint = sidebar_fingerprint(snapshot);
}

/// Merges a freshly loaded [`RemoteAndTagRefsSnapshot`] into an existing
/// [`RepoSnapshot`] without clobbering local branches or working-tree state.
pub fn apply_remote_and_tag_refs(
    snapshot: &mut RepoSnapshot,
    remote_tags: RemoteAndTagRefsSnapshot,
) {
    let local_set: std::collections::HashSet<&str> =
        snapshot.branches.iter().map(Arc::as_ref).collect();
    let mut merged_tips: Vec<(Arc<str>, [u8; 20])> = snapshot
        .branch_tips
        .iter()
        .filter(|(name, _)| local_set.contains(name.as_ref()))
        .cloned()
        .collect();
    merged_tips.extend(remote_tags.remote_branch_tips);
    merged_tips.sort_unstable();
    merged_tips.dedup();

    let mut merged_tip_times: Vec<(Arc<str>, i64)> = snapshot
        .branch_tip_times
        .iter()
        .filter(|(name, _)| local_set.contains(name.as_ref()))
        .cloned()
        .collect();
    merged_tip_times.extend(remote_tags.remote_branch_tip_times);
    merged_tip_times.sort_unstable();
    merged_tip_times.dedup_by(|a, b| a.0 == b.0);

    snapshot.remote_branches = remote_tags.remote_branches;
    snapshot.branch_tips = merged_tips;
    snapshot.branch_tip_times = merged_tip_times;
    snapshot.tags = remote_tags.tags;
    snapshot.tag_tips = remote_tags.tag_tips;
    snapshot.refs_fingerprint = compute_snapshot_refs_fingerprint(snapshot);
    snapshot.sidebar_fingerprint = sidebar_fingerprint(snapshot);
}

/// Merges only the working-tree half (`changes`, `stashes`, `worktrees`,
/// `submodules`, `merge_head`, `remote_url`) from `working_tree` into `target`
/// so concurrently loaded refs are never overwritten.
pub fn merge_working_tree_into(target: &mut RepoSnapshot, working_tree: RepoSnapshot) {
    target.merge_head = working_tree.merge_head;
    target.cherry_pick_head = working_tree.cherry_pick_head;
    target.revert_head = working_tree.revert_head;
    target.rebase_in_progress = working_tree.rebase_in_progress;
    target.bisect_in_progress = working_tree.bisect_in_progress;
    target.changes = working_tree.changes;
    if target.remote_url.is_none() {
        target.remote_url = working_tree.remote_url;
    }
    target.stashes = working_tree.stashes;
    target.worktrees = working_tree.worktrees;
    target.submodules = working_tree.submodules;
    target.initialized_submodules = working_tree.initialized_submodules;
    target.sidebar_fingerprint = sidebar_fingerprint(target);
}

fn parse_remote_host_path(remote: &str) -> Option<(String, String)> {
    let remote = remote.trim();
    let (scheme, host, path) = if let Some(rest) = remote.strip_prefix("git@") {
        let (host, path) = rest.split_once(':')?;
        ("https", host, path)
    } else {
        let (scheme, rest) = if let Some(rest) = remote.strip_prefix("https://") {
            ("https", rest)
        } else if let Some(rest) = remote.strip_prefix("http://") {
            ("http", rest)
        } else {
            let rest = remote.strip_prefix("ssh://")?;
            ("https", rest)
        };
        let authority_end = rest.find('/')?;
        let authority = &rest[..authority_end];
        let host = authority.rsplit('@').next().unwrap_or(authority);
        let host = host.split(':').next().unwrap_or(host);
        (scheme, host, &rest[authority_end + 1..])
    };
    let host = host.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let path = path
        .trim_end_matches('/')
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    if path.is_empty() {
        return None;
    }
    Some((format!("{scheme}://{host}/{path}"), host))
}

pub fn remote_web_url(remote: &str) -> Option<String> {
    parse_remote_host_path(remote).map(|(url, _)| url)
}

pub fn commit_url_from_remote(remote: &str, oid: &[u8; 20]) -> Option<String> {
    let (base_url, host) = parse_remote_host_path(remote)?;
    let commit_path = if host == "github.com" || host.contains("github.") {
        "commit"
    } else if host == "gitlab.com" || host.contains("gitlab.") {
        "-/commit"
    } else if host == "bitbucket.org" || host.contains("bitbucket.") {
        "commits"
    } else if host == "dev.azure.com" || host.ends_with(".visualstudio.com") {
        "commit"
    } else {
        return None;
    };
    Some(format!("{base_url}/{commit_path}/{}", crate::oid_hex(oid)))
}

pub fn tag_url_from_remote(remote: &str, tag: &str) -> Option<String> {
    let tag = tag.trim();
    if tag.is_empty() {
        return None;
    }
    let (base_url, host) = parse_remote_host_path(remote)?;
    if host == "github.com" || host.contains("github.") {
        Some(format!("{base_url}/releases/tag/{tag}"))
    } else if host == "gitlab.com" || host.contains("gitlab.") {
        Some(format!("{base_url}/-/tags/{tag}"))
    } else if host == "bitbucket.org" || host.contains("bitbucket.") {
        Some(format!("{base_url}/src/{tag}"))
    } else if host == "dev.azure.com" || host.ends_with(".visualstudio.com") {
        Some(format!("{base_url}?version=GT{tag}"))
    } else {
        None
    }
}

pub fn branch_url_from_remote(remote: &str, branch: &str) -> Option<String> {
    let branch = branch.trim();
    if branch.is_empty() {
        return None;
    }
    let (base_url, host) = parse_remote_host_path(remote)?;
    if host == "github.com" || host.contains("github.") {
        Some(format!("{base_url}/tree/{branch}"))
    } else if host == "gitlab.com" || host.contains("gitlab.") {
        Some(format!("{base_url}/-/tree/{branch}"))
    } else if host == "bitbucket.org" || host.contains("bitbucket.") {
        Some(format!("{base_url}/src/{branch}"))
    } else if host == "dev.azure.com" || host.ends_with(".visualstudio.com") {
        Some(format!("{base_url}?version=GB{branch}"))
    } else {
        None
    }
}
