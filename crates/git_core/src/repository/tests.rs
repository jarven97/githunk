use super::*;
use crate::context::RepoContextExt;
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
    assert_eq!(
        snapshot
            .branches
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["feature/review", "main"]
    );
    assert_eq!(
        snapshot
            .remote_branches
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["origin/main"]
    );
    assert_eq!(
        snapshot.tags.iter().map(AsRef::as_ref).collect::<Vec<_>>(),
        ["v1.0.0", "v1.1.0"]
    );
    let head = snapshot.head.expect("test repository has HEAD");
    assert_eq!(
        snapshot.branch_tips,
        [
            (std::sync::Arc::from("feature/review"), head),
            (std::sync::Arc::from("main"), head),
            (std::sync::Arc::from("origin/main"), head),
        ],
        "every branch row resolves to the commit it points at"
    );
    assert_eq!(
        snapshot.tag_tips,
        [
            (std::sync::Arc::from("v1.0.0"), head),
            (std::sync::Arc::from("v1.1.0"), head),
        ],
        "annotated tags resolve to the commit they peel to"
    );
    // Verify shared Arc<str> allocations between ref lists and tip tables.
    for branch in &snapshot.branches {
        let (tip_name, _) = snapshot
            .branch_tips
            .iter()
            .find(|(name, _)| name == branch)
            .expect("local branch tip");
        assert!(std::sync::Arc::ptr_eq(branch, tip_name));
    }
    for remote in &snapshot.remote_branches {
        let (tip_name, _) = snapshot
            .branch_tips
            .iter()
            .find(|(name, _)| name == remote)
            .expect("remote branch tip");
        assert!(std::sync::Arc::ptr_eq(remote, tip_name));
    }
    for tag in &snapshot.tags {
        let (tip_name, _) = snapshot
            .tag_tips
            .iter()
            .find(|(name, _)| name == tag)
            .expect("tag tip");
        assert!(std::sync::Arc::ptr_eq(tag, tip_name));
    }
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
    assert_eq!(
        snapshot
            .branches
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["main"]
    );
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
        [(
            std::sync::Arc::from("main"),
            std::sync::Arc::from("origin/main")
        )]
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

#[test]
fn scoped_worktree_only_refresh_skips_other_worktrees_until_requested() {
    let temp = TempRepo::new("scoped-refresh-worktrees");
    let linked = TempRepo::new("scoped-refresh-linked");
    std::fs::remove_dir_all(&linked.0).expect("remove empty linked placeholder");
    let cli = GitCli::default();
    cli.run(&temp.0, &["init", "-b", "main"]).expect("git init");
    cli.run(&temp.0, &["config", "user.name", "GitHunk Test"])
        .expect("user.name");
    cli.run(&temp.0, &["config", "user.email", "test@example.com"])
        .expect("user.email");
    std::fs::write(temp.0.join("tracked.txt"), "initial\n").expect("write tracked");
    cli.run(&temp.0, &["add", "tracked.txt"]).expect("git add");
    cli.run(&temp.0, &["commit", "-m", "initial"])
        .expect("git commit");
    cli.run(
        &temp.0,
        &[
            "worktree",
            "add",
            "-b",
            "feature",
            linked.0.to_str().expect("utf8 path"),
        ],
    )
    .expect("create linked worktree");

    let initial = load_snapshot(&temp.0, &cli).expect("initial snapshot");
    let linked_canon = std::fs::canonicalize(&linked.0).unwrap();
    assert_eq!(
        initial
            .worktrees
            .iter()
            .find(|wt| wt.path == linked_canon)
            .unwrap()
            .uncommitted_changes,
        0
    );

    // Modify both the active worktree and the inactive linked worktree.
    std::fs::write(temp.0.join("tracked.txt"), "changed in main\n").expect("edit main");
    std::fs::write(linked.0.join("tracked.txt"), "changed in linked\n").expect("edit linked");

    // Worktree-only scoped refresh updates main's changes while preserving the
    // cached count for the inactive worktree without running `git status` on it.
    let fast = refresh_snapshot_scoped(&initial, WatchScope::WORKTREE_FILES, false, &cli)
        .expect("scoped worktree refresh");
    assert_eq!(fast.changes.len(), 1);
    assert_eq!(
        fast.worktrees
            .iter()
            .find(|wt| wt.is_current)
            .unwrap()
            .uncommitted_changes,
        1
    );
    assert_eq!(
        fast.worktrees
            .iter()
            .find(|wt| wt.path == linked_canon)
            .unwrap()
            .uncommitted_changes,
        0,
        "inactive worktree should keep cached count when scan_other_worktrees is false"
    );

    // Requesting other worktrees (e.g. opening Worktrees panel) refreshes the badge.
    let refreshed = refresh_snapshot_scoped(&fast, WatchScope::WORKTREES_META, true, &cli)
        .expect("on-demand worktree refresh");
    assert_eq!(
        refreshed
            .worktrees
            .iter()
            .find(|wt| wt.path == linked_canon)
            .unwrap()
            .uncommitted_changes,
        1,
        "inactive worktree count should update when scan_other_worktrees is true"
    );
}

