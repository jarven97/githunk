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
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

    struct TempRepo(PathBuf);

    impl TempRepo {
        fn new(label: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock is after the Unix epoch")
                .as_nanos();
            let id = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "githunk-{label}-{}-{nonce}-{id}",
                std::process::id()
            ));
            std::fs::create_dir(&path).expect("create test directory");
            Self(path)
        }
    }

    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn initialized_repo(label: &str) -> (TempRepo, GitCli) {
        let temp = TempRepo::new(label);
        let cli = GitCli::default();
        cli.run(&temp.0, &["init", "-q", "-b", "main"])
            .expect("initialize test repository");
        cli.run(&temp.0, &["config", "user.name", "GitHunk Tests"])
            .expect("configure test user");
        cli.run(
            &temp.0,
            &["config", "user.email", "githunk@example.invalid"],
        )
        .expect("configure test email");
        std::fs::write(temp.0.join("tracked.txt"), "one\n").expect("write tracked file");
        cli.run(&temp.0, &["add", "."]).expect("stage tracked file");
        cli.run(&temp.0, &["commit", "-qm", "initial"])
            .expect("create initial commit");
        (temp, cli)
    }

    #[test]
    fn loads_local_remote_tags_and_stashes_for_the_sidebar() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is after the Unix epoch")
            .as_nanos();
        let temp = TempRepo(
            std::env::temp_dir().join(format!("githunk-sidebar-{}-{nonce}", std::process::id())),
        );
        std::fs::create_dir(&temp.0).expect("create test repository");
        let cli = GitCli::default();
        cli.run(&temp.0, &["init", "-b", "main"])
            .expect("initialize test repository");
        cli.run(&temp.0, &["config", "user.name", "GitHunk Tests"])
            .expect("configure test user");
        cli.run(
            &temp.0,
            &["config", "user.email", "githunk@example.invalid"],
        )
        .expect("configure test email");
        std::fs::write(temp.0.join("notes.txt"), "one\n").expect("write notes");
        cli.run(&temp.0, &["add", "."]).expect("stage notes");
        cli.run(&temp.0, &["commit", "-m", "Initial commit"])
            .expect("create initial commit");
        cli.run(&temp.0, &["branch", "feature/review"])
            .expect("create local branch");
        cli.run(&temp.0, &["tag", "v1.0.0"]).expect("create tag");
        cli.run(&temp.0, &["tag", "-a", "v1.1.0", "-m", "released"])
            .expect("create annotated tag");
        cli.run(&temp.0, &["update-ref", "refs/remotes/origin/main", "HEAD"])
            .expect("create remote branch");
        cli.run(
            &temp.0,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        )
        .expect("create symbolic remote HEAD");
        std::fs::write(temp.0.join("notes.txt"), "one\ntwo\n").expect("modify notes");
        cli.run(&temp.0, &["stash", "push", "-m", "WIP sidebar refs"])
            .expect("create stash");

        let snapshot = load_snapshot(&temp.0, &cli).expect("load test snapshot");
        assert_eq!(snapshot.branches, ["feature/review", "main"]);
        assert_eq!(snapshot.remote_branches, ["origin/main"]);
        assert_eq!(snapshot.tags, ["v1.0.0", "v1.1.0"]);
        let head = snapshot.head.expect("test repository has HEAD");
        assert_eq!(
            snapshot.branch_tips,
            [
                ("feature/review".to_owned(), head),
                ("main".to_owned(), head),
                ("origin/main".to_owned(), head),
            ],
            "every branch row resolves to the commit it points at"
        );
        assert_eq!(
            snapshot.tag_tips,
            [("v1.0.0".to_owned(), head), ("v1.1.0".to_owned(), head)],
            "annotated tags resolve to the commit they peel to"
        );
        assert_eq!(snapshot.ref_tip("main"), Some(head));
        assert_eq!(snapshot.ref_tip("origin/main"), Some(head));
        assert_eq!(snapshot.ref_tip("v1.1.0"), Some(head));
        assert_eq!(snapshot.stashes.len(), 1);
        assert_eq!(snapshot.stashes[0].reference, "stash@{0}");
        assert_eq!(snapshot.stashes[0].subject, "On main: WIP sidebar refs");

        let linked = TempRepo(std::env::temp_dir().join(format!("githunk-sidebar-linked-{nonce}")));
        let linked_path = linked.0.to_str().expect("temporary path is UTF-8");
        cli.run(
            &temp.0,
            &["worktree", "add", "-b", "feature/linked", linked_path],
        )
        .expect("create linked worktree");
        cli.run(&linked.0, &["config", "user.name", "GitHunk Tests"])
            .expect("configure linked worktree user");
        cli.run(
            &linked.0,
            &["config", "user.email", "githunk@example.invalid"],
        )
        .expect("configure linked worktree email");
        std::fs::write(linked.0.join("notes.txt"), "linked\n").expect("modify linked notes");
        let linked_snapshot = load_snapshot(&linked.0, &cli).expect("load linked snapshot");
        assert_eq!(linked_snapshot.branch, "feature/linked");
        assert_eq!(linked_snapshot.worktrees.len(), 2);
        assert!(linked_snapshot.worktrees.iter().any(|worktree| {
            worktree.path == std::fs::canonicalize(&linked.0).unwrap()
                && worktree.branch.as_deref() == Some("feature/linked")
                && worktree.is_current
        }));
        assert!(!linked_snapshot.worktrees.iter().any(|worktree| {
            worktree.path == std::fs::canonicalize(&temp.0).unwrap() && worktree.is_current
        }));

        cli.run(&temp.0, &["checkout", "--detach"])
            .expect("detach main worktree");
        let detached = load_snapshot(&temp.0, &cli).expect("load detached snapshot");
        assert_eq!(detached.branch, "HEAD");
        assert!(detached.worktrees.iter().any(|worktree| {
            worktree.path == std::fs::canonicalize(&temp.0).unwrap()
                && worktree.branch.is_none()
                && worktree.is_current
        }));
    }

    #[test]
    fn loads_a_dangling_symbolic_remote_head_without_panicking() {
        let (temp, cli) = initialized_repo("dangling-remote-head");
        cli.run(
            &temp.0,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/missing",
            ],
        )
        .expect("create dangling symbolic remote HEAD");

        let snapshot = load_snapshot(&temp.0, &cli).expect("load snapshot");
        assert!(snapshot.head.is_some());
        assert!(snapshot.remote_branches.is_empty());
        assert_eq!(snapshot.branch, "main");
    }

    #[test]
    fn loads_an_unborn_branch_without_a_head() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is after the Unix epoch")
            .as_nanos();
        let temp = TempRepo(
            std::env::temp_dir().join(format!("githunk-unborn-{}-{nonce}", std::process::id())),
        );
        std::fs::create_dir(&temp.0).expect("create test repository");
        let cli = GitCli::default();
        cli.run(&temp.0, &["init", "-b", "main"])
            .expect("initialize test repository");

        let snapshot = load_snapshot(&temp.0, &cli).expect("load unborn snapshot");
        assert_eq!(snapshot.branch, "main");
        assert_eq!(snapshot.head, None);
        assert_eq!(snapshot.branches, ["main"]);
        assert!(snapshot.stashes.is_empty());
        assert!(snapshot.submodules.is_empty());
    }

    #[test]
    fn refs_fingerprint_tracks_targets_but_not_ref_storage_or_head() {
        let (temp, cli) = initialized_repo("refs-fingerprint");
        cli.run(&temp.0, &["branch", "feature/review"])
            .expect("create feature branch");
        cli.run(&temp.0, &["tag", "v1.0.0"]).expect("create tag");

        let initial = load_snapshot(&temp.0, &cli).expect("load initial snapshot");
        let repeated = load_snapshot(&temp.0, &cli).expect("reload initial snapshot");
        assert_eq!(initial.refs_fingerprint, repeated.refs_fingerprint);
        assert_eq!(initial.sidebar_fingerprint, repeated.sidebar_fingerprint);
        assert_eq!(initial.head, repeated.head);

        cli.run(&temp.0, &["pack-refs", "--all", "--prune"])
            .expect("pack references");
        let packed = load_snapshot(&temp.0, &cli).expect("load packed snapshot");
        assert_eq!(initial.refs_fingerprint, packed.refs_fingerprint);
        assert_eq!(initial.sidebar_fingerprint, packed.sidebar_fingerprint);
        assert_eq!(initial.head, packed.head);

        cli.run(&temp.0, &["checkout", "-q", "feature/review"])
            .expect("check out feature branch");
        cli.run(
            &temp.0,
            &["commit", "--allow-empty", "-qm", "advance feature"],
        )
        .expect("advance feature branch");
        cli.run(&temp.0, &["checkout", "-q", "main"])
            .expect("return to main");
        let branch_changed = load_snapshot(&temp.0, &cli).expect("load branch-target change");
        assert_eq!(initial.head, branch_changed.head);
        assert_eq!(initial.branches, branch_changed.branches);
        assert_eq!(initial.tags, branch_changed.tags);
        assert_ne!(initial.refs_fingerprint, branch_changed.refs_fingerprint);
        assert_ne!(
            initial.sidebar_fingerprint,
            branch_changed.sidebar_fingerprint
        );

        cli.run(&temp.0, &["tag", "-f", "v1.0.0", "feature/review"])
            .expect("move tag to feature commit");
        let tag_changed = load_snapshot(&temp.0, &cli).expect("load tag-target change");
        assert_eq!(initial.head, tag_changed.head);
        assert_eq!(branch_changed.tags, tag_changed.tags);
        assert_ne!(
            branch_changed.refs_fingerprint,
            tag_changed.refs_fingerprint
        );
        assert_ne!(
            branch_changed.sidebar_fingerprint,
            tag_changed.sidebar_fingerprint
        );
    }

    #[test]
    fn sidebar_fingerprint_tracks_current_branch_at_the_same_head() {
        let (temp, cli) = initialized_repo("sidebar-current-branch");
        cli.run(&temp.0, &["branch", "feature/review"])
            .expect("create feature branch");

        let main = load_snapshot(&temp.0, &cli).expect("load main snapshot");
        cli.run(&temp.0, &["checkout", "-q", "feature/review"])
            .expect("check out feature branch");
        let feature = load_snapshot(&temp.0, &cli).expect("load feature snapshot");

        assert_eq!(main.branch, "main");
        assert_eq!(feature.branch, "feature/review");
        assert_eq!(main.head, feature.head);
        assert_eq!(main.refs_fingerprint, feature.refs_fingerprint);
        assert_ne!(main.sidebar_fingerprint, feature.sidebar_fingerprint);
    }

    #[test]
    fn refs_and_sidebar_fingerprints_track_stash_lifecycle() {
        let (temp, cli) = initialized_repo("sidebar-stash");
        let initial = load_snapshot(&temp.0, &cli).expect("load initial snapshot");
        std::fs::write(temp.0.join("tracked.txt"), "stashed\n").expect("modify tracked file");
        cli.run(&temp.0, &["stash", "push", "-qm", "sidebar"])
            .expect("create stash");

        let fast_stashed = load_snapshot_fast(&temp.0).expect("load fast stash snapshot");
        let stashed = load_snapshot(&temp.0, &cli).expect("load stash snapshot");
        assert_eq!(stashed.stashes.len(), 1);
        assert_eq!(fast_stashed.refs_fingerprint, stashed.refs_fingerprint);
        assert_ne!(initial.refs_fingerprint, stashed.refs_fingerprint);
        assert_ne!(initial.sidebar_fingerprint, stashed.sidebar_fingerprint);

        cli.run(&temp.0, &["stash", "apply", "--", "stash@{0}"])
            .expect("apply stash");
        let applied = load_snapshot(&temp.0, &cli).expect("load applied snapshot");
        assert_eq!(applied.stashes.len(), 1);
        assert_eq!(stashed.refs_fingerprint, applied.refs_fingerprint);
        assert_eq!(stashed.sidebar_fingerprint, applied.sidebar_fingerprint);

        cli.run(&temp.0, &["checkout", "--", "tracked.txt"])
            .expect("clean applied tracked file");
        cli.run(&temp.0, &["stash", "pop", "--", "stash@{0}"])
            .expect("pop stash");
        let popped = load_snapshot(&temp.0, &cli).expect("load popped snapshot");
        assert!(popped.stashes.is_empty());
        assert_ne!(stashed.refs_fingerprint, popped.refs_fingerprint);
        assert_ne!(stashed.sidebar_fingerprint, popped.sidebar_fingerprint);
    }

    #[test]
    fn refs_fingerprint_tracks_dropping_older_stash_entries() {
        let (temp, cli) = initialized_repo("drop-older-stash");
        std::fs::write(temp.0.join("tracked.txt"), "first\n").expect("write first");
        cli.run(&temp.0, &["stash", "push", "-qm", "first"])
            .expect("push first stash");
        std::fs::write(temp.0.join("tracked.txt"), "second\n").expect("write second");
        cli.run(&temp.0, &["stash", "push", "-qm", "second"])
            .expect("push second stash");

        let two_stashes = load_snapshot(&temp.0, &cli).expect("load two stashes");
        let two_fast = load_snapshot_fast(&temp.0).expect("load fast two stashes");
        assert_eq!(two_stashes.stashes.len(), 2);
        assert_eq!(two_stashes.refs_fingerprint, two_fast.refs_fingerprint);

        cli.run(&temp.0, &["stash", "drop", "--", "stash@{1}"])
            .expect("drop older stash");
        let one_stash = load_snapshot(&temp.0, &cli).expect("load one stash");
        let one_fast = load_snapshot_fast(&temp.0).expect("load fast one stash");
        assert_eq!(one_stash.stashes.len(), 1);
        assert_eq!(one_stash.refs_fingerprint, one_fast.refs_fingerprint);
        assert_ne!(two_stashes.refs_fingerprint, one_stash.refs_fingerprint);
        assert_ne!(
            two_stashes.sidebar_fingerprint,
            one_stash.sidebar_fingerprint
        );
    }

    #[test]
    fn sidebar_fingerprint_tracks_worktrees() {
        let (temp, cli) = initialized_repo("sidebar-worktree");
        let initial = load_snapshot(&temp.0, &cli).expect("load initial snapshot");
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after the Unix epoch")
            .as_nanos();
        let linked = TempRepo(std::env::temp_dir().join(format!(
            "githunk-sidebar-worktree-linked-{}-{nonce}-{}",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        )));
        let linked_path = linked.0.to_str().expect("temporary path is UTF-8");
        cli.run(
            &temp.0,
            &["worktree", "add", "-q", "--detach", linked_path, "HEAD"],
        )
        .expect("create linked worktree");

        let with_worktree = load_snapshot(&temp.0, &cli).expect("load worktree snapshot");
        assert_eq!(with_worktree.worktrees.len(), 2);
        assert_eq!(initial.refs_fingerprint, with_worktree.refs_fingerprint);
        assert_ne!(
            initial.sidebar_fingerprint,
            with_worktree.sidebar_fingerprint
        );
    }

    #[test]
    fn sidebar_fingerprint_tracks_submodules() {
        let (temp, cli) = initialized_repo("sidebar-submodule");
        let initial = load_snapshot(&temp.0, &cli).expect("load initial snapshot");
        std::fs::write(
            temp.0.join(".gitmodules"),
            "[submodule \"child\"]\n\tpath = modules/child\n\turl = https://example.invalid/child.git\n",
        )
        .expect("write gitmodules");

        let with_submodule = load_snapshot(&temp.0, &cli).expect("load submodule snapshot");
        assert_eq!(with_submodule.submodules, ["modules/child"]);
        assert_eq!(initial.refs_fingerprint, with_submodule.refs_fingerprint);
        assert_ne!(
            initial.sidebar_fingerprint,
            with_submodule.sidebar_fingerprint
        );
    }

    #[test]
    fn sidebar_fingerprint_ignores_ordinary_changes() {
        let (temp, cli) = initialized_repo("sidebar-changes");
        let initial = load_snapshot(&temp.0, &cli).expect("load initial snapshot");
        std::fs::write(temp.0.join("tracked.txt"), "changed\n").expect("modify tracked file");
        std::fs::write(temp.0.join("untracked.txt"), "new\n").expect("write untracked file");

        let changed = load_snapshot(&temp.0, &cli).expect("load changed snapshot");
        assert!(!changed.changes.is_empty());
        assert_eq!(initial.refs_fingerprint, changed.refs_fingerprint);
        assert_eq!(initial.sidebar_fingerprint, changed.sidebar_fingerprint);

        cli.run(&temp.0, &["add", "."]).expect("stage changes");
        let staged = load_snapshot(&temp.0, &cli).expect("load staged snapshot");
        assert!(staged.changes.iter().all(|change| change.is_staged()));
        assert_eq!(initial.refs_fingerprint, staged.refs_fingerprint);
        assert_eq!(initial.sidebar_fingerprint, staged.sidebar_fingerprint);
    }

    #[test]
    fn loads_multiple_stashes_newest_first() {
        let (temp, cli) = initialized_repo("stash-order");
        std::fs::write(temp.0.join("tracked.txt"), "first\n").expect("write first stash");
        cli.run(&temp.0, &["stash", "push", "-qm", "first"])
            .expect("create first stash");
        std::fs::write(temp.0.join("tracked.txt"), "second\n").expect("write second stash");
        cli.run(&temp.0, &["stash", "push", "-qm", "second"])
            .expect("create second stash");

        let snapshot = load_snapshot(&temp.0, &cli).expect("load stash snapshot");
        assert_eq!(
            snapshot
                .stashes
                .iter()
                .map(|stash| stash.reference.as_str())
                .collect::<Vec<_>>(),
            ["stash@{0}", "stash@{1}"]
        );
        assert_eq!(
            snapshot
                .stashes
                .iter()
                .map(|stash| stash.subject.as_str())
                .collect::<Vec<_>>(),
            ["On main: second", "On main: first"]
        );
    }

    #[test]
    fn sorts_and_deduplicates_submodule_paths() {
        let (temp, cli) = initialized_repo("submodule-paths");
        std::fs::write(
            temp.0.join(".gitmodules"),
            r#"[submodule "zeta"]
    path = vendor/zeta
    url = https://example.invalid/zeta.git
[submodule "alpha"]
    path = modules/alpha
    url = https://example.invalid/alpha.git
[submodule "alpha-copy"]
    path = modules/alpha
    url = https://example.invalid/alpha-copy.git
[submodule "space"]
    path = modules/with space
    url = https://example.invalid/space.git
"#,
        )
        .expect("write gitmodules");

        let snapshot = load_snapshot(&temp.0, &cli).expect("load submodule snapshot");
        assert_eq!(
            snapshot.submodules,
            ["modules/alpha", "modules/with space", "vendor/zeta"]
        );
    }

    #[test]
    fn loads_configured_remotes_including_empty_ones_and_branch_upstreams() {
        let (temp, cli) = initialized_repo("remotes-upstreams");
        let bare = TempRepo::new("remotes-upstreams-bare");
        cli.run(&bare.0, &["init", "-q", "--bare"])
            .expect("init bare remote");
        let bare_url = bare.0.to_str().unwrap();

        cli.run(&temp.0, &["remote", "add", "origin", bare_url])
            .expect("add origin");
        cli.run(&temp.0, &["push", "-u", "origin", "main"])
            .expect("push main with upstream");
        cli.run(
            &temp.0,
            &[
                "remote",
                "add",
                "upstream",
                "https://example.invalid/org/upstream.git",
            ],
        )
        .expect("add empty upstream remote");
        cli.run(
            &temp.0,
            &[
                "remote",
                "set-url",
                "--push",
                "upstream",
                "git@example.invalid:org/upstream.git",
            ],
        )
        .expect("set push url");

        let snapshot = load_snapshot(&temp.0, &cli).expect("load snapshot");
        assert_eq!(
            snapshot.remotes,
            [
                RemoteInfo {
                    name: "origin".into(),
                    fetch_url: bare_url.to_owned(),
                    push_url: None,
                },
                RemoteInfo {
                    name: "upstream".into(),
                    fetch_url: "https://example.invalid/org/upstream.git".into(),
                    push_url: Some("git@example.invalid:org/upstream.git".into()),
                },
            ]
        );
        assert_eq!(
            snapshot.branch_upstreams,
            [("main".to_owned(), "origin/main".to_owned())]
        );
    }

    #[test]
    fn loads_stash_oids_and_worktree_main_dirty_and_ahead_behind_counts() {
        let (temp, cli) = initialized_repo("worktree-meta");
        let bare = TempRepo::new("worktree-meta-bare");
        cli.run(&bare.0, &["init", "-q", "--bare"])
            .expect("init bare remote");
        let bare_url = bare.0.to_str().unwrap();

        cli.run(&temp.0, &["remote", "add", "origin", bare_url])
            .expect("add origin");
        cli.run(&temp.0, &["push", "-u", "origin", "main"])
            .expect("push main");

        // Create a remote-only commit behind local main, plus one local ahead commit on main.
        cli.run(&temp.0, &["checkout", "-q", "-b", "seed", "origin/main"])
            .expect("create seed branch");
        std::fs::write(temp.0.join("tracked.txt"), "remote\n").expect("write remote commit");
        cli.run(&temp.0, &["commit", "-qam", "remote ahead"])
            .expect("commit remote change");
        cli.run(&temp.0, &["push", "origin", "seed:main"])
            .expect("advance origin/main");
        cli.run(&temp.0, &["fetch", "origin"])
            .expect("fetch origin");
        cli.run(&temp.0, &["checkout", "-q", "main"])
            .expect("switch back to main");
        cli.run(&temp.0, &["branch", "-D", "seed"])
            .expect("delete seed branch");
        std::fs::write(temp.0.join("local.txt"), "ahead\n").expect("write local ahead commit");
        cli.run(&temp.0, &["add", "local.txt"])
            .expect("stage ahead");
        cli.run(&temp.0, &["commit", "-qm", "local ahead"])
            .expect("commit local ahead");

        // Add a stash and verify its OID matches rev-parse.
        std::fs::write(temp.0.join("tracked.txt"), "stashed edit\n").expect("modify for stash");
        cli.run(&temp.0, &["stash", "push", "-qm", "meta stash"])
            .expect("create stash");
        let stash_rev = cli
            .output(&temp.0, &["rev-parse", "stash@{0}"], None)
            .expect("rev-parse stash");
        let expected_stash_oid =
            parse_oid_hex(String::from_utf8_lossy(&stash_rev.stdout).trim()).unwrap();

        // Add a linked worktree with uncommitted changes.
        let linked = TempRepo::new("worktree-meta-linked");
        std::fs::remove_dir_all(&linked.0).expect("remove empty linked placeholder");
        cli.run(
            &temp.0,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feature/wt",
                linked.0.to_str().unwrap(),
                "HEAD",
            ],
        )
        .expect("create linked worktree");
        std::fs::write(temp.0.join("dirty-main.txt"), "dirty\n").expect("dirty main worktree");
        std::fs::write(linked.0.join("dirty-linked-1.txt"), "1\n").expect("dirty linked 1");
        std::fs::write(linked.0.join("dirty-linked-2.txt"), "2\n").expect("dirty linked 2");
        // A tracked edit is what a worktree that is not on screen is badged
        // with; its untracked files are not walked, because that walk is the
        // expensive part of a status scan.
        std::fs::write(linked.0.join("tracked.txt"), "edited\n").expect("edit linked worktree");

        let snapshot = load_snapshot(&temp.0, &cli).expect("load snapshot");
        assert_eq!(snapshot.stashes.len(), 1);
        assert_eq!(snapshot.stashes[0].oid, expected_stash_oid);

        let main_canon = std::fs::canonicalize(&temp.0).unwrap();
        let linked_canon = std::fs::canonicalize(&linked.0).unwrap();
        let main_wt = snapshot
            .worktrees
            .iter()
            .find(|wt| wt.path == main_canon)
            .expect("main worktree present");
        let linked_wt = snapshot
            .worktrees
            .iter()
            .find(|wt| wt.path == linked_canon)
            .expect("linked worktree present");

        assert!(main_wt.is_main);
        assert!(main_wt.is_current);
        assert_eq!(main_wt.uncommitted_changes, 1);
        assert_eq!(main_wt.ahead, 1);
        assert_eq!(main_wt.behind, 1);

        assert!(!linked_wt.is_main);
        assert!(!linked_wt.is_current);
        assert_eq!(linked_wt.branch.as_deref(), Some("feature/wt"));
        assert_eq!(linked_wt.uncommitted_changes, 1);
        assert_eq!(linked_wt.ahead, 0);
        assert_eq!(linked_wt.behind, 0);
    }

    #[test]
    fn untracked_files_are_left_out_of_the_count_for_other_worktrees() {
        let (temp, cli) = initialized_repo("worktree-counts");
        let linked = TempRepo::new("worktree-counts-linked");
        std::fs::remove_dir_all(&linked.0).expect("remove empty linked placeholder");
        cli.run(
            &temp.0,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feature/counts",
                linked.0.to_str().unwrap(),
                "HEAD",
            ],
        )
        .expect("create linked worktree");
        std::fs::write(linked.0.join("untracked-only.txt"), "1\n").expect("untracked file");

        let snapshot = load_snapshot(&temp.0, &cli).expect("load snapshot");
        let linked_canon = std::fs::canonicalize(&linked.0).unwrap();
        let linked_wt = snapshot
            .worktrees
            .iter()
            .find(|wt| wt.path == linked_canon)
            .expect("linked worktree present");
        assert_eq!(linked_wt.uncommitted_changes, 0);

        // The worktree on screen still reports its untracked files.
        let main_canon = std::fs::canonicalize(&temp.0).unwrap();
        std::fs::write(temp.0.join("untracked-main.txt"), "1\n").expect("untracked file");
        let snapshot = load_snapshot(&temp.0, &cli).expect("reload snapshot");
        let main_wt = snapshot
            .worktrees
            .iter()
            .find(|wt| wt.path == main_canon)
            .expect("main worktree present");
        assert_eq!(main_wt.uncommitted_changes, 1);
        assert!(main_wt.is_current);
    }
}
