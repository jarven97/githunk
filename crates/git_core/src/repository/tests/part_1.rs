use super::*;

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