#[test]
fn head_only_plus_deferred_refs_matches_full_snapshot_refs_fingerprint() {
    let (temp, cli) = initialized_repo("deferred-refs-fingerprint");
    let bare = TempRepo::new("deferred-refs-bare");
    cli.run(&bare.0, &["init", "-q", "--bare"])
        .expect("init bare remote");
    let bare_url = bare.0.to_str().unwrap();

    cli.run(&temp.0, &["remote", "add", "origin", bare_url])
        .expect("add origin");
    cli.run(&temp.0, &["push", "-u", "origin", "main"])
        .expect("push main");
    cli.run(&temp.0, &["branch", "feature/local-a"])
        .expect("create local branch");
    cli.run(&temp.0, &["checkout", "-qb", "feature/remote-only"])
        .expect("create remote branch");
    cli.run(
        &temp.0,
        &["commit", "--allow-empty", "-qm", "remote commit"],
    )
    .expect("commit remote branch");
    cli.run(&temp.0, &["push", "origin", "feature/remote-only"])
        .expect("push remote branch");
    cli.run(&temp.0, &["checkout", "-q", "main"])
        .expect("return to main");
    cli.run(&temp.0, &["branch", "-D", "feature/remote-only"])
        .expect("drop local remote-only copy");
    cli.run(&temp.0, &["tag", "v1.0-light"])
        .expect("create lightweight tag");
    cli.run(&temp.0, &["tag", "-a", "v2.0-ann", "-m", "Annotated tag"])
        .expect("create annotated tag");
    std::fs::write(temp.0.join("tracked.txt"), "stashed edit\n").expect("write tracked file");
    cli.run(&temp.0, &["stash", "push", "-qm", "stash-entry"])
        .expect("create stash");

    let mut progressive = load_snapshot_head_only(&temp.0).expect("load head-only snapshot");
    let local = load_local_refs(&progressive.context, &cli).expect("load local refs");
    apply_local_refs(&mut progressive, local);
    let remote_tags =
        load_remote_and_tag_refs(&progressive.context, &cli).expect("load remote and tag refs");
    apply_remote_and_tag_refs(&mut progressive, remote_tags);
    let progressive = load_working_tree_snapshot(progressive, &cli).expect("load working tree");

    let fast = load_snapshot_fast(&temp.0).expect("load fast snapshot");
    let full = load_snapshot(&temp.0, &cli).expect("load full snapshot");
    let scoped = refresh_snapshot_scoped(&progressive, WatchScope::ALL, false, &cli)
        .expect("scoped refresh");

    assert_eq!(progressive.refs_fingerprint, fast.refs_fingerprint);
    assert_eq!(progressive.refs_fingerprint, full.refs_fingerprint);
    assert_eq!(progressive.refs_fingerprint, scoped.refs_fingerprint);
    assert_eq!(progressive.sidebar_fingerprint, scoped.sidebar_fingerprint);
}

