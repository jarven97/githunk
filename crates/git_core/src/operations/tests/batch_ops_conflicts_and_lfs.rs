use super::*;

#[test]
fn batch_pull_repository_fast_forwards_skips_dirty_and_preserves_diverged() {
    let dir = TestRepo::new(false);
    let origin = dir.0.join("origin.git");
    let local = dir.0.join("local");
    let peer = dir.0.join("peer");
    std::fs::create_dir_all(&origin).unwrap();
    std::fs::create_dir_all(&local).unwrap();
    let cli = GitCli::default();

    cli.run(&origin, &["init", "--bare", "-b", "main"]).unwrap();
    cli.run(&local, &["init", "-b", "main"]).unwrap();
    cli.run(&local, &["config", "user.name", "Tester"]).unwrap();
    cli.run(&local, &["config", "user.email", "tester@example.com"])
        .unwrap();
    std::fs::write(local.join("README.md"), "v1\n").unwrap();
    cli.run(&local, &["add", "README.md"]).unwrap();
    cli.run(&local, &["commit", "-qm", "initial"]).unwrap();

    // No upstream yet -> SkippedNoUpstream
    let (outcome, _) = batch_pull_repository(&cli, &local, BatchPullStrategy::FastForwardOnly);
    assert_eq!(outcome, BatchPullOutcome::SkippedNoUpstream);

    cli.run(
        &local,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    )
    .unwrap();
    cli.run(&local, &["push", "-u", "origin", "main"]).unwrap();

    // Already up to date -> UpToDate
    let (outcome, _) = batch_pull_repository(&cli, &local, BatchPullStrategy::FastForwardOnly);
    assert_eq!(outcome, BatchPullOutcome::UpToDate);

    // Clone peer and push a remote commit
    cli.run(
        &dir.0,
        &["clone", origin.to_str().unwrap(), peer.to_str().unwrap()],
    )
    .unwrap();
    cli.run(&peer, &["config", "user.name", "Peer"]).unwrap();
    cli.run(&peer, &["config", "user.email", "peer@example.com"])
        .unwrap();
    std::fs::write(peer.join("remote.txt"), "remote1\n").unwrap();
    cli.run(&peer, &["add", "remote.txt"]).unwrap();
    cli.run(&peer, &["commit", "-qm", "remote 1"]).unwrap();
    cli.run(&peer, &["push", "origin", "main"]).unwrap();

    // Dirty local working tree -> FastForwardOnly skips without losing edits
    std::fs::write(local.join("README.md"), "dirty edit\n").unwrap();
    let (outcome, _) = batch_pull_repository(&cli, &local, BatchPullStrategy::FastForwardOnly);
    assert_eq!(outcome, BatchPullOutcome::SkippedDirty);
    assert_eq!(
        std::fs::read_to_string(local.join("README.md")).unwrap(),
        "dirty edit\n"
    );

    // Clean local -> FastForwardOnly updates cleanly
    std::fs::write(local.join("README.md"), "v1\n").unwrap();
    let (outcome, after) = batch_pull_repository(&cli, &local, BatchPullStrategy::FastForwardOnly);
    assert_eq!(outcome, BatchPullOutcome::Updated);
    assert_eq!(after.behind, 0);
    assert!(local.join("remote.txt").exists());

    // Diverge local and remote
    std::fs::write(local.join("local_only.txt"), "local\n").unwrap();
    cli.run(&local, &["add", "local_only.txt"]).unwrap();
    cli.run(&local, &["commit", "-qm", "local diverge"])
        .unwrap();

    std::fs::write(peer.join("remote2.txt"), "remote2\n").unwrap();
    cli.run(&peer, &["add", "remote2.txt"]).unwrap();
    cli.run(&peer, &["commit", "-qm", "remote 2"]).unwrap();
    cli.run(&peer, &["push", "origin", "main"]).unwrap();

    // FastForwardOnly detects divergence without mutating local commits
    let (outcome, _) = batch_pull_repository(&cli, &local, BatchPullStrategy::FastForwardOnly);
    assert!(
        matches!(outcome, BatchPullOutcome::Diverged(_)),
        "expected Diverged, got {outcome:?}"
    );
    assert!(local.join("local_only.txt").exists());

    // RebaseAutostash rebases diverged branch while preserving dirty edits
    std::fs::write(local.join("README.md"), "keep me\n").unwrap();
    let (outcome, after) = batch_pull_repository(&cli, &local, BatchPullStrategy::RebaseAutostash);
    assert_eq!(outcome, BatchPullOutcome::Updated);
    assert_eq!(after.behind, 0);
    assert!(local.join("local_only.txt").exists());
    assert!(local.join("remote2.txt").exists());
    assert_eq!(
        std::fs::read_to_string(local.join("README.md")).unwrap(),
        "keep me\n"
    );
}

