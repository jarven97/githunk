use super::*;

#[test]
fn merge_branch_with_submodule_criss_cross_and_commit_graph_completes_without_signal() {
    let cli = GitCli::default();
    let sub_origin = TestRepo::new(true);
    let parent = TestRepo::new(true);
    cli.run(
        &parent.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--quiet",
            sub_origin.0.to_str().unwrap(),
            "vendor/sub",
        ],
    )
    .unwrap();
    let sub_work = parent.0.join("vendor/sub");
    cli.run(&sub_work, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&sub_work, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&sub_work, &["config", "commit.gpgsign", "false"])
        .unwrap();
    cli.run(&parent.0, &["commit", "-qm", "base with submodule"])
        .unwrap();

    // Diverge on independent files so criss-cross base merges succeed cleanly,
    // creating two distinct common ancestors plus commit-graph metadata.
    cli.run(&parent.0, &["switch", "-q", "-c", "branch-a"])
        .unwrap();
    std::fs::write(parent.0.join("a.txt"), "a1\n").unwrap();
    cli.run(&parent.0, &["add", "a.txt"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "a1"]).unwrap();
    let a1_oid = String::from_utf8(
        cli.output(&parent.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    cli.run(&parent.0, &["switch", "-q", "-c", "branch-b", "main"])
        .unwrap();
    std::fs::write(parent.0.join("b.txt"), "b1\n").unwrap();
    cli.run(&parent.0, &["add", "b.txt"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "b1"]).unwrap();
    let b1_oid = String::from_utf8(
        cli.output(&parent.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    cli.run(&parent.0, &["switch", "-q", "branch-a"]).unwrap();
    cli.run(&parent.0, &["merge", "--no-stat", "--no-edit", &b1_oid])
        .unwrap();
    std::fs::write(sub_work.join("tracked.txt"), "sub-a\n").unwrap();
    cli.run(&sub_work, &["commit", "-qam", "sub a"]).unwrap();
    cli.run(&parent.0, &["add", "vendor/sub"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "cross-a"]).unwrap();

    cli.run(&parent.0, &["switch", "-q", "branch-b"]).unwrap();
    cli.run(&parent.0, &["merge", "--no-stat", "--no-edit", &a1_oid])
        .unwrap();
    std::fs::write(sub_work.join("tracked.txt"), "sub-b\n").unwrap();
    cli.run(&sub_work, &["commit", "-qam", "sub b"]).unwrap();
    cli.run(&parent.0, &["add", "vendor/sub"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "cross-b"]).unwrap();

    cli.run(&parent.0, &["commit-graph", "write", "--reachable"])
        .unwrap();

    let ctx = context(&parent);
    let result = merge_branch(&cli, &ctx, "branch-a");
    if let Err(err) = result {
        assert!(
            !is_signal_termination(&err),
            "merge_branch must never terminate by signal: {err}"
        );
    }
    assert!(
        !ctx.git_dir.join("index.lock").exists(),
        "clean merge or conflict must not leave stale index.lock"
    );
}

fn setup_divergent_submodule_repo(cli: &GitCli) -> (TestRepo, TestRepo, String, String) {
    let parent = TestRepo::new(true);
    let sub_origin = TestRepo::new(true);
    cli.run(
        &parent.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--quiet",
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
    let rev_parse_head = |dir: &Path| -> String {
        String::from_utf8(
            cli.output(dir, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned()
    };
    let base_oid = rev_parse_head(&sub_dir);

    cli.run(&parent.0, &["switch", "-q", "-c", "theirs"])
        .unwrap();
    cli.run(&sub_dir, &["checkout", "--detach", &base_oid])
        .unwrap();
    std::fs::write(sub_dir.join("tracked.txt"), "theirs\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(&sub_dir, &["commit", "-qm", "sub theirs"]).unwrap();
    let theirs_oid = rev_parse_head(&sub_dir);
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "bump theirs"])
        .unwrap();

    cli.run(&parent.0, &["switch", "-q", "main"]).unwrap();
    cli.run(&sub_dir, &["switch", "-q", "-c", "feature/sub", &base_oid])
        .unwrap();
    std::fs::write(sub_dir.join("tracked.txt"), "ours\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(&sub_dir, &["commit", "-qm", "sub ours"]).unwrap();
    let ours_oid = rev_parse_head(&sub_dir);
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "bump ours"]).unwrap();

    (parent, sub_origin, ours_oid, theirs_oid)
}

fn submodule_head_branch(cli: &GitCli, sub_dir: &Path) -> Option<String> {
    let out = cli
        .output_unchecked(sub_dir, &["symbolic-ref", "--short", "HEAD"], None)
        .unwrap();
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        None
    }
}

fn submodule_head_oid(cli: &GitCli, sub_dir: &Path) -> String {
    String::from_utf8(
        cli.output(sub_dir, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned()
}

#[test]
fn merge_branch_submodule_conflict_error_includes_stdout_and_stderr() {
    let cli = GitCli::default();
    let (parent, _sub, _ours_oid, _theirs_oid) = setup_divergent_submodule_repo(&cli);
    let ctx = context(&parent);

    let err = merge_branch(&cli, &ctx, "theirs").unwrap_err();
    match err {
        CliError::Failed { stderr, .. } => {
            assert!(
                stderr.contains("CONFLICT (submodule)")
                    || stderr.contains("Automatic merge failed"),
                "expected stdout conflict summary to be preserved, got: {stderr}"
            );
            assert!(
                stderr.contains("hint:"),
                "expected stderr submodule merge hint to be preserved alongside stdout, got: {stderr}"
            );
        }
        other => panic!("expected CliError::Failed, got {other:?}"),
    }
}

#[test]
fn resolve_submodule_conflict_preserves_and_reattaches_submodule_branches() {
    let cli = GitCli::default();

    // 1. Submodule already on `feature/sub` at `ours_oid`: Current must keep it attached.
    {
        let (parent, _sub, ours_oid, _theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("feature/sub")
        );
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Current,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), ours_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("feature/sub")
        );
    }

    // 2. Submodule detached at `ours_oid`: Current re-attaches it to `feature/sub`.
    {
        let (parent, _sub, ours_oid, _theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&sub_dir, &["checkout", "--detach", &ours_oid])
            .unwrap();
        assert_eq!(submodule_head_branch(&cli, &sub_dir), None);
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Current,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), ours_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("feature/sub")
        );
    }

    // 3. Incoming commit has local branch `theirs-sub`: Incoming attaches directly onto it.
    {
        let (parent, _sub, _ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&sub_dir, &["branch", "theirs-sub", &theirs_oid])
            .unwrap();
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("theirs-sub")
        );
    }

    // 4. Multiple local branches point to `theirs_oid`: Incoming attaches to `master` instead of detaching.
    {
        let (parent, _sub, _ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&sub_dir, &["branch", "master", &theirs_oid])
            .unwrap();
        cli.run(&sub_dir, &["branch", "release", &theirs_oid])
            .unwrap();
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("master")
        );
    }

    // 5. Only remote-tracking `origin/incoming-sub` points to `theirs_oid`: Incoming creates & attaches local tracking branch.
    {
        let (parent, _sub, _ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(
            &sub_dir,
            &[
                "update-ref",
                "refs/remotes/origin/incoming-sub",
                &theirs_oid,
            ],
        )
        .unwrap();
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("incoming-sub")
        );
    }

    // 6. Remote-tracking `origin/main` is at `theirs_oid` while local `main` is behind (ancestor): Incoming fast-forwards `main`.
    {
        let (parent, _sub, _ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        // In setup_divergent_submodule_repo, `main` is still at `base_oid` (ancestor of `theirs_oid`).
        cli.run(
            &sub_dir,
            &["update-ref", "refs/remotes/origin/main", &theirs_oid],
        )
        .unwrap();
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("main")
        );
    }
}

