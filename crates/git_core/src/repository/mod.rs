mod refs;
mod worktrees;

pub use crate::error::SnapshotError;
pub use crate::remote::RemoteInfo;

use std::path::PathBuf;

use refs::{branch_name, parse_oid_hex, remotes, sidebar_fingerprint, sidebar_refs, stashes};
use worktrees::{submodules, worktrees};

use crate::cli_runner::GitCli;
use crate::context::RepoContext;
use crate::status::FileChange;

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

#[derive(Clone, Debug)]
pub struct RepoSnapshot {
    pub context: RepoContext,
    pub branch: String,
    pub head: Option<[u8; 20]>,
    /// Commit OID from `.git/MERGE_HEAD` when a merge or pull is in progress.
    pub merge_head: Option<[u8; 20]>,
    pub branches: Vec<String>,
    pub remote_branches: Vec<String>,
    pub tags: Vec<String>,
    /// The commit each local (`main`) and remote (`origin/main`) branch points
    /// at, so a branch can be operated on through the commit it references.
    pub branch_tips: Vec<(String, [u8; 20])>,
    /// The commit each tag resolves to, with annotated tags peeled, so the
    /// sidebar can select the commit behind a tag without asking git again.
    pub tag_tips: Vec<(String, [u8; 20])>,
    /// Local-to-remote tracking pairs (`("main", "origin/main")`).
    pub branch_upstreams: Vec<(String, String)>,
    /// Configured git remotes in this repository, including those without refs yet.
    pub remotes: Vec<RemoteInfo>,
    pub remote_url: Option<String>,
    pub refs_fingerprint: u64,
    pub sidebar_fingerprint: u64,
    pub stashes: Vec<StashInfo>,
    pub worktrees: Vec<WorktreeInfo>,
    pub submodules: Vec<String>,
    pub changes: Vec<FileChange>,
}

impl RepoSnapshot {
    /// The commit a branch, remote branch or tag resolves to, when the
    /// snapshot read that ref. Used by the sidebar to jump to the commit
    /// behind the row the user clicked.
    pub fn ref_tip(&self, name: &str) -> Option<[u8; 20]> {
        self.branch_tips
            .iter()
            .chain(self.tag_tips.iter())
            .find(|(candidate, _)| candidate == name)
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
    let context = RepoContext::open_with_parents(path, parent_stack)?;
    let snapshot = snapshot_refs(context)?;
    load_working_tree_snapshot(snapshot, cli)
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
    mut snapshot: RepoSnapshot,
    cli: &GitCli,
) -> Result<RepoSnapshot, SnapshotError> {
    let work_dir = snapshot.context.work_dir.clone();
    let repo = gix::open(&work_dir)?;
    let context_ref = &snapshot.context;
    let branch_tips = &snapshot.branch_tips;
    let branch_upstreams = &snapshot.branch_upstreams;
    // Every read is independent, so they all run at once: the status walk is
    // the long one, and the worktree scan — a second walk over every linked
    // checkout — used to run after it on the calling thread, which made opening
    // a repository wait for two full disk sweeps instead of one. The repository
    // handle is not `Sync`, so each thread opens its own; that costs a few
    // milliseconds and buys back the whole second scan.
    let (changes, remote_url, stash_list, submodule_list, mut worktree_list) =
        std::thread::scope(|scope| {
            let status_dir = work_dir.clone();
            let status = scope.spawn(move || {
                let repo = gix::open(&status_dir)?;
                crate::status::list_changes(&repo)
            });
            let remote = scope.spawn(|| crate::remote::load_remote_url(context_ref, cli));
            let submodule_list = scope.spawn(|| submodules(cli, &work_dir));
            let worktree_dir = work_dir.clone();
            let worktree_list =
                scope.spawn(move || worktrees(&worktree_dir, cli, branch_tips, branch_upstreams));
            let stash_list = stashes(&repo, cli, &work_dir);
            let changes = match status.join() {
                Ok(result) => result?,
                Err(_) => return Err(SnapshotError::StatusTaskPanicked),
            };
            let remote_url = match remote.join() {
                Ok(result) => result?,
                Err(_) => return Err(SnapshotError::StatusTaskPanicked),
            };
            let stash_list = stash_list?;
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
                remote_url,
                stash_list,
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
    snapshot.changes = changes;
    snapshot.remote_url = remote_url;
    snapshot.stashes = stash_list;
    snapshot.worktrees = worktree_list;
    snapshot.submodules = submodule_list;
    snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
    Ok(snapshot)
}

fn snapshot_refs(context: RepoContext) -> Result<RepoSnapshot, SnapshotError> {
    let work_dir = context.work_dir.clone();
    let repo = gix::open(&work_dir)?;
    let branch = branch_name(&repo)?;
    let head = repo
        .head_id()
        .ok()
        .and_then(|head| head.detach().as_slice().try_into().ok());
    let mut sidebar_refs = sidebar_refs(&repo)?;
    if !sidebar_refs.branches.contains(&branch) {
        sidebar_refs.branches.insert(0, branch.clone());
    }
    let remotes = remotes(&repo);
    let refs_fingerprint = sidebar_refs.fingerprint;
    let merge_head = read_merge_head(&context.git_dir);
    let mut snapshot = RepoSnapshot {
        context,
        branch,
        head,
        merge_head,
        branches: sidebar_refs.branches,
        remote_branches: sidebar_refs.remote_branches,
        tags: sidebar_refs.tags,
        branch_tips: sidebar_refs.branch_tips,
        tag_tips: sidebar_refs.tag_tips,
        branch_upstreams: sidebar_refs.branch_upstreams,
        remotes,
        remote_url: None,
        refs_fingerprint,
        sidebar_fingerprint: 0,
        stashes: Vec::new(),
        worktrees: Vec::new(),
        submodules: Vec::new(),
        changes: Vec::new(),
    };
    snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
    Ok(snapshot)
}

fn read_merge_head(git_dir: &std::path::Path) -> Option<[u8; 20]> {
    let content = std::fs::read_to_string(git_dir.join("MERGE_HEAD")).ok()?;
    let first_line = content.lines().find(|line| !line.trim().is_empty())?;
    parse_oid_hex(first_line.trim())
}

#[cfg(test)]
mod tests;