#[test]
fn delete_worktree_file_refuses_directory_containing_nested_git_repository() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();
    let nested_repo = repo.0.join("vendor").join("embedded");
    std::fs::create_dir_all(nested_repo.join(".git")).unwrap();
    std::fs::write(nested_repo.join("keep.txt"), "precious\n").unwrap();

    // Discarding either the nested repo directly or a parent folder containing it must fail.
    let err = discard_file_changes(&cli, &context, Path::new("vendor"), true)
        .expect_err("must refuse discarding directory containing nested .git");
    assert!(
        err.to_string().contains("nested Git repository"),
        "unexpected error: {err}"
    );
    assert!(nested_repo.join("keep.txt").exists());

    // A nested `.git` file (such as a linked worktree/submodule gitdir pointer) must also be protected.
    let linked = repo.0.join("linked_wt");
    std::fs::create_dir_all(&linked).unwrap();
    std::fs::write(linked.join(".git"), "gitdir: /tmp/somewhere\n").unwrap();
    let err = delete_worktree_file(&context, Path::new("linked_wt"))
        .expect_err("must refuse discarding directory containing nested .git file");
    assert!(err.to_string().contains("nested Git repository"));
    assert!(linked.join(".git").exists());

    // Plain untracked directory without `.git` is still removed normally.
    let plain = repo.0.join("scratch_dir");
    std::fs::create_dir_all(plain.join("sub")).unwrap();
    std::fs::write(plain.join("sub").join("tmp.txt"), "temp\n").unwrap();
    discard_file_changes(&cli, &context, Path::new("scratch_dir"), true)
        .expect("plain untracked directory should be discarded cleanly");
    assert!(!plain.exists());
}