#[test]
fn git_index_and_metadata_stamp_detects_ref_and_index_changes() {
    let (temp, cli) = initialized_repo("git-stamp");
    let context = RepoContext::open(&temp.0).expect("open context");

    let meta_initial = git_metadata_stamp(&context).expect("initial meta stamp");
    let full_initial = git_index_and_metadata_stamp(&context).expect("initial full stamp");
    assert_eq!(meta_initial, git_metadata_stamp(&context).unwrap());
    assert_eq!(
        full_initial,
        git_index_and_metadata_stamp(&context).unwrap()
    );

    std::fs::write(temp.0.join("tracked.txt"), "staged edit\n").expect("modify tracked file");
    cli.run(&temp.0, &["add", "tracked.txt"])
        .expect("stage file");
    let meta_after_add = git_metadata_stamp(&context).expect("meta stamp after add");
    let full_after_add = git_index_and_metadata_stamp(&context).expect("full stamp after add");
    assert_eq!(meta_initial, meta_after_add);
    assert_ne!(full_initial, full_after_add);

    cli.run(&temp.0, &["commit", "-qm", "commit staged edit"])
        .expect("commit change");
    let meta_after_commit = git_metadata_stamp(&context).expect("meta stamp after commit");
    let full_after_commit =
        git_index_and_metadata_stamp(&context).expect("full stamp after commit");
    assert_ne!(meta_after_add, meta_after_commit);
    assert_ne!(full_after_add, full_after_commit);

    cli.run(&temp.0, &["branch", "feature/stamp"])
        .expect("create branch");
    let meta_after_branch = git_metadata_stamp(&context).expect("meta stamp after branch");
    assert_ne!(meta_after_commit, meta_after_branch);

    std::fs::write(temp.0.join("tracked.txt"), "stash edit\n").expect("edit before stash");
    cli.run(&temp.0, &["stash", "push", "-qm", "stamp-stash"])
        .expect("stash change");
    let meta_after_stash = git_metadata_stamp(&context).expect("meta stamp after stash");
    assert_ne!(meta_after_branch, meta_after_stash);
}