#[test]
fn abort_merge_reattaches_submodule_branch_and_restores_incoming_resolution() {
    let cli = GitCli::default();

    // A. Detached at `ours_oid` with `submodule.recurse=true`: aborting re-attaches `feature/sub`.
    {
        let (parent, _sub, ours_oid, _theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        cli.run(&parent.0, &["config", "submodule.recurse", "true"])
            .unwrap();
        cli.run(&sub_dir, &["checkout", "--detach", &ours_oid])
            .unwrap();
        assert_eq!(submodule_head_branch(&cli, &sub_dir), None);

        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        abort_merge(&cli, &ctx).unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), ours_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("feature/sub")
        );
    }

    // B. Resolved via Incoming (detached `theirs_oid`, clean), then aborted: moves back to `ours_oid` on `feature/sub`.
    {
        let (parent, _sub, ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(submodule_head_branch(&cli, &sub_dir), None);

        abort_merge(&cli, &ctx).unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), ours_oid);
        assert_eq!(
            submodule_head_branch(&cli, &sub_dir).as_deref(),
            Some("feature/sub")
        );
        let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
        assert!(
            snap.changes.is_empty(),
            "expected clean superproject after abort_merge, got: {:?}",
            snap.changes
        );
    }

    // C. Safety: detached at `theirs_oid` with dirty tracked worktree edit: abort_merge must not overwrite it.
    {
        let (parent, _sub, _ours_oid, theirs_oid) = setup_divergent_submodule_repo(&cli);
        let sub_dir = parent.0.join("vendor/lib");
        let ctx = context(&parent);
        let merge = cli
            .output_unchecked(&parent.0, &["merge", "theirs"], None)
            .unwrap();
        assert!(!merge.status.success());

        resolve_submodule_conflict(
            &cli,
            &ctx,
            Path::new("vendor/lib"),
            SubmoduleConflictResolution::Incoming,
        )
        .unwrap();
        std::fs::write(sub_dir.join("tracked.txt"), "uncommitted local work\n").unwrap();

        abort_merge(&cli, &ctx).unwrap();
        assert_eq!(submodule_head_oid(&cli, &sub_dir), theirs_oid);
        assert_eq!(
            std::fs::read_to_string(sub_dir.join("tracked.txt")).unwrap(),
            "uncommitted local work\n"
        );
    }
}

