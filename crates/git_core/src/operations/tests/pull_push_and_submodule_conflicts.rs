use super::*;

#[test]
fn pull_with_mode_handles_fetch_ff_only_ff_and_rebase_on_diverged_branches() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let remote = add_bare_remote(&repo, "pull-modes");
    cli.run(&repo.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();

    // Clone and push a remote commit.
    let clone = repo.0.with_file_name(format!(
        "{}-pull-modes-clone",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &repo.0,
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(&clone, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&clone, &["config", "user.email", "test@example.com"])
        .unwrap();
    std::fs::write(clone.join("remote.txt"), "remote\n").unwrap();
    cli.run(&clone, &["add", "remote.txt"]).unwrap();
    cli.run(&clone, &["commit", "-qm", "remote commit"])
        .unwrap();
    cli.run(&clone, &["push", "-q", "origin", "main"]).unwrap();

    // Diverge locally.
    append_commit(&repo, &cli, "local.txt", "local\n");

    // FetchAll updates remote-tracking ref without touching worktree.
    pull_with_mode(&cli, &ctx, PullMode::FetchAll).unwrap();
    assert!(!repo.0.join("remote.txt").exists());

    // FastForwardOnly refuses diverged branches.
    assert!(pull_with_mode(&cli, &ctx, PullMode::FastForwardOnly).is_err());

    // Rebase replays local commit cleanly on top of origin/main.
    pull_with_mode(&cli, &ctx, PullMode::Rebase).unwrap();
    assert!(repo.0.join("remote.txt").exists());
    assert!(repo.0.join("local.txt").exists());

    // Push another remote commit and test FastForwardIfPossible (merges on divergence).
    std::fs::write(clone.join("remote2.txt"), "remote2\n").unwrap();
    cli.run(&clone, &["add", "remote2.txt"]).unwrap();
    cli.run(&clone, &["commit", "-qm", "remote commit 2"])
        .unwrap();
    cli.run(&clone, &["push", "-q", "origin", "main"]).unwrap();
    pull_with_mode(&cli, &ctx, PullMode::FastForwardIfPossible).unwrap();
    assert!(repo.0.join("remote2.txt").exists());

    let _ = std::fs::remove_dir_all(&clone);
    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn fetch_all_syncs_new_and_pruned_remote_branches_without_pruning_local_tags() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let remote = add_bare_remote(&repo, "fetch-all-prune");
    cli.run(&repo.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();
    // Local-only tag that must survive `--prune --no-prune-tags`.
    cli.run(&repo.0, &["tag", "local-only-tag"]).unwrap();

    // Clone, create a new remote branch, then delete another remote branch.
    let clone = repo.0.with_file_name(format!(
        "{}-fetch-all-clone",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &repo.0,
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(&clone, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&clone, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&clone, &["switch", "-q", "-c", "feature/stale"])
        .unwrap();
    cli.run(&clone, &["push", "-q", "origin", "feature/stale"])
        .unwrap();

    // First fetch picks up `origin/feature/stale`.
    fetch_all(&cli, &ctx).unwrap();
    let snap1 = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(
        snap1
            .remote_branches
            .iter()
            .any(|b| b.as_ref() == "origin/feature/stale")
    );

    // Now delete `feature/stale` on remote and push a new `feature/fresh` branch.
    cli.run(
        &clone,
        &["push", "-q", "--delete", "origin", "feature/stale"],
    )
    .unwrap();
    cli.run(&clone, &["switch", "-q", "-c", "feature/fresh"])
        .unwrap();
    std::fs::write(clone.join("fresh.txt"), "fresh\n").unwrap();
    cli.run(&clone, &["add", "fresh.txt"]).unwrap();
    cli.run(&clone, &["commit", "-qm", "fresh commit"]).unwrap();
    cli.run(&clone, &["push", "-q", "origin", "feature/fresh"])
        .unwrap();

    // Second fetch prunes `origin/feature/stale`, adds `origin/feature/fresh`, and keeps `local-only-tag`.
    fetch_all(&cli, &ctx).unwrap();
    let snap2 = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(
        !snap2
            .remote_branches
            .iter()
            .any(|b| b.as_ref() == "origin/feature/stale")
    );
    assert!(
        snap2
            .remote_branches
            .iter()
            .any(|b| b.as_ref() == "origin/feature/fresh")
    );
    assert!(snap2.tags.iter().any(|t| t.as_ref() == "local-only-tag"));

    let _ = std::fs::remove_dir_all(&clone);
    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn detects_pull_no_tracking_information_error() {
    use std::process::ExitStatus;
    #[cfg(unix)]
    let status = {
        use std::os::unix::process::ExitStatusExt;
        ExitStatus::from_raw(1 << 8)
    };
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::ExitStatusExt;
        ExitStatus::from_raw(1)
    };

    let err = CliError::Failed {
        program: "git pull --ff --progress".to_owned(),
        status,
        stderr: "There is no tracking information for the current branch.\nPlease specify which branch you want to merge with.\n".to_owned(),
    };
    assert!(is_pull_no_tracking_information(&err));

    let unrelated = CliError::Failed {
        program: "git pull".to_owned(),
        status,
        stderr: "fatal: could not read from remote repository.\n".to_owned(),
    };
    assert!(!is_pull_no_tracking_information(&unrelated));
}

#[test]
fn pull_from_remote_branch_and_track_pulls_and_sets_upstream() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let remote = add_bare_remote(&repo, "pull-no-tracking");
    cli.run(&repo.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();

    // Clone into another repo, create `dev` with a new commit, and push `dev` to `origin`.
    let clone = repo.0.with_file_name(format!(
        "{}-pull-track-clone",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&clone);
    cli.run(
        &repo.0,
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(&clone, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&clone, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&clone, &["switch", "-q", "-c", "dev"]).unwrap();
    std::fs::write(clone.join("dev.txt"), "from remote dev\n").unwrap();
    cli.run(&clone, &["add", "dev.txt"]).unwrap();
    cli.run(&clone, &["commit", "-qm", "remote dev commit"])
        .unwrap();
    cli.run(&clone, &["push", "-q", "origin", "dev"]).unwrap();

    // Locally create `dev` without tracking info and verify plain `pull` fails with no tracking info.
    cli.run(&repo.0, &["switch", "-q", "-c", "dev"]).unwrap();
    let err = pull_with_mode(&cli, &ctx, PullMode::FastForwardIfPossible).unwrap_err();
    assert!(is_pull_no_tracking_information(&err));

    // Now pull from origin/dev and set upstream.
    pull_from_remote_branch_and_track(
        &cli,
        &ctx,
        PullMode::FastForwardIfPossible,
        "origin",
        "dev",
        Some("dev"),
    )
    .unwrap();

    assert_eq!(
        std::fs::read_to_string(repo.0.join("dev.txt")).unwrap(),
        "from remote dev\n"
    );
    let snap = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(
        snap.branch_upstreams
            .iter()
            .any(|(b, u)| b.as_ref() == "dev" && u.as_ref() == "origin/dev")
    );
    // Subsequent plain `pull` succeeds without error.
    pull_with_mode(&cli, &ctx, PullMode::FastForwardIfPossible).unwrap();

    let _ = std::fs::remove_dir_all(&clone);
    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn detects_push_no_upstream_branch_error() {
    use std::process::ExitStatus;
    #[cfg(unix)]
    let status = {
        use std::os::unix::process::ExitStatusExt;
        ExitStatus::from_raw(128 << 8)
    };
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::ExitStatusExt;
        ExitStatus::from_raw(128)
    };

    let err = CliError::Failed {
        program: "git push --progress".to_owned(),
        status,
        stderr: "fatal: The current branch dev has no upstream branch.\nTo push the current branch and set the remote as upstream, use\n\n    git push --set-upstream origin dev\n".to_owned(),
    };
    assert!(is_push_no_upstream_branch(&err));

    let unrelated = CliError::Failed {
        program: "git push".to_owned(),
        status,
        stderr: "fatal: could not read from remote repository.\n".to_owned(),
    };
    assert!(!is_push_no_upstream_branch(&unrelated));
    assert!(!is_push_upstream_branch_mismatch(&unrelated));

    let mismatch = CliError::Failed {
        program: "git push".to_owned(),
        status,
        stderr: "fatal: The upstream branch of your current branch does not match\nthe name of your current branch.\n".to_owned(),
    };
    assert!(is_push_upstream_branch_mismatch(&mismatch));
    assert!(!is_push_no_upstream_branch(&mismatch));
}

#[test]
fn push_to_remote_branch_and_track_pushes_and_sets_upstream() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let remote = add_bare_remote(&repo, "push-no-upstream");
    cli.run(&repo.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();

    // Create local branch `dev` without upstream and verify plain `push` fails with no upstream branch.
    cli.run(&repo.0, &["switch", "-q", "-c", "dev"]).unwrap();
    std::fs::write(repo.0.join("dev.txt"), "local dev\n").unwrap();
    cli.run(&repo.0, &["add", "dev.txt"]).unwrap();
    cli.run(&repo.0, &["commit", "-qm", "local dev commit"])
        .unwrap();
    let err = push(&cli, &ctx).unwrap_err();
    assert!(is_push_no_upstream_branch(&err));

    // Push `dev` to `origin/dev` and set upstream.
    push_to_remote_branch_and_track(&cli, &ctx, "origin", "dev", "dev").unwrap();

    let snap = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(
        snap.branch_upstreams
            .iter()
            .any(|(b, u)| b.as_ref() == "dev" && u.as_ref() == "origin/dev")
    );
    assert!(
        snap.remote_branches
            .iter()
            .any(|b| b.as_ref() == "origin/dev")
    );

    // Subsequent plain `push` succeeds without error.
    std::fs::write(repo.0.join("dev2.txt"), "second\n").unwrap();
    cli.run(&repo.0, &["add", "dev2.txt"]).unwrap();
    cli.run(&repo.0, &["commit", "-qm", "second dev commit"])
        .unwrap();
    push(&cli, &ctx).unwrap();

    let _ = std::fs::remove_dir_all(&remote);
}

#[test]
fn submodule_checkout_branch_from_detached_head_attaches_head_and_clears_detached_ref() {
    let parent = TestRepo::new(true);
    let sub_origin = TestRepo::new(true);
    let cli = GitCli::default();

    let sub_url = sub_origin.0.to_str().unwrap();
    cli.run(
        &parent.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub_url,
            "vendor/lib",
        ],
    )
    .unwrap();
    let sub_dir = parent.0.join("vendor/lib");
    let sub_ctx = RepoContext::open(&sub_dir).unwrap();

    // Put the submodule in detached HEAD at the exact commit pointed to by `main`
    // (same state `git switch --recurse-submodules` or `git submodule update` leaves).
    let head_sha = String::from_utf8(
        cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    checkout_commit(&cli, &sub_ctx, &head_sha).unwrap();

    let detached_snap = crate::load_snapshot(&sub_dir, &cli).unwrap();
    assert_eq!(detached_snap.branch, "HEAD");
    let detached_history = crate::load_history(&sub_ctx, &cli).unwrap();
    assert!(
        detached_history.commits[0].refs.iter().any(|r| r == "HEAD"),
        "detached submodule HEAD must carry standalone HEAD ref"
    );

    // Switching the submodule to `main` attaches HEAD and clears standalone `HEAD`.
    checkout_branch(&cli, &sub_ctx, "main").unwrap();
    let attached_snap = crate::load_snapshot(&sub_dir, &cli).unwrap();
    assert_eq!(attached_snap.branch, "main");
    let attached_history = crate::load_history(&sub_ctx, &cli).unwrap();
    assert!(
        attached_history.commits[0]
            .refs
            .iter()
            .any(|r| r == "HEAD -> main"),
        "attached submodule must report HEAD -> main, got {:?}",
        attached_history.commits[0].refs
    );
    assert!(
        !attached_history.commits[0].refs.iter().any(|r| r == "HEAD"),
        "attached submodule must not keep standalone HEAD ref, got {:?}",
        attached_history.commits[0].refs
    );
}

#[test]
fn resolve_submodule_conflict_handles_current_incoming_working_tree_and_modify_delete() {
    let cli = GitCli::default();

    let setup_conflict = || {
        let parent = TestRepo::new(true);
        let sub_origin = TestRepo::new(true);
        cli.run(
            &parent.0,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                sub_origin.0.to_str().unwrap(),
                "vendor/lib",
            ],
        )
        .unwrap();
        cli.run(&parent.0, &["commit", "-qm", "add submodule"])
            .unwrap();

        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&sub_dir, &["config", "user.name", "GitHunk Test"])
            .unwrap();
        cli.run(&sub_dir, &["config", "user.email", "test@example.com"])
            .unwrap();
        cli.run(&sub_dir, &["config", "commit.gpgsign", "false"])
            .unwrap();
        let base_oid = String::from_utf8(
            cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();

        // Create branch `theirs` advancing submodule.
        cli.run(&parent.0, &["switch", "-q", "-c", "theirs"])
            .unwrap();
        std::fs::write(sub_dir.join("tracked.txt"), "theirs\n").unwrap();
        cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
        cli.run(&sub_dir, &["commit", "-qm", "sub theirs"]).unwrap();
        let theirs_oid = String::from_utf8(
            cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
        cli.run(&parent.0, &["commit", "-qm", "bump theirs"])
            .unwrap();

        // Switch back to `main`, reset submodule to base, and create an `ours` commit.
        cli.run(&parent.0, &["switch", "-q", "main"]).unwrap();
        cli.run(&sub_dir, &["checkout", "--force", "--detach", &base_oid])
            .unwrap();
        std::fs::write(sub_dir.join("tracked.txt"), "ours\n").unwrap();
        cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
        cli.run(&sub_dir, &["commit", "-qm", "sub ours"]).unwrap();
        let ours_oid = String::from_utf8(
            cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
        cli.run(&parent.0, &["commit", "-qm", "bump ours"]).unwrap();

        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success(), "expected submodule merge conflict");

        (parent, sub_origin, base_oid, ours_oid, theirs_oid)
    };

    // 1. Accept Current (Ours)
    {
        let (parent, _sub, _base, ours_oid, _theirs) = setup_conflict();
        let ctx = context(&parent);
        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Current,
        )
        .unwrap();
        let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
        assert!(!snap.changes.iter().any(|c| c.is_conflict()));
        let sub_head = String::from_utf8(
            cli.output(&parent.0.join("vendor/lib"), &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap();
        assert_eq!(sub_head.trim(), ours_oid);
    }

    // 2. Accept Incoming (Theirs)
    {
        let (parent, _sub, _base, _ours, theirs_oid) = setup_conflict();
        let ctx = context(&parent);
        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
        assert!(!snap.changes.iter().any(|c| c.is_conflict()));
        let sub_head = String::from_utf8(
            cli.output(&parent.0.join("vendor/lib"), &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap();
        assert_eq!(sub_head.trim(), theirs_oid);
    }

    // 3. Stage Working Tree (base_oid checked out manually in working tree)
    {
        let (parent, _sub, base_oid, _ours, _theirs) = setup_conflict();
        let ctx = context(&parent);
        cli.run(
            &parent.0.join("vendor/lib"),
            &["checkout", "--force", "--detach", &base_oid],
        )
        .unwrap();
        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::WorkingTree,
        )
        .unwrap();
        let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
        assert!(!snap.changes.iter().any(|c| c.is_conflict()));
        let ls = String::from_utf8(
            cli.output(&parent.0, &["ls-files", "--stage", "vendor/lib"], None)
                .unwrap()
                .stdout,
        )
        .unwrap();
        assert!(ls.contains(&base_oid), "expected staged base_oid, got {ls}");
    }

    // 4. Modify/Delete conflict: Incoming removed submodule, accepting Incoming removes it cleanly
    {
        let parent = TestRepo::new(true);
        let sub_origin = TestRepo::new(true);
        cli.run(
            &parent.0,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                sub_origin.0.to_str().unwrap(),
                "vendor/lib",
            ],
        )
        .unwrap();
        cli.run(&parent.0, &["commit", "-qm", "add submodule"])
            .unwrap();

        cli.run(&parent.0, &["switch", "-q", "-c", "remove-sub"])
            .unwrap();
        cli.run(&parent.0, &["rm", "-f", "vendor/lib"]).unwrap();
        cli.run(&parent.0, &["commit", "-qm", "remove submodule"])
            .unwrap();

        cli.run(&parent.0, &["switch", "-q", "main"]).unwrap();
        cli.run(
            &parent.0,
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
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&sub_dir, &["config", "user.name", "GitHunk Test"])
            .unwrap();
        cli.run(&sub_dir, &["config", "user.email", "test@example.com"])
            .unwrap();
        cli.run(&sub_dir, &["config", "commit.gpgsign", "false"])
            .unwrap();
        std::fs::write(sub_dir.join("tracked.txt"), "ours\n").unwrap();
        cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
        cli.run(&sub_dir, &["commit", "-qm", "sub ours"]).unwrap();
        cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
        cli.run(&parent.0, &["commit", "-qm", "bump ours"]).unwrap();

        let merge = cli
            .output_unchecked(&parent.0, &["merge", "remove-sub"], None)
            .unwrap();
        assert!(!merge.status.success(), "expected modify/delete conflict");

        let ctx = context(&parent);
        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
        assert!(!snap.changes.iter().any(|c| c.is_conflict()));
        assert!(!parent.0.join("vendor/lib").exists());
    }
}

#[test]
fn checkout_branch_attaches_submodule_to_matching_local_branch() {
    let parent = TestRepo::new(true);
    let sub_origin = TestRepo::new(true);
    let cli = GitCli::default();

    cli.run(
        &parent.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            sub_origin.0.to_str().unwrap(),
            "vendor/lib",
        ],
    )
    .unwrap();
    let sub_dir = parent.0.join("vendor/lib");
    cli.run(&sub_dir, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&sub_dir, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&sub_dir, &["config", "commit.gpgsign", "false"])
        .unwrap();
    cli.run(&parent.0, &["commit", "-qm", "add submodule"])
        .unwrap();

    // On parent branch `feature/sub`, advance submodule on its own `feature/sub`
    // branch AND also create an extra branch `other` at the same commit so
    // matching by parent branch name is tested.
    cli.run(&parent.0, &["switch", "-q", "-c", "feature/sub"])
        .unwrap();
    cli.run(&sub_dir, &["switch", "-q", "-c", "feature/sub"])
        .unwrap();
    std::fs::write(sub_dir.join("tracked.txt"), "feature sub\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(&sub_dir, &["commit", "-qm", "sub feature"])
        .unwrap();
    cli.run(&sub_dir, &["branch", "other"]).unwrap();
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "bump submodule"])
        .unwrap();

    // On parent branch `detached-sub`, point submodule at a commit with no local branch.
    cli.run(&parent.0, &["switch", "-q", "-c", "detached-sub"])
        .unwrap();
    cli.run(&sub_dir, &["checkout", "--quiet", "--detach"])
        .unwrap();
    std::fs::write(sub_dir.join("tracked.txt"), "detached sub\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(&sub_dir, &["commit", "-qm", "sub detached"])
        .unwrap();
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "bump detached"])
        .unwrap();

    let ctx = context(&parent);
    let sub_branch = || crate::load_snapshot(&sub_dir, &cli).unwrap().branch;

    // Switching parent to `main` must attach submodule to `main` (not detached HEAD).
    checkout_branch(&cli, &ctx, "main").unwrap();
    assert_eq!(sub_branch(), "main");

    // Switching parent to `feature/sub` must attach submodule to `feature/sub`
    // rather than `other` or detached HEAD.
    checkout_branch(&cli, &ctx, "feature/sub").unwrap();
    assert_eq!(sub_branch(), "feature/sub");

    // Switching parent to `detached-sub` (no local branch at that OID) leaves submodule detached.
    checkout_branch(&cli, &ctx, "detached-sub").unwrap();
    assert_eq!(sub_branch(), "HEAD");
}

#[cfg(unix)]
#[test]
fn detects_signal_termination_and_checks_lock_files_for_sequential_retry() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    let repo = TestRepo::new(true);
    let ctx = context(&repo);

    let sigsegv = CliError::Failed {
        program: "git merge".to_owned(),
        status: ExitStatus::from_raw(11),
        stderr: "terminated by signal 11".to_owned(),
    };
    let normal_exit = CliError::Failed {
        program: "git merge".to_owned(),
        status: ExitStatus::from_raw(1 << 8),
        stderr: "CONFLICT".to_owned(),
    };
    assert!(is_signal_termination(&sigsegv));
    assert!(!is_signal_termination(&normal_exit));
    assert!(can_retry_without_parallel_checkout(&ctx));

    std::fs::write(ctx.git_dir.join("MERGE_HEAD"), "deadbeef\n").unwrap();
    assert!(!can_retry_without_parallel_checkout(&ctx));
    std::fs::remove_file(ctx.git_dir.join("MERGE_HEAD")).unwrap();

    std::fs::write(ctx.git_dir.join("index.lock"), "").unwrap();
    assert!(!can_retry_without_parallel_checkout(&ctx));
    std::fs::remove_file(ctx.git_dir.join("index.lock")).unwrap();
}

#[test]
fn merge_ort_args_disables_commit_graph_when_submodules_present() {
    assert_eq!(
        merge_ort_args(false, &["merge", "--no-stat", "--", "main"]),
        vec!["merge", "--no-stat", "--", "main"]
    );
    assert_eq!(
        merge_ort_args(true, &["merge", "--no-stat", "--", "main"]),
        vec![
            "-c",
            "core.commitGraph=false",
            "merge",
            "--no-stat",
            "--",
            "main",
        ]
    );
}
