use super::*;

#[test]
fn reject_unsafe_clone_flags_blocks_dangerous_options_and_allows_safe_ones() {
    for bad in [
        "-c",
        "-cfoo=bar",
        "-qc",
        "-qu",
        "--config",
        "--config=core.pager=sh",
        "--config-env",
        "--config-env=core.pager=CMD",
        "-u",
        "--upload-pack=sh",
        "--template=/tmp/t",
        "--exec=sh",
        "--separate-git-dir=/tmp/g",
        "--reference=/tmp/r",
        "--reference-if-able=/tmp/r",
    ] {
        let opts = githunk_core::CloneOptions {
            custom_flags: vec![bad.to_owned()],
            ..Default::default()
        };
        assert!(
            reject_unsafe_clone_flags(&opts).is_err(),
            "expected flag `{bad}` to be rejected"
        );
    }
    let safe = githunk_core::CloneOptions {
        custom_flags: vec![
            "-q".into(),
            "--depth=1".into(),
            "--single-branch".into(),
            "--filter=blob:none".into(),
        ],
        ..Default::default()
    };
    assert!(reject_unsafe_clone_flags(&safe).is_ok());
}

#[test]
fn adds_fetches_edits_and_removes_remotes() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = context(&repo);

    let bare_path = repo.0.with_file_name(format!(
        "{}-remote-ops.git",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    let second_bare = repo.0.with_file_name(format!(
        "{}-remote-ops-2.git",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &repo.0,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            bare_path.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(
        &repo.0,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            second_bare.to_str().unwrap(),
        ],
    )
    .unwrap();

    let bare_url = bare_path.to_str().unwrap();
    let second_url = second_bare.to_str().unwrap();

    assert!(add_remote(&cli, &context, "-bad", bare_url, None).is_err());
    assert!(add_remote(&cli, &context, "origin", "--upload-pack=bad", None).is_err());

    add_remote(&cli, &context, "origin", bare_url, Some(second_url)).unwrap();
    let snapshot = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert_eq!(snapshot.remotes.len(), 1);
    assert_eq!(snapshot.remotes[0].name, "origin");
    assert_eq!(snapshot.remotes[0].fetch_url, bare_url);
    assert_eq!(snapshot.remotes[0].push_url.as_deref(), Some(second_url));

    // Seed bare remote from repo so fetch has something to update.
    cli.run(&repo.0, &["push", bare_url, "main"]).unwrap();
    fetch_remote(&cli, &context, "origin").unwrap();
    let fetched = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert_eq!(
        fetched
            .remote_branches
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["origin/main"]
    );

    // Rename remote, update fetch URL, and clear push URL.
    edit_remote(&cli, &context, "origin", "upstream", second_url, None).unwrap();
    let edited = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert_eq!(edited.remotes.len(), 1);
    assert_eq!(edited.remotes[0].name, "upstream");
    assert_eq!(edited.remotes[0].fetch_url, second_url);
    assert_eq!(edited.remotes[0].push_url, None);
    assert_eq!(
        edited
            .remote_branches
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["upstream/main"]
    );

    remove_remote(&cli, &context, "upstream").unwrap();
    let removed = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(removed.remotes.is_empty());
    assert!(removed.remote_branches.is_empty());

    let _ = std::fs::remove_dir_all(&bare_path);
    let _ = std::fs::remove_dir_all(&second_bare);
}

#[test]
fn checkout_remote_branch_creates_tracking_local_or_switches_existing() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = context(&repo);

    let bare_path = repo.0.with_file_name(format!(
        "{}-checkout-remote.git",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &repo.0,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            bare_path.to_str().unwrap(),
        ],
    )
    .unwrap();
    let bare_url = bare_path.to_str().unwrap();
    cli.run(&repo.0, &["remote", "add", "origin", bare_url])
        .unwrap();
    cli.run(
        &repo.0,
        &["checkout", "-q", "-b", "feature/fix-dialog-tooltip"],
    )
    .unwrap();
    cli.run(
        &repo.0,
        &["push", "-q", "origin", "feature/fix-dialog-tooltip"],
    )
    .unwrap();
    cli.run(&repo.0, &["checkout", "-q", "main"]).unwrap();
    cli.run(&repo.0, &["branch", "-D", "feature/fix-dialog-tooltip"])
        .unwrap();
    fetch_remote(&cli, &context, "origin").unwrap();

    checkout_remote_branch(
        &cli,
        &context,
        "origin/feature/fix-dialog-tooltip",
        "feature/fix-dialog-tooltip",
        true,
    )
    .unwrap();
    let current = String::from_utf8_lossy(
        &cli.output(&repo.0, &["branch", "--show-current"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    assert_eq!(current, "feature/fix-dialog-tooltip");
    let snapshot = crate::load_snapshot(&repo.0, &cli).unwrap();
    assert!(snapshot.branch_upstreams.iter().any(|(b, u)| {
        b.as_ref() == "feature/fix-dialog-tooltip"
            && u.as_ref() == "origin/feature/fix-dialog-tooltip"
    }));

    checkout_remote_branch(&cli, &context, "origin/main", "main", false).unwrap();
    let current = String::from_utf8_lossy(
        &cli.output(&repo.0, &["branch", "--show-current"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    assert_eq!(current, "main");

    let _ = std::fs::remove_dir_all(&bare_path);
}

#[test]
fn discard_stash_ignore_and_delete_worktree_file_operations() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = context(&repo);

    std::fs::write(repo.0.join("tracked.txt"), "v1\n").unwrap();
    cli.run(&repo.0, &["add", "tracked.txt"]).unwrap();
    cli.run(&repo.0, &["commit", "-m", "initial"]).unwrap();

    // Modify tracked file and discard it.
    std::fs::write(repo.0.join("tracked.txt"), "v2\n").unwrap();
    discard_file_changes(&cli, &context, Path::new("tracked.txt"), false).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "v1\n"
    );

    // Untracked file: stash_file and delete_worktree_file.
    std::fs::create_dir_all(repo.0.join("src/nested")).unwrap();
    std::fs::write(repo.0.join("src/nested/tmp.ts"), "export {};\n").unwrap();
    stash_file(&cli, &context, Path::new("src/nested/tmp.ts")).unwrap();
    assert!(!repo.0.join("src/nested/tmp.ts").exists());

    // Ignore patterns helper and .gitignore append.
    let (exact, ext, dir) = ignore_patterns_for_path(Path::new("src/nested/tmp.ts"));
    assert_eq!(exact, "src/nested/tmp.ts");
    assert_eq!(ext.as_deref(), Some("*.ts"));
    assert_eq!(dir.as_deref(), Some("src/nested/"));
    ignore_pattern(&context, "*.ts").unwrap();
    ignore_pattern(&context, "*.ts").unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join(".gitignore")).unwrap(),
        "*.ts\n"
    );

    // Discard all changes.
    std::fs::write(repo.0.join("tracked.txt"), "dirty\n").unwrap();
    discard_all_changes(&cli, &context).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "v1\n"
    );
    assert!(!repo.0.join(".gitignore").exists());

    // Delete file directly.
    std::fs::write(repo.0.join("extra.txt"), "bye\n").unwrap();
    delete_worktree_file(&context, Path::new("extra.txt")).unwrap();
    assert!(!repo.0.join("extra.txt").exists());
}

#[test]
fn rejects_unsafe_paths_gitignore_injection_and_remote_helper_urls() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let context = context(&repo);

    let outside_file = repo.0.with_file_name(format!(
        "{}-outside.txt",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    std::fs::write(&outside_file, "keep me").unwrap();
    assert!(delete_worktree_file(&context, Path::new("../outside.txt")).is_err());
    assert!(delete_worktree_file(&context, &outside_file).is_err());
    assert!(delete_worktree_file(&context, Path::new(".git/config")).is_err());
    assert!(discard_file_changes(&cli, &context, Path::new("../outside.txt"), true).is_err());
    assert!(outside_file.exists());
    assert!(repo.0.join(".git/config").exists());

    assert!(ignore_pattern(&context, "*.log\n!*").is_err());
    assert!(ignore_pattern(&context, "*.log\r!*").is_err());
    assert!(ignore_pattern(&context, "*.log\0").is_err());

    assert!(add_remote(&cli, &context, "evil", "ext::sh -c touch /tmp/pwned%", None).is_err());
    assert!(add_remote(&cli, &context, "evil", "EXT::id", None).is_err());
    assert!(add_remote(&cli, &context, "evil", "fd::1,2", None).is_err());
    assert!(
        add_remote(
            &cli,
            &context,
            "evil",
            "https://example.com/repo.git\n",
            None
        )
        .is_err()
    );

    assert!(reset_commit(&cli, &context, "--hard", ResetMode::Soft).is_err());
    assert!(rename_branch(&cli, &context, "-D", "main").is_err());

    let _ = std::fs::remove_file(&outside_file);
}

#[cfg(unix)]
#[test]
fn rejects_gitignore_symlink_and_repo_preview_symlink_escape() {
    use std::os::unix::fs::symlink;

    let repo = TestRepo::new(true);
    let context = context(&repo);
    let outside = repo.0.with_file_name(format!(
        "{}-outside-secret.txt",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    std::fs::write(&outside, "secret").unwrap();

    symlink(&outside, repo.0.join(".gitignore")).unwrap();
    assert!(ignore_pattern(&context, "*.tmp").is_err());
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "secret");

    let outside_dir = repo.0.with_file_name(format!(
        "{}-outside-dir",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::write(outside_dir.join("leak.txt"), "top secret").unwrap();
    symlink(&outside_dir, repo.0.join("linked_dir")).unwrap();
    assert!(crate::load_repo_file_preview(&context, Path::new("linked_dir/leak.txt")).is_err());
    assert!(crate::load_repo_file_preview(&context, Path::new("../outside-secret.txt")).is_err());

    let _ = std::fs::remove_file(&outside);
    let _ = std::fs::remove_dir_all(&outside_dir);
}

#[test]
fn checkout_branch_and_commit_recurse_into_submodules() {
    let parent = TestRepo::new(true);
    let sub_origin = TestRepo::new(true);
    let cli = GitCli::default();

    // Add sub_origin as a submodule on main.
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
    cli.run(
        &parent.0.join("vendor/lib"),
        &["config", "core.autocrlf", "false"],
    )
    .unwrap();
    cli.run(
        &parent.0.join("vendor/lib"),
        &["config", "commit.gpgsign", "false"],
    )
    .unwrap();
    cli.run(&parent.0, &["commit", "-qm", "add submodule"])
        .unwrap();
    let main_commit = head(&parent, &cli);
    let sub_v1 = String::from_utf8(
        cli.output(&parent.0.join("vendor/lib"), &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    // Create a feature branch where the submodule advances to a second commit.
    cli.run(&parent.0, &["switch", "-c", "feature/sub"])
        .unwrap();
    std::fs::write(parent.0.join("vendor/lib/tracked.txt"), "v2\n").unwrap();
    cli.run(&parent.0.join("vendor/lib"), &["add", "tracked.txt"])
        .unwrap();
    cli.run(
        &parent.0.join("vendor/lib"),
        &[
            "-c",
            "user.name=GitHunk Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "sub v2",
        ],
    )
    .unwrap();
    let sub_v2 = String::from_utf8(
        cli.output(&parent.0.join("vendor/lib"), &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    assert_ne!(sub_v1, sub_v2);
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();
    cli.run(&parent.0, &["commit", "-qm", "bump submodule"])
        .unwrap();

    let ctx = context(&parent);
    let sub_head = || {
        String::from_utf8(
            cli.output(&parent.0.join("vendor/lib"), &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned()
    };

    // Switching back to main must also move the submodule back to sub_v1.
    checkout_branch(&cli, &ctx, "main").unwrap();
    assert_eq!(sub_head(), sub_v1);
    assert_eq!(
        std::fs::read_to_string(parent.0.join("vendor/lib/tracked.txt")).unwrap(),
        "original\n"
    );

    // Switching back to feature/sub must move the submodule to sub_v2.
    checkout_branch(&cli, &ctx, "feature/sub").unwrap();
    assert_eq!(sub_head(), sub_v2);
    assert_eq!(
        std::fs::read_to_string(parent.0.join("vendor/lib/tracked.txt")).unwrap(),
        "v2\n"
    );

    // Detaching at main_commit must also move the submodule to sub_v1.
    checkout_commit(&cli, &ctx, &main_commit).unwrap();
    assert_eq!(sub_head(), sub_v1);
}

#[test]
fn pull_updates_initialized_submodule_without_leaving_wip() {
    let cli = GitCli::default();
    let seed = TestRepo::new(true);
    let sub_seed = TestRepo::new(true);

    // Create a bare remote for the submodule so `git submodule update` can fetch new commits.
    let sub_bare = sub_seed.0.with_file_name(format!(
        "{}-sub.git",
        sub_seed.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &sub_seed.0,
        &[
            "clone",
            "--bare",
            sub_seed.0.to_str().unwrap(),
            sub_bare.to_str().unwrap(),
        ],
    )
    .unwrap();

    // Add the submodule to seed repo and push seed to a bare parent remote.
    cli.run(
        &seed.0,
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
    cli.run(&seed.0, &["commit", "-qm", "add submodule"])
        .unwrap();
    let parent_bare = add_bare_remote(&seed, "pull-sub-parent");
    cli.run(&seed.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();

    // Clone a local working copy with initialized submodule.
    let local_dir = seed.0.with_file_name(format!(
        "{}-local-copy",
        seed.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &seed.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "clone",
            "--recurse-submodules",
            parent_bare.to_str().unwrap(),
            local_dir.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(&local_dir, &["config", "protocol.file.allow", "always"])
        .unwrap();

    // Advance the submodule in seed, push submodule, bump gitlink in seed, and push parent.
    let sub_dir = seed.0.join("vendor/lib");
    std::fs::write(sub_dir.join("tracked.txt"), "v2 from remote\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(
        &sub_dir,
        &[
            "-c",
            "user.name=GitHunk Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "sub v2",
        ],
    )
    .unwrap();
    let sub_v2 = String::from_utf8(
        cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    cli.run(&sub_dir, &["push", "-q", "origin", "HEAD"])
        .unwrap();
    cli.run(&seed.0, &["add", "vendor/lib"]).unwrap();
    cli.run(
        &seed.0,
        &[
            "-c",
            "user.name=GitHunk Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "bump submodule",
        ],
    )
    .unwrap();
    cli.run(&seed.0, &["push", "-q", "origin", "main"]).unwrap();

    // Pull in local_dir: submodule must advance to sub_v2 and leave zero WIP changes.
    let local_ctx = RepoContext::open(&local_dir).unwrap();
    pull(&cli, &local_ctx).unwrap();

    let local_sub_head = String::from_utf8(
        cli.output(&local_dir.join("vendor/lib"), &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    assert_eq!(local_sub_head, sub_v2);

    let snap = crate::load_snapshot(&local_dir, &cli).unwrap();
    assert!(
        snap.changes.is_empty(),
        "pull must update initialized submodule so no WIP change remains: {:?}",
        snap.changes
    );

    let _ = std::fs::remove_dir_all(&sub_bare);
    let _ = std::fs::remove_dir_all(&parent_bare);
    let _ = std::fs::remove_dir_all(&local_dir);
}

#[test]
fn discard_submodule_changes_resets_dirty_files_and_pointer() {
    let parent = TestRepo::new(true);
    let sub_origin = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&parent);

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
    let expected_head = String::from_utf8(
        cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();

    // Dirty the submodule working tree, add an untracked file, and commit inside submodule so pointer moves.
    std::fs::write(sub_dir.join("tracked.txt"), "dirty\n").unwrap();
    cli.run(&sub_dir, &["add", "tracked.txt"]).unwrap();
    cli.run(
        &sub_dir,
        &[
            "-c",
            "user.name=GitHunk Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "advance sub",
        ],
    )
    .unwrap();
    std::fs::write(sub_dir.join("untracked.txt"), "temp\n").unwrap();
    cli.run(&parent.0, &["add", "vendor/lib"]).unwrap();

    discard_submodule_changes(&cli, &ctx, Path::new("vendor/lib")).unwrap();

    let restored_head = String::from_utf8(
        cli.output(&sub_dir, &["rev-parse", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    assert_eq!(restored_head, expected_head);
    assert!(!sub_dir.join("untracked.txt").exists());
    let snap = crate::load_snapshot(&parent.0, &cli).unwrap();
    assert!(
        snap.changes.is_empty(),
        "expected clean parent repo, got {:?}",
        snap.changes
    );
}

#[test]
fn reset_branch_to_remote_resets_both_other_and_current_local_branch() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);

    let bare_path = repo.0.with_file_name(format!(
        "{}-reset-remote.git",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    cli.run(
        &repo.0,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            bare_path.to_str().unwrap(),
        ],
    )
    .unwrap();
    cli.run(
        &repo.0,
        &["remote", "add", "origin", bare_path.to_str().unwrap()],
    )
    .unwrap();
    let initial = head(&repo, &cli);
    cli.run(&repo.0, &["push", "-q", "-u", "origin", "main"])
        .unwrap();

    // Advance local main so it diverges from origin/main.
    let local_ahead = append_commit(&repo, &cli, "local.txt", "local only\n");
    assert_ne!(initial, local_ahead);

    // Case 1: Reset currently checked-out local branch `main` to `origin/main`.
    reset_branch_to_remote(&cli, &ctx, "origin/main", "main").unwrap();
    assert_eq!(head(&repo, &cli), initial);
    assert!(!repo.0.join("local.txt").exists());

    // Case 2: Switch to a side branch, advance `main` again, then reset `main` from `side`.
    cli.run(&repo.0, &["switch", "-c", "side"]).unwrap();
    cli.run(&repo.0, &["branch", "-f", "main", &local_ahead])
        .unwrap();
    reset_branch_to_remote(&cli, &ctx, "origin/main", "main").unwrap();
    assert_eq!(head(&repo, &cli), initial);
    let current = String::from_utf8_lossy(
        &cli.output(&repo.0, &["branch", "--show-current"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    assert_eq!(current, "main");

    let _ = std::fs::remove_dir_all(&bare_path);
}

#[test]
fn stages_and_unstages_all_changes_with_and_without_head() {
    for with_head in [false, true] {
        let repo = TestRepo::new(with_head);
        let cli = GitCli::default();
        let ctx = context(&repo);
        std::fs::write(repo.0.join("a.txt"), "a\n").unwrap();
        std::fs::write(repo.0.join("b.txt"), "b\n").unwrap();

        stage_all_changes(&cli, &ctx).unwrap();
        let staged = staged_paths(&cli, &repo);
        assert!(staged.contains(&b"a.txt".to_vec()));
        assert!(staged.contains(&b"b.txt".to_vec()));

        unstage_all_changes(&cli, &ctx).unwrap();
        let diff_cached = cli
            .output(&repo.0, &["diff", "--cached", "--name-only"], None)
            .unwrap();
        assert!(diff_cached.stdout.is_empty());
    }
}

#[test]
fn stashes_applies_pops_and_drops_changes() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);

    std::fs::write(repo.0.join("tracked.txt"), "draft 1\n").unwrap();
    stash_push(&cli, &ctx, Some("first draft")).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "original\n"
    );

    stash_apply(&cli, &ctx, "stash@{0}").unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "draft 1\n"
    );

    discard_all_changes(&cli, &ctx).unwrap();
    stash_drop(&cli, &ctx, "stash@{0}").unwrap();
    let list = cli.output(&repo.0, &["stash", "list"], None).unwrap();
    assert!(list.stdout.is_empty());

    std::fs::write(repo.0.join("tracked.txt"), "draft 2\n").unwrap();
    stash_push(&cli, &ctx, None).unwrap();
    stash_pop(&cli, &ctx, None).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.0.join("tracked.txt")).unwrap(),
        "draft 2\n"
    );
}

#[test]
fn checks_out_and_deletes_tags_and_removes_worktrees() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let first = head(&repo, &cli);
    append_commit(&repo, &cli, "second.txt", "second\n");

    create_tag(&cli, &ctx, "v1.0", &first, None).unwrap();
    checkout_tag(&cli, &ctx, "v1.0").unwrap();
    assert_eq!(head(&repo, &cli), first);

    checkout_branch(&cli, &ctx, "main").unwrap();
    delete_tag(&cli, &ctx, "v1.0").unwrap();
    let tags = cli
        .output(&repo.0, &["tag", "--list", "v1.0"], None)
        .unwrap();
    assert!(tags.stdout.is_empty());

    let wt_path = repo.0.with_file_name(format!(
        "{}-rm-wt",
        repo.0.file_name().unwrap().to_string_lossy()
    ));
    add_worktree(&cli, &ctx, &wt_path, None, &first).unwrap();
    assert!(wt_path.exists());
    remove_worktree(&cli, &ctx, &wt_path).unwrap();
    assert!(!wt_path.exists());
}
