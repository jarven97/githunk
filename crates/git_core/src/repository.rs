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
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct StashInfo {
    pub reference: String,
    pub subject: String,
}

#[derive(Default)]
struct SidebarRefs {
    branches: Vec<String>,
    remote_branches: Vec<String>,
    tags: Vec<String>,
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
    pub remote_url: Option<String>,
    pub refs_fingerprint: u64,
    pub sidebar_fingerprint: u64,
    pub stashes: Vec<StashInfo>,
    pub worktrees: Vec<WorktreeInfo>,
    pub submodules: Vec<String>,
    pub changes: Vec<FileChange>,
}

pub fn load_snapshot(
    path: impl AsRef<std::path::Path>,
    cli: &GitCli,
) -> Result<RepoSnapshot, SnapshotError> {
    let context = RepoContext::open(path)?;
    let work_dir = context.work_dir.clone();
    let (changes, (branch, head, mut sidebar_refs, stashes, worktrees, submodules)) =
        std::thread::scope(|scope| {
            let status = scope.spawn(|| {
                let repo = gix::open(&work_dir)?;
                crate::status::list_changes(&repo)
            });
            let repo = gix::open(&work_dir)?;
            let branch = branch_name(&repo)?;
            let head = repo
                .head_id()
                .ok()
                .and_then(|head| head.detach().as_slice().try_into().ok());
            let sidebar_refs = sidebar_refs(&repo)?;
            let stashes = stashes(&repo, cli, &work_dir)?;
            let worktrees = worktrees(&repo, &work_dir)?;
            let submodules = submodules(cli, &work_dir)?;
            let changes = match status.join() {
                Ok(result) => result?,
                Err(_) => return Err(SnapshotError::StatusTaskPanicked),
            };
            Ok::<_, SnapshotError>((
                changes,
                (branch, head, sidebar_refs, stashes, worktrees, submodules),
            ))
        })?;
    let remote_url = crate::commit_actions::load_remote_url(&context, cli)?;
    if !sidebar_refs.branches.contains(&branch) {
        sidebar_refs.branches.insert(0, branch.clone());
    }
    let refs_fingerprint = sidebar_refs.fingerprint;
    let mut sidebar_hasher = DefaultHasher::new();
    refs_fingerprint.hash(&mut sidebar_hasher);
    branch.hash(&mut sidebar_hasher);
    sidebar_refs.branches.hash(&mut sidebar_hasher);
    sidebar_refs.remote_branches.hash(&mut sidebar_hasher);
    sidebar_refs.tags.hash(&mut sidebar_hasher);
    stashes.hash(&mut sidebar_hasher);
    worktrees.hash(&mut sidebar_hasher);
    submodules.hash(&mut sidebar_hasher);
    let sidebar_fingerprint = sidebar_hasher.finish();
    Ok(RepoSnapshot {
        context,
        branch,
        head,
        branches: sidebar_refs.branches,
        remote_branches: sidebar_refs.remote_branches,
        tags: sidebar_refs.tags,
        remote_url,
        refs_fingerprint,
        sidebar_fingerprint,
        stashes,
        worktrees,
        submodules,
        changes,
    })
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
        {
            name.hash(&mut hasher);
            reference.target().hash(&mut hasher);
        }
        if let Some(name) = name.strip_prefix("refs/heads/") {
            refs.branches.push(name.to_owned());
        } else if let Some(name) = name.strip_prefix("refs/remotes/") {
            if !name.ends_with("/HEAD") {
                refs.remote_branches.push(name.to_owned());
            }
        } else if let Some(name) = name.strip_prefix("refs/tags/") {
            refs.tags.push(name.to_owned());
        }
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
    Ok(refs)
}

fn stashes(
    repo: &gix::Repository,
    cli: &GitCli,
    dir: &std::path::Path,
) -> Result<Vec<StashInfo>, SnapshotError> {
    if repo.try_find_reference("refs/stash")?.is_none() {
        return Ok(Vec::new());
    }
    let output = cli.output(dir, &["stash", "list", "--format=%gd%x00%gs"], None)?;
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text
        .lines()
        .filter_map(|line| {
            let (reference, subject) = line.split_once('\0')?;
            Some(StashInfo {
                reference: reference.to_owned(),
                subject: subject.to_owned(),
            })
        })
        .collect())
}

fn worktrees(
    repo: &gix::Repository,
    current: &std::path::Path,
) -> Result<Vec<WorktreeInfo>, SnapshotError> {
    let current = std::fs::canonicalize(current).unwrap_or_else(|_| current.to_path_buf());
    let mut result = Vec::new();
    for worktree in repo.worktrees_including_main()? {
        let worktree = worktree?;
        let Some(path) = worktree.workdir() else {
            continue;
        };
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let branch = branch_name(&worktree)?;
        result.push(WorktreeInfo {
            is_current: path == current,
            path,
            branch: (branch != "HEAD").then_some(branch),
        });
    }
    Ok(result)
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
        assert_eq!(snapshot.tags, ["v1.0.0"]);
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
    fn sidebar_fingerprint_tracks_stashes_without_changing_refs_fingerprint() {
        let (temp, cli) = initialized_repo("sidebar-stash");
        let initial = load_snapshot(&temp.0, &cli).expect("load initial snapshot");
        std::fs::write(temp.0.join("tracked.txt"), "stashed\n").expect("modify tracked file");
        cli.run(&temp.0, &["stash", "push", "-qm", "sidebar"])
            .expect("create stash");

        let stashed = load_snapshot(&temp.0, &cli).expect("load stash snapshot");
        assert_eq!(stashed.stashes.len(), 1);
        assert_eq!(initial.refs_fingerprint, stashed.refs_fingerprint);
        assert_ne!(initial.sidebar_fingerprint, stashed.sidebar_fingerprint);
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
}