#[cfg(unix)]
#[test]
fn fetch_all_background_times_out_slow_remote_and_kills_child() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    let cli = GitCli::default();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "githunk-bg-fetch-timeout-{}-{nonce}",
        std::process::id()
    ));
    let remote_bare = root.join("remote.git");
    let local = root.join("local");
    let slow_upload_pack = root.join("slow-upload-pack.sh");
    std::fs::create_dir_all(&remote_bare).unwrap();
    cli.run(&remote_bare, &["init", "--bare", "-q"]).unwrap();
    cli.run(
        &root,
        &[
            "clone",
            "-q",
            remote_bare.to_str().unwrap(),
            local.to_str().unwrap(),
        ],
    )
    .unwrap();

    // Simulate a stalled remote by wrapping `git-upload-pack` with a sleep.
    std::fs::write(&slow_upload_pack, "#!/bin/sh\nsleep 15\n").unwrap();
    std::fs::set_permissions(&slow_upload_pack, std::fs::Permissions::from_mode(0o755)).unwrap();
    cli.run(
        &local,
        &[
            "config",
            "remote.origin.uploadpack",
            slow_upload_pack.to_str().unwrap(),
        ],
    )
    .unwrap();

    let context = RepoContext::open(&local).unwrap();
    let started = Instant::now();
    let err = fetch_all_background_with_timeout(&cli, &context, Duration::from_millis(250), None)
        .expect_err("slow background fetch must time out");
    let elapsed = started.elapsed();

    match err {
        CliError::TimedOut { timeout, .. } => {
            assert_eq!(timeout, Duration::from_millis(250));
        }
        other => panic!("expected CliError::TimedOut, got {other:?}"),
    }
    assert!(
        elapsed < Duration::from_secs(3),
        "timed-out background fetch should kill child promptly, took {elapsed:?}"
    );

    // Cancellation token also aborts promptly before timeout expires.
    let cancel = crate::CancellationToken::new();
    let canceller = cancel.clone();
    let cancel_thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        canceller.cancel();
    });
    let cancel_started = Instant::now();
    let cancel_err =
        fetch_all_background_with_timeout(&cli, &context, Duration::from_secs(10), Some(&cancel))
            .expect_err("cancelled background fetch must abort");
    cancel_thread.join().unwrap();
    assert!(
        matches!(cancel_err, CliError::Cancelled { .. }),
        "expected CliError::Cancelled, got {cancel_err:?}"
    );
    assert!(
        cancel_started.elapsed() < Duration::from_secs(3),
        "cancelled background fetch should abort promptly, took {:?}",
        cancel_started.elapsed()
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn cherry_pick_conflict_detects_head_and_supports_continue_and_abort() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();

    cli.run(&repo.0, &["checkout", "-qb", "feature"]).unwrap();
    std::fs::write(repo.0.join("tracked.txt"), "feature change\n").unwrap();
    cli.run(&repo.0, &["commit", "-qam", "feature commit"])
        .unwrap();
    let feature_oid = String::from_utf8(
        cli.output(&repo.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    cli.run(&repo.0, &["checkout", "-q", "main"]).unwrap();
    std::fs::write(repo.0.join("tracked.txt"), "main change\n").unwrap();
    cli.run(&repo.0, &["commit", "-qam", "main commit"])
        .unwrap();

    // Conflict on cherry-pick -> snapshot detects cherry_pick_head, abort clears it.
    assert!(cherry_pick_commit(&cli, &context, &feature_oid).is_err());
    let snap = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap.cherry_pick_head.is_some());
    assert!(snap.merge_head.is_none());
    assert!(snap.revert_head.is_none());
    assert!(snap.changes.iter().any(|c| c.is_conflict()));

    abort_cherry_pick(&cli, &context).unwrap();
    let snap_aborted = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_aborted.cherry_pick_head.is_none());
    assert!(snap_aborted.changes.is_empty());

    // Conflict again -> resolve & stage -> continue_cherry_pick completes cleanly.
    assert!(cherry_pick_commit(&cli, &context, &feature_oid).is_err());
    write_resolved_file(
        &cli,
        &context,
        std::path::Path::new("tracked.txt"),
        "resolved cherry-pick\n",
    )
    .unwrap();
    let snap_resolved = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_resolved.cherry_pick_head.is_some());
    assert!(!snap_resolved.changes.iter().any(|c| c.is_conflict()));

    continue_cherry_pick(&cli, &context).unwrap();
    let snap_done = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_done.cherry_pick_head.is_none());
    assert!(snap_done.changes.is_empty());
}