#[test]
fn gix_resolve_head_and_ref_hex_matches_cli() {
    let dir = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&dir);

    let cli_head = String::from_utf8_lossy(
        &cli.output(&dir.0, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    assert_eq!(resolve_head_hex(&ctx).as_deref(), Some(cli_head.as_str()));

    let branch = String::from_utf8_lossy(
        &cli.output(&dir.0, &["symbolic-ref", "--short", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    let ref_name = format!("refs/heads/{branch}");
    assert_eq!(
        resolve_ref_hex(&ctx, &ref_name).as_deref(),
        Some(cli_head.as_str())
    );
    assert_eq!(resolve_ref_hex(&ctx, "refs/heads/does-not-exist"), None);
}

#[test]
fn gix_tag_annotation_reads_annotated_and_skips_lightweight() {
    let dir = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&dir);

    let head = resolve_head_hex(&ctx).unwrap();
    create_tag(
        &cli,
        &ctx,
        "v1.0-annotated",
        &head,
        Some("Release 1.0\n\nNotes"),
    )
    .unwrap();
    create_tag(&cli, &ctx, "v1.0-lightweight", &head, None).unwrap();

    assert_eq!(
        tag_annotation(&cli, &ctx, "v1.0-annotated").unwrap(),
        Some("Release 1.0\n\nNotes".to_owned())
    );
    assert_eq!(
        tag_annotation(&cli, &ctx, "v1.0-lightweight").unwrap(),
        None
    );
    assert_eq!(tag_annotation(&cli, &ctx, "v1.0-missing").unwrap(), None);
}

#[test]
fn gix_load_commit_template_reads_configured_file_and_strips_comments() {
    let dir = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&dir);

    assert_eq!(load_commit_template(&cli, &ctx).unwrap(), None);

    let template_path = dir.0.join(".gitmessage");
    std::fs::write(
        &template_path,
        "# Comment line\nfeat: \n\n# Another comment\nRefs: #123\n",
    )
    .unwrap();
    cli.run(
        &dir.0,
        &["config", "commit.template", template_path.to_str().unwrap()],
    )
    .unwrap();

    assert_eq!(
        load_commit_template(&cli, &ctx).unwrap(),
        Some("feat: \n\nRefs: #123".to_owned())
    );
}

#[test]
fn pull_with_mode_fetches_only_current_upstream_branch_and_supports_renamed_upstream() {
    let cli = GitCli::default();
    let bare = TestRepo::new(false);
    std::fs::remove_dir_all(&bare.0).unwrap();
    std::fs::create_dir_all(&bare.0).unwrap();
    cli.run(&bare.0, &["init", "--bare", "-q", "-b", "main"])
        .unwrap();

    // Seed upstream repo with `main`, `other`, and `remote-feat`.
    let seed = TestRepo::new(true);
    let default_branch = String::from_utf8_lossy(
        &cli.output(&seed.0, &["symbolic-ref", "--short", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    cli.run(
        &seed.0,
        &["remote", "add", "origin", bare.0.to_str().unwrap()],
    )
    .unwrap();
    cli.run(&seed.0, &["push", "-u", "origin", &default_branch])
        .unwrap();
    cli.run(&seed.0, &["checkout", "-b", "other"]).unwrap();
    std::fs::write(seed.0.join("other.txt"), "other-1\n").unwrap();
    cli.run(&seed.0, &["add", "other.txt"]).unwrap();
    cli.run(&seed.0, &["commit", "-qm", "other 1"]).unwrap();
    cli.run(&seed.0, &["push", "-u", "origin", "other"])
        .unwrap();

    cli.run(&seed.0, &["checkout", "-b", "remote-feat", &default_branch])
        .unwrap();
    std::fs::write(seed.0.join("feat.txt"), "feat-1\n").unwrap();
    cli.run(&seed.0, &["add", "feat.txt"]).unwrap();
    cli.run(&seed.0, &["commit", "-qm", "feat 1"]).unwrap();
    cli.run(&seed.0, &["push", "-u", "origin", "remote-feat"])
        .unwrap();

    // Clone into local working repo.
    let local = TestRepo::new(false);
    let _ = std::fs::remove_dir_all(&local.0);
    cli.run(
        local.0.parent().unwrap(),
        &[
            "clone",
            "-q",
            "-b",
            &default_branch,
            bare.0.to_str().unwrap(),
            local.0.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(&local.0, &["config", "user.name", "Test"]).unwrap();
    cli.run(&local.0, &["config", "user.email", "test@example.com"])
        .unwrap();
    let local_ctx = context(&local);

    let other_ref = "refs/remotes/origin/other";
    let initial_other_oid = resolve_ref_hex(&local_ctx, other_ref).unwrap();

    // Advance BOTH `default_branch` and `other` on remote.
    cli.run(&seed.0, &["checkout", &default_branch]).unwrap();
    std::fs::write(seed.0.join("main.txt"), "main-2\n").unwrap();
    cli.run(&seed.0, &["add", "main.txt"]).unwrap();
    cli.run(&seed.0, &["commit", "-qm", "main 2"]).unwrap();
    cli.run(&seed.0, &["push", "origin", &default_branch])
        .unwrap();
    let expected_main_oid = resolve_head_hex(&context(&seed)).unwrap();

    cli.run(&seed.0, &["checkout", "other"]).unwrap();
    std::fs::write(seed.0.join("other.txt"), "other-2\n").unwrap();
    cli.run(&seed.0, &["add", "other.txt"]).unwrap();
    cli.run(&seed.0, &["commit", "-qm", "other 2"]).unwrap();
    cli.run(&seed.0, &["push", "origin", "other"]).unwrap();
    let remote_other_oid = resolve_head_hex(&context(&seed)).unwrap();
    assert_ne!(initial_other_oid, remote_other_oid);

    // Pull on default_branch: must update local + origin/<default_branch>, NOT origin/other.
    pull_with_mode(&cli, &local_ctx, PullMode::FastForwardIfPossible).unwrap();
    assert_eq!(
        resolve_head_hex(&local_ctx).as_deref(),
        Some(expected_main_oid.as_str())
    );
    assert_eq!(
        resolve_ref_hex(&local_ctx, &format!("refs/remotes/origin/{default_branch}")).as_deref(),
        Some(expected_main_oid.as_str())
    );
    assert_eq!(
        resolve_ref_hex(&local_ctx, other_ref).as_deref(),
        Some(initial_other_oid.as_str()),
        "pull on current branch must not fetch unrelated remote branches"
    );

    // Renamed upstream: local `local-feat` tracks `origin/remote-feat`.
    cli.run(
        &local.0,
        &[
            "checkout",
            "-b",
            "local-feat",
            "--track",
            "origin/remote-feat",
        ],
    )
    .unwrap();
    cli.run(&seed.0, &["checkout", "remote-feat"]).unwrap();
    std::fs::write(seed.0.join("feat.txt"), "feat-2\n").unwrap();
    cli.run(&seed.0, &["add", "feat.txt"]).unwrap();
    cli.run(&seed.0, &["commit", "-qm", "feat 2"]).unwrap();
    cli.run(&seed.0, &["push", "origin", "remote-feat"])
        .unwrap();
    let expected_feat_oid = resolve_head_hex(&context(&seed)).unwrap();

    pull_with_mode(&cli, &local_ctx, PullMode::FastForwardOnly).unwrap();
    assert_eq!(
        resolve_head_hex(&local_ctx).as_deref(),
        Some(expected_feat_oid.as_str())
    );
    assert_eq!(
        resolve_ref_hex(&local_ctx, "refs/remotes/origin/remote-feat").as_deref(),
        Some(expected_feat_oid.as_str())
    );
    assert_eq!(
        resolve_ref_hex(&local_ctx, other_ref).as_deref(),
        Some(initial_other_oid.as_str()),
        "renamed-upstream pull must still skip unrelated remote branches"
    );
}

#[test]
fn directory_stage_unstage_and_partial_stash_scope_to_target_directory() {
    let dir = TestRepo::new(false);
    let cli = GitCli::default();
    let stdout_str = |args: &[&str]| -> String {
        let out = cli.output(&dir.0, args, None).unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    // Unborn HEAD: stage & unstage directory via `git rm --cached -r`
    std::fs::create_dir_all(dir.0.join("src/sub")).unwrap();
    std::fs::create_dir_all(dir.0.join("docs")).unwrap();
    std::fs::write(dir.0.join("src/a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(dir.0.join("src/sub/b.rs"), "fn b() {}\n").unwrap();
    std::fs::write(dir.0.join("docs/readme.md"), "# hi\n").unwrap();

    let ctx = context(&dir);
    stage_directory(&cli, &ctx, Path::new("src")).unwrap();
    stage_directory(&cli, &ctx, Path::new("docs")).unwrap();
    let staged_out = stdout_str(&["diff", "--cached", "--name-only"]);
    assert!(staged_out.contains("src/a.rs"));
    assert!(staged_out.contains("src/sub/b.rs"));
    assert!(staged_out.contains("docs/readme.md"));

    unstage_directory(&cli, &ctx, Path::new("src")).unwrap();
    let staged_after_unborn = stdout_str(&["diff", "--cached", "--name-only"]);
    assert!(!staged_after_unborn.contains("src/"));
    assert!(staged_after_unborn.contains("docs/readme.md"));

    // Create initial commit, then test normal HEAD stage/unstage/stash_directory
    stage_directory(&cli, &ctx, Path::new("src")).unwrap();
    cli.run(&dir.0, &["commit", "-qm", "initial"]).unwrap();

    std::fs::write(dir.0.join("src/a.rs"), "fn a() { 1 }\n").unwrap();
    std::fs::write(dir.0.join("src/new.rs"), "fn n() {}\n").unwrap();
    std::fs::write(dir.0.join("docs/readme.md"), "# updated\n").unwrap();

    stage_directory(&cli, &ctx, Path::new("src")).unwrap();
    let staged_with_head = stdout_str(&["diff", "--cached", "--name-only"]);
    assert!(staged_with_head.contains("src/a.rs"));
    assert!(staged_with_head.contains("src/new.rs"));
    assert!(!staged_with_head.contains("docs/readme.md"));

    unstage_directory(&cli, &ctx, Path::new("src")).unwrap();
    let staged_cleared = stdout_str(&["diff", "--cached", "--name-only"]);
    assert!(staged_cleared.trim().is_empty());

    // Partial stash only `src` (including untracked `src/new.rs`), leaving `docs/readme.md` dirty
    stash_directory(&cli, &ctx, Path::new("src"), Some("stash src only"), true).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.0.join("src/a.rs")).unwrap(),
        "fn a() {}\n"
    );
    assert!(!dir.0.join("src/new.rs").exists());
    assert_eq!(
        std::fs::read_to_string(dir.0.join("docs/readme.md")).unwrap(),
        "# updated\n"
    );
    let stash_list = stdout_str(&["stash", "list"]);
    assert!(stash_list.contains("stash src only"));
}

#[test]
fn submodule_helpers_ignore_gitmodules_path_traversal_outside_work_dir() {
    let cli = GitCli::default();
    let root = TestRepo::new(false);
    let parent_dir = root.0.join("parent");
    let outside_dir = root.0.join("outside-repo");
    std::fs::create_dir_all(&parent_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    cli.run(&outside_dir, &["init", "-b", "main"]).unwrap();
    cli.run(&outside_dir, &["config", "user.name", "Test"])
        .unwrap();
    cli.run(&outside_dir, &["config", "user.email", "test@example.com"])
        .unwrap();
    std::fs::write(outside_dir.join("file.txt"), "outside\n").unwrap();
    cli.run(&outside_dir, &["add", "file.txt"]).unwrap();
    cli.run(&outside_dir, &["commit", "-qm", "outside init"])
        .unwrap();
    let outside_oid = submodule_head_oid(&cli, &outside_dir);
    cli.run(&outside_dir, &["checkout", "--detach", &outside_oid])
        .unwrap();

    cli.run(&parent_dir, &["init", "-b", "main"]).unwrap();
    std::fs::write(
        parent_dir.join(".gitmodules"),
        "[submodule \"evil\"]\n\tpath = ../outside-repo\n\turl = https://example.invalid/evil.git\n",
    )
    .unwrap();

    let ctx = RepoContext::open(&parent_dir).unwrap();
    assert!(snapshot_submodule_branches(&ctx).is_empty());

    let mut prev = std::collections::HashMap::new();
    prev.insert("../outside-repo".to_owned(), "main".to_owned());
    attach_submodules_to_branches_with_previous(&cli, &ctx, Some("main"), &prev);
    assert_eq!(
        submodule_head_branch(&cli, &outside_dir),
        None,
        "attach_submodules_to_branches_with_previous must ignore traversing .gitmodules paths"
    );

    sync_auto_merged_submodules_during_merge(&cli, &ctx);
    assert_eq!(submodule_head_oid(&cli, &outside_dir), outside_oid);
}