#[test]
#[ignore = "manual benchmark: compare gix vs git for-each-ref on real and 5k-ref repos"]
fn bench_gix_vs_cli_refs() {
    use std::time::Instant;
    let cli = GitCli::default();

    // 1. Real local repository
    let real_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let real_ctx = RepoContext::open(real_path).expect("open real repo");
    let real_repo = crate::open_repo_cached(&real_ctx.work_dir).expect("open gix");

    // Warm up
    let cli_local = refs::load_local_refs_cli(&real_ctx, &cli).unwrap();
    let gix_local = refs::load_local_refs_gix(&real_repo).unwrap();
    assert_eq!(cli_local.branches, gix_local.branches);
    assert_eq!(cli_local.branch_tips, gix_local.branch_tips);
    assert_eq!(cli_local.branch_upstreams, gix_local.branch_upstreams);

    let cli_rt = refs::load_remote_and_tag_refs_cli(&real_ctx, &cli).unwrap();
    let gix_rt = refs::load_remote_and_tag_refs_gix(&real_repo).unwrap();
    assert_eq!(cli_rt.remote_branches, gix_rt.remote_branches);
    assert_eq!(cli_rt.remote_branch_tips, gix_rt.remote_branch_tips);
    assert_eq!(cli_rt.tags, gix_rt.tags);
    assert_eq!(cli_rt.tag_tips, gix_rt.tag_tips);

    let iters = 20;
    let t0 = Instant::now();
    for _ in 0..iters {
        let _ = refs::load_local_refs_cli(&real_ctx, &cli).unwrap();
    }
    let cli_local_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    let t0 = Instant::now();
    for _ in 0..iters {
        let repo = crate::open_repo_cached(&real_ctx.work_dir).unwrap();
        let _ = refs::load_local_refs_gix(&repo).unwrap();
    }
    let gix_local_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    let t0 = Instant::now();
    for _ in 0..iters {
        let _ = refs::load_remote_and_tag_refs_cli(&real_ctx, &cli).unwrap();
    }
    let cli_rt_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    let t0 = Instant::now();
    for _ in 0..iters {
        let repo = crate::open_repo_cached(&real_ctx.work_dir).unwrap();
        let _ = refs::load_remote_and_tag_refs_gix(&repo).unwrap();
    }
    let gix_rt_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    println!(
        "[REAL repo ({} local, {} remote, {} tags)] local: cli={:.2}ms vs gix={:.2}ms | remote+tags: cli={:.2}ms vs gix={:.2}ms",
        cli_local.branches.len(),
        cli_rt.remote_branches.len(),
        cli_rt.tags.len(),
        cli_local_ms,
        gix_local_ms,
        cli_rt_ms,
        gix_rt_ms
    );

    // 2. Synthetic 5,000-ref packed repo (100 local, 2500 remote, 2400 tags)
    let temp = TempRepo::new("bench-5k");
    cli.run(&temp.0, &["init", "-q"]).unwrap();
    cli.run(&temp.0, &["config", "user.name", "Bench"]).unwrap();
    cli.run(&temp.0, &["config", "user.email", "bench@example.com"])
        .unwrap();
    std::fs::write(temp.0.join("README.md"), "bench\n").unwrap();
    cli.run(&temp.0, &["add", "README.md"]).unwrap();
    cli.run(&temp.0, &["commit", "-qm", "init"]).unwrap();
    let head_hex = String::from_utf8_lossy(
        &cli.output(&temp.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    cli.run(
        &temp.0,
        &["tag", "-a", "v0-annotated", "-m", "annotated tag"],
    )
    .unwrap();
    let tag_oid = String::from_utf8_lossy(
        &cli.output(&temp.0, &["rev-parse", "refs/tags/v0-annotated"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();

    let mut update_stdin = String::new();
    for i in 0..100 {
        update_stdin.push_str(&format!("create refs/heads/feat-{i:04} {head_hex}\n"));
    }
    for i in 0..2500 {
        update_stdin.push_str(&format!(
            "create refs/remotes/origin/branch-{i:04} {head_hex}\n"
        ));
    }
    for i in 0..1200 {
        update_stdin.push_str(&format!("create refs/tags/light-{i:04} {head_hex}\n"));
        update_stdin.push_str(&format!("create refs/tags/annot-{i:04} {tag_oid}\n"));
    }
    let mut child = std::process::Command::new("git")
        .args(["update-ref", "--stdin"])
        .current_dir(&temp.0)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(update_stdin.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
    cli.run(&temp.0, &["pack-refs", "--all"]).unwrap();

    let big_ctx = RepoContext::open(&temp.0).unwrap();
    let big_repo = crate::open_repo_cached(&big_ctx.work_dir).unwrap();
    let cli_local_b = refs::load_local_refs_cli(&big_ctx, &cli).unwrap();
    let gix_local_b = refs::load_local_refs_gix(&big_repo).unwrap();
    assert_eq!(cli_local_b.branches, gix_local_b.branches);
    assert_eq!(cli_local_b.branch_tips, gix_local_b.branch_tips);

    let cli_rt_b = refs::load_remote_and_tag_refs_cli(&big_ctx, &cli).unwrap();
    let gix_rt_b = refs::load_remote_and_tag_refs_gix(&big_repo).unwrap();
    assert_eq!(cli_rt_b.remote_branches, gix_rt_b.remote_branches);
    assert_eq!(cli_rt_b.remote_branch_tips, gix_rt_b.remote_branch_tips);
    assert_eq!(cli_rt_b.tags, gix_rt_b.tags);
    assert_eq!(cli_rt_b.tag_tips, gix_rt_b.tag_tips);

    let iters = 10;
    let t0 = Instant::now();
    for _ in 0..iters {
        let _ = refs::load_local_refs_cli(&big_ctx, &cli).unwrap();
    }
    let cli_local_b_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    let t0 = Instant::now();
    for _ in 0..iters {
        let repo = crate::open_repo_cached(&big_ctx.work_dir).unwrap();
        let _ = refs::load_local_refs_gix(&repo).unwrap();
    }
    let gix_local_b_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    let t0 = Instant::now();
    for _ in 0..iters {
        let _ = refs::load_remote_and_tag_refs_cli(&big_ctx, &cli).unwrap();
    }
    let cli_rt_b_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    let t0 = Instant::now();
    for _ in 0..iters {
        let repo = crate::open_repo_cached(&big_ctx.work_dir).unwrap();
        let _ = refs::load_remote_and_tag_refs_gix(&repo).unwrap();
    }
    let gix_rt_b_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    println!(
        "[5K-REF packed repo ({} local, {} remote, {} tags)] local: cli={:.2}ms vs gix={:.2}ms | remote+tags: cli={:.2}ms vs gix={:.2}ms",
        cli_local_b.branches.len(),
        cli_rt_b.remote_branches.len(),
        cli_rt_b.tags.len(),
        cli_local_b_ms,
        gix_local_b_ms,
        cli_rt_b_ms,
        gix_rt_b_ms
    );
}

#[test]
fn gix_refs_loaders_match_cli_including_upstreams_and_annotated_tags() {
    let temp = TempRepo::new("gix-refs-parity");
    let cli = GitCli::default();
    cli.run(&temp.0, &["init", "-q", "-b", "main"]).unwrap();
    cli.run(&temp.0, &["config", "user.name", "Test"]).unwrap();
    cli.run(&temp.0, &["config", "user.email", "test@example.com"])
        .unwrap();
    std::fs::write(temp.0.join("a.txt"), "one\n").unwrap();
    cli.run(&temp.0, &["add", "a.txt"]).unwrap();
    cli.run(&temp.0, &["commit", "-qm", "init"]).unwrap();
    let head_hex = String::from_utf8_lossy(
        &cli.output(&temp.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();

    cli.run(&temp.0, &["branch", "feature/demo"]).unwrap();
    cli.run(
        &temp.0,
        &["remote", "add", "origin", "https://example.com/repo.git"],
    )
    .unwrap();
    cli.run(
        &temp.0,
        &["update-ref", "refs/remotes/origin/main", &head_hex],
    )
    .unwrap();
    cli.run(
        &temp.0,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    )
    .unwrap();
    cli.run(
        &temp.0,
        &["branch", "--set-upstream-to=origin/main", "main"],
    )
    .unwrap();
    cli.run(&temp.0, &["tag", "v0.1-light"]).unwrap();
    cli.run(&temp.0, &["tag", "-a", "v0.2-annot", "-m", "Annotated"])
        .unwrap();

    let ctx = RepoContext::open(&temp.0).unwrap();
    let gix_local = load_local_refs(&ctx, &cli).unwrap();
    let cli_local = refs::load_local_refs_cli(&ctx, &cli).unwrap();
    assert_eq!(gix_local.branches, cli_local.branches);
    assert_eq!(gix_local.branch_tips, cli_local.branch_tips);
    assert_eq!(gix_local.branch_upstreams, cli_local.branch_upstreams);

    let gix_rt = load_remote_and_tag_refs(&ctx, &cli).unwrap();
    let cli_rt = refs::load_remote_and_tag_refs_cli(&ctx, &cli).unwrap();
    assert_eq!(gix_rt.remote_branches, cli_rt.remote_branches);
    assert_eq!(gix_rt.remote_branch_tips, cli_rt.remote_branch_tips);
    assert_eq!(gix_rt.tags, cli_rt.tags);
    assert_eq!(gix_rt.tag_tips, cli_rt.tag_tips);
    assert!(!gix_rt.remote_branches.iter().any(|r| r.ends_with("/HEAD")));
}

#[test]
fn remote_and_tag_refs_stamp_skips_remote_scan_on_local_ops_and_invalidates_on_tag_change() {
    let temp = TempRepo::new("rt-stamp-split");
    let cli = GitCli::default();
    cli.run(&temp.0, &["init", "-q", "-b", "main"]).unwrap();
    cli.run(&temp.0, &["config", "user.name", "Test"]).unwrap();
    cli.run(&temp.0, &["config", "user.email", "test@example.com"])
        .unwrap();
    std::fs::write(temp.0.join("file.txt"), "v1\n").unwrap();
    cli.run(&temp.0, &["add", "file.txt"]).unwrap();
    cli.run(&temp.0, &["commit", "-qm", "initial"]).unwrap();
    let head_hex = String::from_utf8_lossy(
        &cli.output(&temp.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    cli.run(
        &temp.0,
        &["update-ref", "refs/remotes/origin/main", &head_hex],
    )
    .unwrap();
    cli.run(&temp.0, &["tag", "v1.0"]).unwrap();

    let initial = load_snapshot(&temp.0, &cli).unwrap();
    let initial_rt_stamp = initial
        .remote_and_tag_refs_stamp
        .expect("initial remote/tag stamp");
    assert_eq!(
        initial
            .remote_branches
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["origin/main"]
    );
    assert_eq!(
        initial.tags.iter().map(AsRef::as_ref).collect::<Vec<_>>(),
        ["v1.0"]
    );

    // Local commit + local branch creation must NOT change remote/tag stamp
    std::fs::write(temp.0.join("file.txt"), "v2\n").unwrap();
    cli.run(&temp.0, &["add", "file.txt"]).unwrap();
    cli.run(&temp.0, &["commit", "-qm", "second"]).unwrap();
    cli.run(&temp.0, &["branch", "local-only"]).unwrap();
    assert_eq!(
        refs::git_remote_and_tag_refs_stamp(&initial.context),
        Some(initial_rt_stamp)
    );

    let after_local =
        refresh_snapshot_scoped(&initial, WatchScope::REFS_OR_HEAD, false, &cli).unwrap();
    assert_eq!(
        after_local.remote_and_tag_refs_stamp,
        Some(initial_rt_stamp)
    );
    assert_ne!(after_local.head, initial.head);
    assert!(
        after_local
            .branches
            .iter()
            .any(|b| b.as_ref() == "local-only")
    );
    assert_eq!(
        after_local
            .remote_branches
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["origin/main"]
    );
    assert_eq!(
        after_local
            .tags
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["v1.0"]
    );

    // Creating a tag MUST invalidate the remote/tag stamp and be picked up
    cli.run(&temp.0, &["tag", "v2.0"]).unwrap();
    assert_ne!(
        refs::git_remote_and_tag_refs_stamp(&after_local.context),
        Some(initial_rt_stamp)
    );
    let after_tag =
        refresh_snapshot_scoped(&after_local, WatchScope::REFS_OR_HEAD, false, &cli).unwrap();
    assert_ne!(after_tag.remote_and_tag_refs_stamp, Some(initial_rt_stamp));
    assert_eq!(
        after_tag.tags.iter().map(AsRef::as_ref).collect::<Vec<_>>(),
        ["v1.0", "v2.0"]
    );
}

#[test]
fn snapshot_refresh_timings_reports_scoped_local_only_and_full_modes() {
    let (temp, cli) = initialized_repo("refresh-timings");
    let (initial, full_timings) =
        load_snapshot_with_parents_with_timings(&temp.0, Vec::new(), &cli).unwrap();
    assert!(full_timings.full_reload);
    assert!(!full_timings.remote_tags_skipped);
    assert!(full_timings.format_breakdown().starts_with("mode=full, "));

    std::fs::write(temp.0.join("tracked.txt"), "edited\n").unwrap();
    let (_, wt_timings) =
        refresh_snapshot_scoped_with_timings(&initial, WatchScope::WORKTREE_FILES, false, &cli)
            .unwrap();
    assert!(!wt_timings.full_reload);
    assert!(wt_timings.remote_tags_skipped);
    assert!(
        wt_timings
            .format_breakdown()
            .contains("mode=scoped, refs=0ms[local-only]")
    );

    cli.run(&temp.0, &["branch", "topic"]).unwrap();
    let (_, local_ref_timings) =
        refresh_snapshot_scoped_with_timings(&initial, WatchScope::REFS_OR_HEAD, false, &cli)
            .unwrap();
    assert!(!local_ref_timings.full_reload);
    assert!(local_ref_timings.remote_tags_skipped);
    assert!(
        local_ref_timings
            .format_breakdown()
            .contains("[local-only]")
    );
}