#[test]
fn revert_conflict_detects_head_and_supports_continue_and_abort() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = RepoContext::open(&repo.0).unwrap();

    std::fs::write(repo.0.join("tracked.txt"), "second version\n").unwrap();
    cli.run(&repo.0, &["commit", "-qam", "second commit"])
        .unwrap();
    let second_oid = String::from_utf8(
        cli.output(&repo.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    std::fs::write(repo.0.join("tracked.txt"), "third version\n").unwrap();
    cli.run(&repo.0, &["commit", "-qam", "third commit"])
        .unwrap();

    // Reverting second_oid conflicts with third_oid -> snapshot detects revert_head.
    assert!(revert_commit(&cli, &context, &second_oid).is_err());
    let snap = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap.revert_head.is_some());
    assert!(snap.merge_head.is_none());
    assert!(snap.cherry_pick_head.is_none());
    assert!(snap.changes.iter().any(|c| c.is_conflict()));

    abort_revert(&cli, &context).unwrap();
    let snap_aborted = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_aborted.revert_head.is_none());
    assert!(snap_aborted.changes.is_empty());

    // Conflict again -> resolve & stage -> continue_revert completes cleanly.
    assert!(revert_commit(&cli, &context, &second_oid).is_err());
    write_resolved_file(
        &cli,
        &context,
        std::path::Path::new("tracked.txt"),
        "resolved revert\n",
    )
    .unwrap();
    let snap_resolved = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_resolved.revert_head.is_some());
    assert!(!snap_resolved.changes.iter().any(|c| c.is_conflict()));

    continue_revert(&cli, &context).unwrap();
    let snap_done = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snap_done.revert_head.is_none());
    assert!(snap_done.changes.is_empty());
}

#[test]
fn error_mentions_git_lfs_detects_filter_process_and_command_not_found() {
    let err = CliError::Failed {
        program: "git reset --hard HEAD".into(),
        status: std::process::ExitStatus::default(),
        stderr: "git-lfs filter-process: git-lfs: command not found\nfatal: the remote end hung up unexpectedly".into(),
    };
    assert!(error_mentions_git_lfs(&err));

    let not_git_cmd = CliError::Failed {
        program: "git lfs pull".into(),
        status: std::process::ExitStatus::default(),
        stderr: "git: 'lfs' is not a git command. See 'git --help'.".into(),
    };
    assert!(error_mentions_git_lfs(&not_git_cmd));

    let unrelated = CliError::Failed {
        program: "git reset --hard HEAD".into(),
        status: std::process::ExitStatus::default(),
        stderr: "fatal: ambiguous argument 'HEAD': unknown revision".into(),
    };
    assert!(!error_mentions_git_lfs(&unrelated));
}

