use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use gix::bstr::ByteSlice;
use thiserror::Error;

use crate::cli_runner::{CliError, GitCli};
use crate::context::{ContextError, RepoContext};
use crate::status::{FileChange, StatusError};

#[derive(Debug, Error)]
pub enum SnapshotError {
    #[error(transparent)]
    Context(#[from] ContextError),
    #[error(transparent)]
    Git(#[from] gix::Error),
    #[error(transparent)]
    Status(#[from] StatusError),
    #[error(transparent)]
    Cli(#[from] CliError),
    #[error("repository status task panicked")]
    StatusTaskPanicked,
}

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

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct RemoteInfo {
    pub name: String,
    pub fetch_url: String,
    pub push_url: Option<String>,
}

#[derive(Default)]
struct SidebarRefs {
    branches: Vec<String>,
    remote_branches: Vec<String>,
    tags: Vec<String>,
    branch_tips: Vec<(String, [u8; 20])>,
    tag_tips: Vec<(String, [u8; 20])>,
    branch_upstreams: Vec<(String, String)>,
    fingerprint: u64,
}

#[derive(Clone, Debug)]
pub struct RepoSnapshot {
    pub context: RepoContext,
    pub branch: String,
    pub head: Option<[u8; 20]>,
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
            let remote = scope.spawn(|| crate::commit_actions::load_remote_url(context_ref, cli));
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
    let mut snapshot = RepoSnapshot {
        context,
        branch,
        head,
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

/// A hash of everything the sidebar renders. Worktrees and stashes are part of
/// it, so the cheap half of a snapshot hashes empty lists and the value changes
/// once the working tree has been read.
fn sidebar_fingerprint(snapshot: &RepoSnapshot) -> u64 {
    let mut hasher = DefaultHasher::new();
    snapshot.refs_fingerprint.hash(&mut hasher);
    snapshot.branch.hash(&mut hasher);
    snapshot.branches.hash(&mut hasher);
    snapshot.remote_branches.hash(&mut hasher);
    snapshot.tags.hash(&mut hasher);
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
    hasher.finish()
}

fn branch_name(repo: &gix::Repository) -> Result<String, SnapshotError> {
    Ok(repo
        .head_name()?
        .and_then(|name| {
            name.as_bstr()
                .strip_prefix(b"refs/heads/")
                .map(|branch| branch.to_str_lossy().into_owned())
        })
        .unwrap_or_else(|| "HEAD".to_owned()))
}

fn sidebar_refs(repo: &gix::Repository) -> Result<SidebarRefs, SnapshotError> {
    let mut refs = SidebarRefs::default();
    let mut hasher = DefaultHasher::new();
    for reference in repo.references()?.all()? {
        let reference = reference?;
        let Some(name) = reference.name().as_bstr().to_str().ok() else {
            continue;
        };
        if name.starts_with("refs/heads/")
            || name.starts_with("refs/remotes/")
            || name.starts_with("refs/tags/")
            || name == "refs/stash"
        {
            name.hash(&mut hasher);
            reference.target().hash(&mut hasher);
        }
        if let Some(name) = name.strip_prefix("refs/heads/") {
            let name = name.to_owned();
            if let Some(Ok(tracking)) =
                reference.remote_tracking_ref_name(gix::remote::Direction::Fetch)
                && let Some(short_tracking) = tracking
                    .as_bstr()
                    .strip_prefix(b"refs/remotes/")
                    .and_then(|bytes| bytes.to_str().ok())
            {
                refs.branch_upstreams
                    .push((name.clone(), short_tracking.to_owned()));
            }
            refs.branch_tips
                .extend(reference_tip(&reference).map(|oid| (name.clone(), oid)));
            refs.branches.push(name);
        } else if let Some(name) = name.strip_prefix("refs/remotes/") {
            if !name.ends_with("/HEAD") {
                let name = name.to_owned();
                refs.branch_tips
                    .extend(reference_tip(&reference).map(|oid| (name.clone(), oid)));
                refs.remote_branches.push(name);
            }
        } else if let Some(name) = name.strip_prefix("refs/tags/") {
            let name = name.to_owned();
            // A tag ref may point at a tag object; the row it belongs to in the
            // graph is the commit it peels to. Resolving that here costs one
            // object read for annotated tags and lets a click on the sidebar
            // select the commit without another git call.
            let mut peeled = reference.clone();
            if let Some(oid) = peeled.peel_to_id().ok().and_then(|id| oid_bytes(&id)) {
                refs.tag_tips.push((name.clone(), oid));
            }
            refs.tags.push(name);
        }
    }
    if let Ok(stash_log) = std::fs::read(repo.common_dir().join("logs/refs/stash")) {
        b"logs/refs/stash".hash(&mut hasher);
        stash_log.hash(&mut hasher);
    }
    refs.fingerprint = hasher.finish();
    for names in [
        &mut refs.branches,
        &mut refs.remote_branches,
        &mut refs.tags,
    ] {
        names.sort();
        names.dedup();
    }
    refs.branch_tips.sort();
    refs.branch_tips.dedup();
    refs.tag_tips.sort();
    refs.tag_tips.dedup();
    refs.branch_upstreams.sort();
    refs.branch_upstreams.dedup();
    Ok(refs)
}

fn remotes(repo: &gix::Repository) -> Vec<RemoteInfo> {
    let config = repo.config_snapshot();
    let mut list = repo
        .remote_names()
        .into_iter()
        .filter_map(|name| {
            let name_str = name.to_str().ok()?.to_owned();
            if name_str.is_empty() {
                return None;
            }
            let fetch_url = config
                .string_by("remote", Some(name.as_bstr()), "url")
                .map(|value| value.to_str_lossy().into_owned())
                .unwrap_or_default();
            let push_url = config
                .string_by("remote", Some(name.as_bstr()), "pushurl")
                .map(|value| value.to_str_lossy().into_owned())
                .filter(|value| !value.is_empty());
            Some(RemoteInfo {
                name: name_str,
                fetch_url,
                push_url,
            })
        })
        .collect::<Vec<_>>();
    list.sort_by(|left, right| left.name.cmp(&right.name));
    list.dedup_by(|left, right| left.name == right.name);
    list
}

fn reference_tip(reference: &gix::Reference<'_>) -> Option<[u8; 20]> {
    let target = reference.target();
    oid_bytes(target.try_id()?)
}

fn oid_bytes(id: &gix::oid) -> Option<[u8; 20]> {
    id.as_bytes().try_into().ok()
}

fn parse_oid_hex(hex: &str) -> Option<[u8; 20]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 40 {
        return None;
    }
    let hex_nibble = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    };
    let mut oid = [0u8; 20];
    let (chunks, []) = bytes.as_chunks::<2>() else {
        return None;
    };
    for (slot, chunk) in oid.iter_mut().zip(chunks) {
        *slot = (hex_nibble(chunk[0])? << 4) | hex_nibble(chunk[1])?;
    }
    Some(oid)
}

fn stashes(
    repo: &gix::Repository,
    cli: &GitCli,
    dir: &std::path::Path,
) -> Result<Vec<StashInfo>, SnapshotError> {
    if repo.try_find_reference("refs/stash")?.is_none() {
        return Ok(Vec::new());
    }
    let output = cli.output(dir, &["stash", "list", "--format=%H%x00%gd%x00%gs"], None)?;
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text
        .lines()
        .filter_map(|line| {
            let (oid_hex, rest) = line.split_once('\0')?;
            let (reference, subject) = rest.split_once('\0')?;
            let oid = parse_oid_hex(oid_hex.trim())?;
            Some(StashInfo {
                oid,
                reference: reference.to_owned(),
                subject: subject.to_owned(),
            })
        })
        .collect())
}

fn branch_ahead_behind(
    repo: &gix::Repository,
    branch: &str,
    branch_tips: &[(String, [u8; 20])],
    branch_upstreams: &[(String, String)],
) -> (usize, usize) {
    let Some((_, tracking)) = branch_upstreams.iter().find(|(local, _)| local == branch) else {
        return (0, 0);
    };
    let Some(local_oid) = branch_tips
        .iter()
        .find(|(name, _)| name == branch)
        .map(|(_, oid)| *oid)
    else {
        return (0, 0);
    };
    let Some(upstream_oid) = branch_tips
        .iter()
        .find(|(name, _)| name == tracking)
        .map(|(_, oid)| *oid)
    else {
        return (0, 0);
    };
    if local_oid == upstream_oid {
        return (0, 0);
    }
    let local_id = gix::ObjectId::from(local_oid);
    let upstream_id = gix::ObjectId::from(upstream_oid);
    let ahead = repo
        .rev_walk([local_id])
        .with_hidden([upstream_id])
        .all()
        .map(|walk| walk.filter(Result::is_ok).count())
        .unwrap_or(0);
    let behind = repo
        .rev_walk([upstream_id])
        .with_hidden([local_id])
        .all()
        .map(|walk| walk.filter(Result::is_ok).count())
        .unwrap_or(0);
    (ahead, behind)
}

/// How many worktrees are scanned at once when collecting change counts.
///
/// Each scan is dominated by the same disk, so more workers than this stop
/// helping while the repository holds dozens of worktrees.
const WORKTREE_SCAN_WORKERS: usize = 4;

fn worktrees(
    work_dir: &std::path::Path,
    cli: &GitCli,
    branch_tips: &[(String, [u8; 20])],
    branch_upstreams: &[(String, String)],
) -> Result<Vec<WorktreeInfo>, SnapshotError> {
    let repo = gix::open(work_dir)?;
    let current = std::fs::canonicalize(work_dir).unwrap_or_else(|_| work_dir.to_path_buf());
    let mut worktrees = Vec::new();
    for worktree in repo.worktrees_including_main()? {
        let worktree = worktree?;
        let Some(path) = worktree.workdir() else {
            continue;
        };
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let is_current = path == current;
        let is_main = worktree
            .worktree()
            .map(|wt| wt.is_main())
            .unwrap_or_else(|| {
                let git_dir = std::fs::canonicalize(worktree.git_dir())
                    .unwrap_or_else(|_| worktree.git_dir().to_path_buf());
                let common_dir = std::fs::canonicalize(worktree.common_dir())
                    .unwrap_or_else(|_| worktree.common_dir().to_path_buf());
                git_dir == common_dir
            });
        let branch = branch_name(&worktree)?;
        let branch = (branch != "HEAD").then_some(branch);
        worktrees.push((path, is_current, is_main, branch));
    }

    // The worktrees are independent, and each scan reads the same checkout, so
    // they are collected a batch at a time instead of one after another. Only
    // the worktree on screen gets the full scan (its untracked files feed the
    // file list); the others are only badged with a count.
    let mut counts = vec![(0, 0, 0); worktrees.len()];
    for (chunk_index, chunk) in worktrees.chunks(WORKTREE_SCAN_WORKERS).enumerate() {
        let first = chunk_index * WORKTREE_SCAN_WORKERS;
        std::thread::scope(|scope| {
            let handles = chunk
                .iter()
                .map(|(path, is_current, _, branch)| {
                    let is_current = *is_current;
                    scope.spawn(move || {
                        let opened = gix::open(path);
                        let changes = if is_current {
                            // Filled in from the status list by the caller.
                            0
                        } else {
                            count_tracked_changes(cli, path)
                        };
                        let (ahead, behind) = match (opened.as_ref(), branch.as_deref()) {
                            (Ok(repo), Some(branch_name)) => branch_ahead_behind(
                                repo,
                                branch_name,
                                branch_tips,
                                branch_upstreams,
                            ),
                            _ => (0, 0),
                        };
                        (changes, ahead, behind)
                    })
                })
                .collect::<Vec<_>>();
            for (offset, handle) in handles.into_iter().enumerate() {
                counts[first + offset] = handle.join().unwrap_or((0, 0, 0));
            }
        });
    }

    Ok(worktrees
        .into_iter()
        .zip(counts)
        .map(
            |((path, is_current, is_main, branch), (uncommitted_changes, ahead, behind))| {
                WorktreeInfo {
                    is_current,
                    is_main,
                    path,
                    branch,
                    uncommitted_changes,
                    ahead,
                    behind,
                }
            },
        )
        .collect())
}

/// Counts the modified tracked files of a worktree that is not on screen.
///
/// The sidebar shows this as a badge, so the list itself is not needed — only
/// its length. git answers that from the index and a stat sweep in a fraction
/// of the time a full directory walk takes, and this runs for every other
/// worktree each time a repository is opened: on a checkout with several
/// linked worktrees it is most of the sidebar's wait.
fn count_tracked_changes(cli: &GitCli, dir: &std::path::Path) -> usize {
    let Ok(output) = cli.output(dir, &["status", "--porcelain=v1", "-uno"], None) else {
        return 0;
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count()
}

fn submodules(cli: &GitCli, dir: &std::path::Path) -> Result<Vec<String>, SnapshotError> {
    if !dir.join(".gitmodules").is_file() {
        return Ok(Vec::new());
    }
    let output = cli.output_unchecked(
        dir,
        &[
            "config",
            "--file",
            ".gitmodules",
            "--get-regexp",
            r"^submodule\..*\.path$",
        ],
        None,
    )?;
    if !output.status.success() {
        return Ok(Vec::new());
    }
    let mut paths: Vec<_> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            line.split_once(char::is_whitespace)
                .map(|(_, path)| path.trim().to_owned())
        })
        .collect();
    paths.sort();
    paths.dedup();
    Ok(paths)
}

#[cfg(test)]
mod tests;
