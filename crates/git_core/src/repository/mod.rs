mod badge;
pub(crate) mod refs;
mod worktrees;

pub use crate::error::SnapshotError;
pub use crate::remote::RemoteInfo;
pub use badge::{RepoBadgeStatus, RepoOperationBadge, inspect_repo_badge_status};

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

pub use refs::{
    LocalRefsSnapshot, RemoteAndTagRefsSnapshot, load_local_refs, load_remote_and_tag_refs,
};
use refs::{
    branch_name, compute_snapshot_refs_fingerprint, git_remote_and_tag_refs_stamp,
    load_local_refs_gix, parse_oid_hex, remotes, sidebar_fingerprint, sidebar_refs, stashes,
};
use worktrees::{submodules, worktrees_with_options};

use crate::cli_runner::GitCli;
use crate::context::{RepoContext, RepoContextExt};
use crate::status::FileChange;
use crate::watcher::WatchScope;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct WorktreeInfo {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub is_current: bool,
    pub is_main: bool,
    pub uncommitted_changes: usize,
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct StashInfo {
    pub oid: [u8; 20],
    pub reference: String,
    pub subject: String,
}

/// Sub-stage duration breakdown (in milliseconds) captured during snapshot
/// loading or incremental refresh so performance logs can attribute latency
/// across refs, working-tree status, stashes, submodules, and worktrees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

#[derive(Clone, Debug)]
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

/// Reads everything the commit graph and the sidebar need, without touching
/// the working tree.
///
/// This is the cheap half of [`load_snapshot`]: opening the repository and
/// reading the refs costs milliseconds, while walking the working tree for
/// status, worktrees, stashes and submodules can cost hundreds. Callers that
/// want to paint something immediately load this first and fill the rest in
/// with [`load_snapshot`] afterwards.
/// Minimal bootstrap snapshot that reads only `HEAD`, `MERGE_HEAD`, and
/// configured remote URLs without walking any references.
///
/// Designed for Graph-First startup on repositories with 100k+ refs: completes
/// in a few milliseconds so the commit graph can start immediately while
/// sidebar refs and working-tree status stream in behind skeleton placeholders.
pub fn load_snapshot_head_only(
    path: impl AsRef<std::path::Path>,
) -> Result<RepoSnapshot, SnapshotError> {
    let context = RepoContext::open(path)?;
    let repo = crate::open_repo_cached(&context.work_dir)?;
    let branch = branch_name(&repo)?;
    let head = repo
        .head_id()
        .ok()
        .and_then(|head| head.detach().as_slice().try_into().ok());
    let remotes = remotes(&repo);
    let remote_url = crate::remote::remote_url_from_remotes(&remotes);
    let merge_head = read_merge_head(&context.git_dir);
    let cherry_pick_head = read_cherry_pick_head(&context.git_dir);
    let revert_head = read_revert_head(&context.git_dir);
    let rebase_in_progress = crate::rewrite::rebase_in_progress(&context);
    let bisect_in_progress = is_bisect_in_progress(&context.git_dir);
    let mut branches: Vec<Arc<str>> = Vec::new();
    let mut branch_tips: Vec<(Arc<str>, [u8; 20])> = Vec::new();
    if branch != "HEAD" {
        let branch_arc: Arc<str> = Arc::from(branch.as_str());
        branches.push(Arc::clone(&branch_arc));
        if let Some(oid) = head {
            branch_tips.push((branch_arc, oid));
        }
    }
    let mut snapshot = RepoSnapshot {
        context,
        branch,
        head,
        merge_head,
        cherry_pick_head,
        revert_head,
        rebase_in_progress,
        bisect_in_progress,
        branches,
        remote_branches: Vec::new(),
        tags: Vec::new(),
        branch_tips,
        tag_tips: Vec::new(),
        branch_upstreams: Vec::new(),
        remotes,
        remote_url,
        refs_fingerprint: 0,
        sidebar_fingerprint: 0,
        remote_and_tag_refs_stamp: None,
        stashes: Vec::new(),
        worktrees: Vec::new(),
        submodules: Vec::new(),
        changes: Vec::new(),
    };
    snapshot.refs_fingerprint = compute_snapshot_refs_fingerprint(&snapshot);
    snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
    Ok(snapshot)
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

    let mut branches = local.branches;
    if !branches.iter().any(|b| b.as_ref() == snapshot.branch) {
        branches.insert(0, Arc::from(snapshot.branch.as_str()));
    }
    snapshot.branches = branches;
    snapshot.branch_tips = merged_tips;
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

    snapshot.remote_branches = remote_tags.remote_branches;
    snapshot.branch_tips = merged_tips;
    snapshot.tags = remote_tags.tags;
    snapshot.tag_tips = remote_tags.tag_tips;
    snapshot.remote_and_tag_refs_stamp = git_remote_and_tag_refs_stamp(&snapshot.context);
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
    target.sidebar_fingerprint = sidebar_fingerprint(target);
}

pub fn load_snapshot_fast(
    path: impl AsRef<std::path::Path>,
) -> Result<RepoSnapshot, SnapshotError> {
    let context = RepoContext::open(path)?;
    snapshot_refs(context)
}

pub fn load_snapshot(
    path: impl AsRef<std::path::Path>,
    cli: &GitCli,
) -> Result<RepoSnapshot, SnapshotError> {
    load_snapshot_with_parents(path, Vec::new(), cli)
}

pub fn load_snapshot_with_parents(
    path: impl AsRef<std::path::Path>,
    parent_stack: Vec<PathBuf>,
    cli: &GitCli,
) -> Result<RepoSnapshot, SnapshotError> {
    let (snapshot, _) = load_snapshot_with_parents_with_timings(path, parent_stack, cli)?;
    Ok(snapshot)
}

pub fn load_snapshot_with_parents_with_timings(
    path: impl AsRef<std::path::Path>,
    parent_stack: Vec<PathBuf>,
    cli: &GitCli,
) -> Result<(RepoSnapshot, SnapshotRefreshTimings), SnapshotError> {
    let refs_started = Instant::now();
    let context = RepoContext::open_with_parents(path, parent_stack)?;
    let snapshot = snapshot_refs(context)?;
    let refs_ms = refs_started.elapsed().as_millis() as u64;
    let (snapshot, mut timings) = load_working_tree_snapshot_with_timings(snapshot, cli, true)?;
    timings.full_reload = true;
    timings.refs_ms = refs_ms;
    Ok((snapshot, timings))
}

/// Fills in the working-tree half of a snapshot whose refs were already read.
///
/// [`load_snapshot`] reads the refs and then walks the working tree. Callers
/// that painted from [`load_snapshot_fast`] already have the refs, so redoing
/// that work would mean opening the repository and walking every reference a
/// second time before the status scan even starts. Handing the earlier
/// snapshot back in skips it: the refs are reused, and only status, stashes,
/// worktrees, submodules and the remote URL are read here.
///
/// The refs are deliberately not re-read. A branch that moved between the two
/// calls is picked up by the file watcher, while re-reading them here would
/// make every open pay for a second full reference walk.
pub fn load_working_tree_snapshot(
    snapshot: RepoSnapshot,
    cli: &GitCli,
) -> Result<RepoSnapshot, SnapshotError> {
    load_working_tree_snapshot_with_options(snapshot, cli, true)
}

pub fn load_working_tree_snapshot_with_options(
    snapshot: RepoSnapshot,
    cli: &GitCli,
    scan_other_worktrees: bool,
) -> Result<RepoSnapshot, SnapshotError> {
    let (snapshot, _) =
        load_working_tree_snapshot_with_timings(snapshot, cli, scan_other_worktrees)?;
    Ok(snapshot)
}

fn load_working_tree_snapshot_with_timings(
    mut snapshot: RepoSnapshot,
    cli: &GitCli,
    scan_other_worktrees: bool,
) -> Result<(RepoSnapshot, SnapshotRefreshTimings), SnapshotError> {
    let work_dir = snapshot.context.work_dir.clone();
    let repo = crate::open_repo_cached(&work_dir)?;
    let branch_tips = &snapshot.branch_tips;
    let branch_upstreams = &snapshot.branch_upstreams;
    // Every read is independent, so they all run at once: the status walk is
    // the long one, and the worktree scan — a second walk over every linked
    // checkout — used to run after it on the calling thread, which made opening
    // a repository wait for two full disk sweeps instead of one. The repository
    // handle is not `Sync`, so each thread opens its own; that costs a few
    // milliseconds and buys back the whole second scan.
    let (
        (changes, status_ms),
        (stash_list, stashes_ms),
        (submodule_list, submodules_ms),
        (mut worktree_list, worktrees_ms),
    ) = std::thread::scope(|scope| {
        let status_dir = work_dir.clone();
        let status = scope.spawn(move || {
            let t = Instant::now();
            let repo = crate::open_repo_cached(&status_dir)?;
            let res = crate::status::list_changes_smart(&repo, cli, &status_dir)?;
            Ok::<_, SnapshotError>((res, t.elapsed().as_millis() as u64))
        });
        let submodule_list = scope.spawn(|| {
            let t = Instant::now();
            let res = submodules(&work_dir)?;
            Ok::<_, SnapshotError>((res, t.elapsed().as_millis() as u64))
        });
        let worktree_dir = work_dir.clone();
        let worktree_list = scope.spawn(move || {
            let t = Instant::now();
            let res = worktrees_with_options(
                &worktree_dir,
                cli,
                branch_tips,
                branch_upstreams,
                scan_other_worktrees,
                None,
            )?;
            Ok::<_, SnapshotError>((res, t.elapsed().as_millis() as u64))
        });
        let stash_started = Instant::now();
        let stash_list = stashes(&repo, cli, &work_dir)?;
        let stashes_ms = stash_started.elapsed().as_millis() as u64;
        let changes = match status.join() {
            Ok(result) => result?,
            Err(_) => return Err(SnapshotError::StatusTaskPanicked),
        };
        let submodule_list = match submodule_list.join() {
            Ok(result) => result?,
            Err(_) => return Err(SnapshotError::StatusTaskPanicked),
        };
        let worktree_list = match worktree_list.join() {
            Ok(result) => result?,
            Err(_) => return Err(SnapshotError::StatusTaskPanicked),
        };
        Ok::<_, SnapshotError>((
            changes,
            (stash_list, stashes_ms),
            submodule_list,
            worktree_list,
        ))
    })?;
    // The worktree scan counted the other checkouts; the one on screen is
    // counted by the status above, which knows the list rather than just its
    // length.
    let current_changes = changes.len();
    if let Some(current) = worktree_list
        .iter_mut()
        .find(|worktree| worktree.is_current)
    {
        current.uncommitted_changes = current_changes;
    }
    snapshot.merge_head = read_merge_head(&snapshot.context.git_dir);
    snapshot.cherry_pick_head = read_cherry_pick_head(&snapshot.context.git_dir);
    snapshot.revert_head = read_revert_head(&snapshot.context.git_dir);
    snapshot.rebase_in_progress = crate::rewrite::rebase_in_progress(&snapshot.context);
    snapshot.bisect_in_progress = is_bisect_in_progress(&snapshot.context.git_dir);
    snapshot.changes = changes;
    if snapshot.remote_url.is_none() {
        snapshot.remote_url = crate::remote::remote_url_from_remotes(&snapshot.remotes);
    }
    snapshot.stashes = stash_list;
    snapshot.worktrees = worktree_list;
    snapshot.submodules = submodule_list;
    snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
    let timings = SnapshotRefreshTimings {
        full_reload: false,
        refs_ms: 0,
        remote_tags_skipped: false,
        status_ms,
        stashes_ms,
        submodules_ms,
        worktrees_ms,
    };
    Ok((snapshot, timings))
}

/// Incrementally refreshes an existing [`RepoSnapshot`] according to `scope`,
/// avoiding redundant ref walks, `.gitmodules` reads, stash queries, and
/// non-current worktree `git status` subprocesses when only a subset of the
/// repository changed.
pub fn refresh_snapshot_scoped(
    previous: &RepoSnapshot,
    scope: WatchScope,
    scan_other_worktrees: bool,
    cli: &GitCli,
) -> Result<RepoSnapshot, SnapshotError> {
    let (snapshot, _) =
        refresh_snapshot_scoped_with_timings(previous, scope, scan_other_worktrees, cli)?;
    Ok(snapshot)
}

pub fn refresh_snapshot_scoped_with_timings(
    previous: &RepoSnapshot,
    scope: WatchScope,
    scan_other_worktrees: bool,
    cli: &GitCli,
) -> Result<(RepoSnapshot, SnapshotRefreshTimings), SnapshotError> {
    let work_dir = previous.context.work_dir.clone();
    // Ultra-fast path: ordinary working-tree file edit with no metadata change.
    if scope.is_worktree_files_only() && !scan_other_worktrees {
        let status_started = Instant::now();
        let repo = crate::open_repo_cached(&work_dir)?;
        let changes = crate::status::list_changes_smart(&repo, cli, &work_dir)?;
        let status_ms = status_started.elapsed().as_millis() as u64;
        let mut snapshot = previous.clone();
        let current_changes = changes.len();
        if let Some(current) = snapshot
            .worktrees
            .iter_mut()
            .find(|worktree| worktree.is_current)
        {
            current.uncommitted_changes = current_changes;
        }
        snapshot.merge_head = read_merge_head(&snapshot.context.git_dir);
        snapshot.cherry_pick_head = read_cherry_pick_head(&snapshot.context.git_dir);
        snapshot.revert_head = read_revert_head(&snapshot.context.git_dir);
        snapshot.rebase_in_progress = crate::rewrite::rebase_in_progress(&snapshot.context);
        snapshot.bisect_in_progress = is_bisect_in_progress(&snapshot.context.git_dir);
        snapshot.changes = changes;
        snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
        let timings = SnapshotRefreshTimings {
            full_reload: false,
            refs_ms: 0,
            remote_tags_skipped: true,
            status_ms,
            stashes_ms: 0,
            submodules_ms: 0,
            worktrees_ms: 0,
        };
        return Ok((snapshot, timings));
    }

    let refresh_refs = scope.intersects(
        WatchScope::REFS_OR_HEAD
            .union(WatchScope::CONFIG)
            .union(WatchScope::WORKTREES_META),
    );
    let mut refs_ms = 0u64;
    let mut remote_tags_skipped = !refresh_refs;
    let mut snapshot = if refresh_refs {
        let refs_started = Instant::now();
        let current_remote_tag_stamp = git_remote_and_tag_refs_stamp(&previous.context);
        let mut fresh = if previous.remote_and_tag_refs_stamp.is_some()
            && current_remote_tag_stamp == previous.remote_and_tag_refs_stamp
        {
            remote_tags_skipped = true;
            snapshot_local_refs_preserving_remote_and_tags(previous)?
        } else {
            snapshot_refs(previous.context.clone())?
        };
        refs_ms = refs_started.elapsed().as_millis() as u64;
        fresh.stashes = previous.stashes.clone();
        fresh.worktrees = previous.worktrees.clone();
        fresh.submodules = previous.submodules.clone();
        fresh.changes = previous.changes.clone();
        fresh
    } else {
        previous.clone()
    };

    let refresh_changes =
        scope.intersects(WatchScope::WORKTREE_FILES.union(WatchScope::REFS_OR_HEAD));
    let refresh_submodules =
        scope.intersects(WatchScope::SUBMODULES.union(WatchScope::REFS_OR_HEAD));
    let refresh_stashes = scope.intersects(WatchScope::STASH.union(WatchScope::REFS_OR_HEAD));
    let refresh_worktrees = scan_other_worktrees
        || scope.intersects(WatchScope::WORKTREES_META.union(WatchScope::REFS_OR_HEAD));

    let prev_counts: HashMap<PathBuf, usize> = previous
        .worktrees
        .iter()
        .map(|wt| (wt.path.clone(), wt.uncommitted_changes))
        .collect();
    let branch_tips = &snapshot.branch_tips;
    let branch_upstreams = &snapshot.branch_upstreams;
    let repo = crate::open_repo_cached(&work_dir)?;

    let (
        (changes, status_ms),
        (stash_list, stashes_ms),
        (submodule_list, submodules_ms),
        (worktree_list, worktrees_ms),
    ) = std::thread::scope(|scope| {
        let status_handle = refresh_changes.then(|| {
            let status_dir = work_dir.clone();
            scope.spawn(move || {
                let t = Instant::now();
                let repo = crate::open_repo_cached(&status_dir)?;
                let res = crate::status::list_changes_smart(&repo, cli, &status_dir)?;
                Ok::<_, SnapshotError>((res, t.elapsed().as_millis() as u64))
            })
        });
        let submodule_handle = refresh_submodules.then(|| {
            scope.spawn(|| {
                let t = Instant::now();
                let res = submodules(&work_dir)?;
                Ok::<_, SnapshotError>((res, t.elapsed().as_millis() as u64))
            })
        });
        let worktree_handle = refresh_worktrees.then(|| {
            let worktree_dir = work_dir.clone();
            let prev_counts_ref = &prev_counts;
            scope.spawn(move || {
                let t = Instant::now();
                let res = worktrees_with_options(
                    &worktree_dir,
                    cli,
                    branch_tips,
                    branch_upstreams,
                    scan_other_worktrees,
                    Some(prev_counts_ref),
                )?;
                Ok::<_, SnapshotError>((res, t.elapsed().as_millis() as u64))
            })
        });
        let (stash_list, stashes_ms) = if refresh_stashes {
            let t = Instant::now();
            (
                Some(stashes(&repo, cli, &work_dir)?),
                t.elapsed().as_millis() as u64,
            )
        } else {
            (None, 0)
        };
        let (changes, status_ms) = match status_handle {
            Some(handle) => match handle.join() {
                Ok(result) => {
                    let (res, ms) = result?;
                    (Some(res), ms)
                }
                Err(_) => return Err(SnapshotError::StatusTaskPanicked),
            },
            None => (None, 0),
        };
        let (submodule_list, submodules_ms) = match submodule_handle {
            Some(handle) => match handle.join() {
                Ok(result) => {
                    let (res, ms) = result?;
                    (Some(res), ms)
                }
                Err(_) => return Err(SnapshotError::StatusTaskPanicked),
            },
            None => (None, 0),
        };
        let (worktree_list, worktrees_ms) = match worktree_handle {
            Some(handle) => match handle.join() {
                Ok(result) => {
                    let (res, ms) = result?;
                    (Some(res), ms)
                }
                Err(_) => return Err(SnapshotError::StatusTaskPanicked),
            },
            None => (None, 0),
        };
        Ok::<_, SnapshotError>((
            (changes, status_ms),
            (stash_list, stashes_ms),
            (submodule_list, submodules_ms),
            (worktree_list, worktrees_ms),
        ))
    })?;

    if let Some(changes) = changes {
        snapshot.changes = changes;
    }
    if let Some(stash_list) = stash_list {
        snapshot.stashes = stash_list;
    }
    if let Some(submodule_list) = submodule_list {
        snapshot.submodules = submodule_list;
    }
    if let Some(worktree_list) = worktree_list {
        snapshot.worktrees = worktree_list;
    }
    let current_changes = snapshot.changes.len();
    if let Some(current) = snapshot
        .worktrees
        .iter_mut()
        .find(|worktree| worktree.is_current)
    {
        current.uncommitted_changes = current_changes;
    }
    snapshot.merge_head = read_merge_head(&snapshot.context.git_dir);
    snapshot.cherry_pick_head = read_cherry_pick_head(&snapshot.context.git_dir);
    snapshot.revert_head = read_revert_head(&snapshot.context.git_dir);
    snapshot.rebase_in_progress = crate::rewrite::rebase_in_progress(&snapshot.context);
    snapshot.bisect_in_progress = is_bisect_in_progress(&snapshot.context.git_dir);
    snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
    let timings = SnapshotRefreshTimings {
        full_reload: false,
        refs_ms,
        remote_tags_skipped,
        status_ms,
        stashes_ms,
        submodules_ms,
        worktrees_ms,
    };
    Ok((snapshot, timings))
}

fn snapshot_refs(context: RepoContext) -> Result<RepoSnapshot, SnapshotError> {
    let work_dir = context.work_dir.clone();
    let repo = crate::open_repo_cached(&work_dir)?;
    let branch = branch_name(&repo)?;
    let head = repo
        .head_id()
        .ok()
        .and_then(|head| head.detach().as_slice().try_into().ok());
    let mut sidebar_refs = sidebar_refs(&repo)?;
    if !sidebar_refs.branches.iter().any(|b| b.as_ref() == branch) {
        sidebar_refs.branches.insert(0, Arc::from(branch.as_str()));
    }
    let remotes = remotes(&repo);
    let remote_url = crate::remote::remote_url_from_remotes(&remotes);
    let merge_head = read_merge_head(&context.git_dir);
    let cherry_pick_head = read_cherry_pick_head(&context.git_dir);
    let revert_head = read_revert_head(&context.git_dir);
    let rebase_in_progress = crate::rewrite::rebase_in_progress(&context);
    let bisect_in_progress = is_bisect_in_progress(&context.git_dir);
    let remote_and_tag_refs_stamp = git_remote_and_tag_refs_stamp(&context);
    let mut snapshot = RepoSnapshot {
        context,
        branch,
        head,
        merge_head,
        cherry_pick_head,
        revert_head,
        rebase_in_progress,
        bisect_in_progress,
        branches: sidebar_refs.branches,
        remote_branches: sidebar_refs.remote_branches,
        tags: sidebar_refs.tags,
        branch_tips: sidebar_refs.branch_tips,
        tag_tips: sidebar_refs.tag_tips,
        branch_upstreams: sidebar_refs.branch_upstreams,
        remotes,
        remote_url,
        refs_fingerprint: 0,
        sidebar_fingerprint: 0,
        remote_and_tag_refs_stamp,
        stashes: Vec::new(),
        worktrees: Vec::new(),
        submodules: Vec::new(),
        changes: Vec::new(),
    };
    snapshot.refs_fingerprint = compute_snapshot_refs_fingerprint(&snapshot);
    snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
    Ok(snapshot)
}

/// Fast local-ref refresh used when `packed-refs`, `refs/remotes/*`, and
/// `refs/tags/*` have not changed since `previous` was loaded. Reads only
/// `HEAD`, configured remotes, and `refs/heads/*` via `gix` while preserving
/// cached remote branches and tags from `previous`.
fn snapshot_local_refs_preserving_remote_and_tags(
    previous: &RepoSnapshot,
) -> Result<RepoSnapshot, SnapshotError> {
    let context = previous.context.clone();
    let repo = crate::open_repo_cached(&context.work_dir)?;
    let branch = branch_name(&repo)?;
    let head = repo
        .head_id()
        .ok()
        .and_then(|head| head.detach().as_slice().try_into().ok());
    let local = load_local_refs_gix(&repo)?;
    let mut branches = local.branches;
    if !branches.iter().any(|b| b.as_ref() == branch) {
        branches.insert(0, Arc::from(branch.as_str()));
    }
    let remote_set: std::collections::HashSet<&str> =
        previous.remote_branches.iter().map(Arc::as_ref).collect();
    let mut branch_tips: Vec<(Arc<str>, [u8; 20])> = previous
        .branch_tips
        .iter()
        .filter(|(name, _)| remote_set.contains(name.as_ref()))
        .cloned()
        .collect();
    branch_tips.extend(local.branch_tips);
    branch_tips.sort_unstable();
    branch_tips.dedup();
    let remotes = remotes(&repo);
    let remote_url = crate::remote::remote_url_from_remotes(&remotes);
    let merge_head = read_merge_head(&context.git_dir);
    let cherry_pick_head = read_cherry_pick_head(&context.git_dir);
    let revert_head = read_revert_head(&context.git_dir);
    let rebase_in_progress = crate::rewrite::rebase_in_progress(&context);
    let bisect_in_progress = is_bisect_in_progress(&context.git_dir);
    let mut snapshot = RepoSnapshot {
        context,
        branch,
        head,
        merge_head,
        cherry_pick_head,
        revert_head,
        rebase_in_progress,
        bisect_in_progress,
        branches,
        remote_branches: previous.remote_branches.clone(),
        tags: previous.tags.clone(),
        branch_tips,
        tag_tips: previous.tag_tips.clone(),
        branch_upstreams: local.branch_upstreams,
        remotes,
        remote_url,
        refs_fingerprint: 0,
        sidebar_fingerprint: 0,
        remote_and_tag_refs_stamp: previous.remote_and_tag_refs_stamp,
        stashes: Vec::new(),
        worktrees: Vec::new(),
        submodules: Vec::new(),
        changes: Vec::new(),
    };
    snapshot.refs_fingerprint = compute_snapshot_refs_fingerprint(&snapshot);
    snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
    Ok(snapshot)
}

/// Computes a fast (< 1ms) stamp over `.git` metadata files (`HEAD`, reflog/refs,
/// `packed-refs`, `config`, merge/rebase/bisect state, `.gitmodules`, linked
/// worktrees, and up to 1,024 loose refs). Returns `None` when loose refs
/// exceed the budget so callers fall back to normal repository scanning.
pub fn git_metadata_stamp(context: &RepoContext) -> Option<u64> {
    refs::git_metadata_stamp(context)
}

/// Computes a combined stamp covering `.git` metadata plus `.git/index`.
pub fn git_index_and_metadata_stamp(context: &RepoContext) -> Option<u64> {
    refs::git_index_and_metadata_stamp(context)
}

fn read_oid_head(git_dir: &std::path::Path, file: &str) -> Option<[u8; 20]> {
    let content = std::fs::read_to_string(git_dir.join(file)).ok()?;
    let first_line = content.lines().find(|line| !line.trim().is_empty())?;
    parse_oid_hex(first_line.trim())
}

fn read_merge_head(git_dir: &std::path::Path) -> Option<[u8; 20]> {
    read_oid_head(git_dir, "MERGE_HEAD")
}

fn read_cherry_pick_head(git_dir: &std::path::Path) -> Option<[u8; 20]> {
    read_oid_head(git_dir, "CHERRY_PICK_HEAD")
}

fn read_revert_head(git_dir: &std::path::Path) -> Option<[u8; 20]> {
    read_oid_head(git_dir, "REVERT_HEAD")
}

fn is_bisect_in_progress(git_dir: &std::path::Path) -> bool {
    git_dir.join("BISECT_START").exists()
}

#[cfg(test)]
mod tests;