#[test]
fn repo_uses_git_lfs_detects_gitattributes_info_attributes_and_lfs_dir() {
    let repo = TestRepo::new(false);
    let ctx = RepoContext::open(&repo.0).unwrap();

    // Plain repo does not use Git LFS.
    assert!(!repo_uses_git_lfs(&ctx.work_dir));

    // Commented out filter=lfs in .gitattributes should not trigger.
    std::fs::write(
        ctx.work_dir.join(".gitattributes"),
        "# *.bin filter=lfs diff=lfs merge=lfs -text\n*.txt text=auto\n",
    )
    .unwrap();
    assert!(!repo_uses_git_lfs(&ctx.work_dir));

    // Active filter=lfs in .gitattributes triggers detection.
    std::fs::write(
        ctx.work_dir.join(".gitattributes"),
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    assert!(repo_uses_git_lfs(&ctx.work_dir));

    // Removing .gitattributes clears it; .git/info/attributes triggers it.
    std::fs::remove_file(ctx.work_dir.join(".gitattributes")).unwrap();
    assert!(!repo_uses_git_lfs(&ctx.work_dir));
    std::fs::create_dir_all(ctx.git_dir.join("info")).unwrap();
    std::fs::write(ctx.git_dir.join("info/attributes"), "*.psd filter=lfs\n").unwrap();
    assert!(repo_uses_git_lfs(&ctx.work_dir));

    // Removing info/attributes clears it; .git/lfs directory triggers it.
    std::fs::remove_file(ctx.git_dir.join("info/attributes")).unwrap();
    assert!(!repo_uses_git_lfs(&ctx.work_dir));
    std::fs::create_dir_all(ctx.git_dir.join("lfs")).unwrap();
    assert!(repo_uses_git_lfs(&ctx.work_dir));
}

#[test]
fn fetch_all_and_background_fetch_sync_initialized_submodules_in_main_and_linked_worktrees() {
    let cli = GitCli::default();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "githunk-worktree-sub-fetch-{}-{nonce}",
        std::process::id()
    ));
    let sub_seed = root.join("sub-seed");
    let sub_bare = root.join("sub.git");
    let parent_seed = root.join("parent-seed");
    let parent_bare = root.join("parent.git");
    let local_main = root.join("local-main");
    let linked_wt = root.join("local-wt");
    std::fs::create_dir_all(&sub_seed).unwrap();
    std::fs::create_dir_all(&parent_seed).unwrap();

    // 1. Create submodule bare remote and seed commit.
    cli.run(&sub_seed, &["init", "-q", "-b", "main"]).unwrap();
    cli.run(&sub_seed, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&sub_seed, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&sub_seed, &["config", "commit.gpgsign", "false"])
        .unwrap();
    std::fs::write(sub_seed.join("lib.txt"), "v1\n").unwrap();
    cli.run(&sub_seed, &["add", "lib.txt"]).unwrap();
    cli.run(&sub_seed, &["commit", "-qm", "sub v1"]).unwrap();
    cli.run(
        &root,
        &[
            "clone",
            "--bare",
            "-q",
            sub_seed.to_str().unwrap(),
            sub_bare.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(
        &sub_seed,
        &["remote", "add", "origin", sub_bare.to_str().unwrap()],
    )
    .unwrap();

    // 2. Create parent repo with an initialized submodule (`vendor/lib`) and push to bare parent.
    cli.run(&parent_seed, &["init", "-q", "-b", "main"])
        .unwrap();
    cli.run(&parent_seed, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&parent_seed, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&parent_seed, &["config", "commit.gpgsign", "false"])
        .unwrap();
    std::fs::write(parent_seed.join("README.md"), "parent\n").unwrap();
    cli.run(&parent_seed, &["add", "README.md"]).unwrap();
    cli.run(&parent_seed, &["commit", "-qm", "parent init"])
        .unwrap();
    cli.run(
        &parent_seed,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub_bare.to_str().unwrap(),
            "vendor/lib",
        ],
    )
    .unwrap();
    cli.run(&parent_seed, &["commit", "-qm", "add submodule"])
        .unwrap();
    cli.run(
        &root,
        &[
            "clone",
            "--bare",
            "-q",
            parent_seed.to_str().unwrap(),
            parent_bare.to_str().unwrap(),
        ],
    )
    .unwrap();

    // 3. Clone main worktree with submodules, then create a linked worktree and init its submodule.
    cli.run(
        &root,
        &[
            "-c",
            "protocol.file.allow=always",
            "clone",
            "--recurse-submodules",
            "-q",
            parent_bare.to_str().unwrap(),
            local_main.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(
        &local_main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feat/wt",
            linked_wt.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(
        &linked_wt,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "--init",
            "--",
            "vendor/lib",
        ],
    )
    .unwrap();

    // Also add an uninitialized `.gitmodules` entry in linked_wt to verify it is safely skipped.
    // Normalize backslashes to forward slashes so Git's config parser accepts Windows paths.
    let uninit_sub = linked_wt.join("vendor/uninit");
    std::fs::create_dir_all(&uninit_sub).unwrap();
    let existing_gm = std::fs::read_to_string(linked_wt.join(".gitmodules")).unwrap();
    let sub_bare_git_url = sub_bare.to_str().unwrap().replace('\\', "/");
    std::fs::write(
        linked_wt.join(".gitmodules"),
        format!(
            "{existing_gm}\n[submodule \"vendor/uninit\"]\n\tpath = vendor/uninit\n\turl = {sub_bare_git_url}\n",
        ),
    )
    .unwrap();

    let main_ctx = RepoContext::open(&local_main).unwrap();
    let linked_ctx = RepoContext::open(&linked_wt).unwrap();
    assert!(repo_has_fetchable_submodules(&main_ctx));
    assert!(repo_has_fetchable_submodules(&linked_ctx));

    // 4. Advance submodule remote to v2 and run `fetch_all` from the linked worktree.
    std::fs::write(sub_seed.join("lib.txt"), "v2\n").unwrap();
    cli.run(&sub_seed, &["add", "lib.txt"]).unwrap();
    cli.run(&sub_seed, &["commit", "-qm", "sub v2"]).unwrap();
    cli.run(&sub_seed, &["push", "-q", "origin", "main"])
        .unwrap();
    let sub_v2 = String::from_utf8(
        cli.output(&sub_seed, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    fetch_all(&cli, &linked_ctx).unwrap();
    let linked_sub_remote_head = String::from_utf8(
        cli.output(
            &linked_wt.join("vendor/lib"),
            &["rev-parse", "refs/remotes/origin/main"],
            None,
        )
        .unwrap()
        .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    assert_eq!(linked_sub_remote_head, sub_v2);

    // 5. Advance submodule remote to v3 and remove parent's `origin` remote in `local_main`
    //    to verify `fetch_all_background` still fetches the initialized submodule.
    std::fs::write(sub_seed.join("lib.txt"), "v3\n").unwrap();
    cli.run(&sub_seed, &["add", "lib.txt"]).unwrap();
    cli.run(&sub_seed, &["commit", "-qm", "sub v3"]).unwrap();
    cli.run(&sub_seed, &["push", "-q", "origin", "main"])
        .unwrap();
    let sub_v3 = String::from_utf8(
        cli.output(&sub_seed, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    cli.run(&local_main, &["remote", "remove", "origin"])
        .unwrap();
    assert!(!repo_has_remotes(&main_ctx));
    assert!(repo_has_fetchable_submodules(&main_ctx));
    fetch_all_background(&cli, &main_ctx).unwrap();
    let main_sub_remote_head = String::from_utf8(
        cli.output(
            &local_main.join("vendor/lib"),
            &["rev-parse", "refs/remotes/origin/main"],
            None,
        )
        .unwrap()
        .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    assert_eq!(main_sub_remote_head, sub_v3);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn classify_worktree_removal_blocker_recognizes_changes_and_submodules() {
    let dirty_err = CliError::Failed {
        program: "git".to_string(),
        status: std::process::ExitStatus::default(),
        stderr: "fatal: '/tmp/wt' contains modified or untracked files, use --force to delete it"
            .to_string(),
    };
    assert_eq!(
        classify_worktree_removal_blocker(&dirty_err),
        Some(WorktreeRemovalBlocker::Changes)
    );

    let submodule_err = CliError::Failed {
        program: "git".to_string(),
        status: std::process::ExitStatus::default(),
        stderr: "fatal: working trees containing submodules cannot be moved or removed".to_string(),
    };
    assert_eq!(
        classify_worktree_removal_blocker(&submodule_err),
        Some(WorktreeRemovalBlocker::Submodules)
    );

    let other_err = CliError::Failed {
        program: "git".to_string(),
        status: std::process::ExitStatus::default(),
        stderr: "fatal: '/tmp/wt' is not a working tree".to_string(),
    };
    assert_eq!(classify_worktree_removal_blocker(&other_err), None);
}

#[test]
fn remove_worktree_requires_force_when_dirty_and_force_removes_it() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = context(&repo);
    let head_oid = head(&repo, &cli);

    let worktree_path = repo.0.parent().unwrap().join("wt-dirty-remove");
    add_worktree(
        &cli,
        &context,
        &worktree_path,
        Some("feature/dirty"),
        &head_oid,
    )
    .unwrap();
    assert!(worktree_path.exists());

    std::fs::write(worktree_path.join("untracked.txt"), "dirty\n").unwrap();

    let err = remove_worktree(&cli, &context, &worktree_path).unwrap_err();
    assert_eq!(
        classify_worktree_removal_blocker(&err),
        Some(WorktreeRemovalBlocker::Changes)
    );
    assert!(worktree_path.exists());

    remove_worktree_force(&cli, &context, &worktree_path).unwrap();
    assert!(!worktree_path.exists());

    let _ = std::fs::remove_dir_all(&worktree_path);
}
