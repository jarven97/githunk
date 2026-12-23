use super::*;

#[test]
fn large_file_fingerprints_include_identity_size_and_mode() {
    fn source(size: u64, identity: u64, mode: u32) -> BlobSource {
        BlobSource::TooLarge {
            size,
            identity,
            mode,
            locator: None,
        }
    }

    let before = source(4096, 10, 0o100644);
    let after = source(4096, 20, 0o100644);
    let identical = sources_fingerprint(&before, &source(4096, 10, 0o100644));
    let changed_identity = sources_fingerprint(&before, &after);
    let changed_mode = sources_fingerprint(&before, &source(4096, 10, 0o100755));
    let changed_size = sources_fingerprint(&before, &source(8192, 10, 0o100644));
    assert_eq!(sources_fingerprint(&before, &before), identical);
    assert_ne!(changed_identity, identical);
    assert_ne!(changed_mode, identical);
    assert_ne!(changed_size, identical);
}

#[test]
fn extracts_image_and_markdown_metadata_in_diff_contents() {
    let png = diff_contents(Path::new("assets/logo.png"), b"oldpng", b"newpng").unwrap();
    let image = png.image.expect("image diff metadata");
    assert_eq!(image.before.as_ref().unwrap().format, DiffImageFormat::Png);
    assert_eq!(image.before.as_ref().unwrap().size_bytes, 6);
    assert_eq!(image.after.as_ref().unwrap().bytes.as_slice(), b"newpng");
    assert!(png.markdown_preview.is_none());

    let md = diff_contents(Path::new("README.md"), b"# Old", b"# New\n\nBody").unwrap();
    assert!(md.image.is_none());
    assert_eq!(
        md.markdown_before.as_deref().map(String::as_str),
        Some("# Old")
    );
    assert_eq!(
        md.markdown_preview.as_deref().map(String::as_str),
        Some("# New\n\nBody")
    );
}

#[test]
fn load_repo_file_content_handles_text_markdown_binary_missing_and_traversal() {
    let repo = TestRepo::new("repo-file-preview");
    std::fs::write(repo.path.join("README.md"), "# Title\n\nHello\n").unwrap();
    std::fs::write(repo.path.join("data.bin"), b"\x00\x01\x02\x03").unwrap();
    let context = repo.context();

    let txt = load_repo_file_content(&context, Path::new("tracked.txt")).unwrap();
    assert_eq!(
        txt.content,
        RepoFilePreviewContent::Text {
            text: Arc::new("one\ntwo\n".to_owned()),
            line_count: 2,
            is_markdown: false,
        }
    );

    let md = load_repo_file_content(&context, Path::new("README.md")).unwrap();
    assert_eq!(
        md.content,
        RepoFilePreviewContent::Text {
            text: Arc::new("# Title\n\nHello\n".to_owned()),
            line_count: 3,
            is_markdown: true,
        }
    );

    let bin = load_repo_file_content(&context, Path::new("data.bin")).unwrap();
    assert_eq!(
        bin.content,
        RepoFilePreviewContent::Binary { size_bytes: 4 }
    );

    let missing = load_repo_file_content(&context, Path::new("does-not-exist.txt")).unwrap();
    assert_eq!(missing.content, RepoFilePreviewContent::Missing);

    let escaped = load_repo_file_content(&context, Path::new("../outside.txt"));
    assert!(escaped.is_err(), "parent traversal must be rejected");
}

#[test]
fn load_submodule_conflict_diff_returns_submodule_diff_and_skips_text_conflicts() {
    let repo = TestRepo::new("submodule-conflict");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let module_dir = std::env::temp_dir().join(format!(
        "githunk-diff-submod-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir(&module_dir).unwrap();
    let cli = repo.cli.clone();
    cli.run(&module_dir, &["init", "-q", "-b", "main"]).unwrap();
    cli.run(&module_dir, &["config", "user.name", "GitHunk Tests"])
        .unwrap();
    cli.run(
        &module_dir,
        &["config", "user.email", "githunk@example.invalid"],
    )
    .unwrap();
    std::fs::write(module_dir.join("lib.txt"), "base\n").unwrap();
    cli.run(&module_dir, &["add", "."]).unwrap();
    cli.run(&module_dir, &["commit", "-qm", "base"]).unwrap();

    let module_str = module_dir.to_string_lossy().into_owned();
    repo.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        &module_str,
        "vendor/lib",
    ]);
    repo.git(&["commit", "-qm", "add submodule"]);

    let sub_work = repo.path.join("vendor/lib");
    let commit_in_sub = |content: &str, msg: &str| -> String {
        std::fs::write(sub_work.join("lib.txt"), content).unwrap();
        cli.run(&sub_work, &["add", "lib.txt"]).unwrap();
        cli.run(
            &sub_work,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "commit",
                "-qm",
                msg,
            ],
        )
        .unwrap();
        let out = cli.output(&sub_work, &["rev-parse", "HEAD"], None).unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };

    // Create diverging submodule + text commits on `side` and `main`.
    repo.git(&["checkout", "-qb", "side"]);
    let theirs_oid = commit_in_sub("theirs\n", "theirs sub");
    std::fs::write(repo.path.join("tracked.txt"), "theirs text\n").unwrap();
    repo.git(&["add", "vendor/lib", "tracked.txt"]);
    repo.git(&["commit", "-qm", "side commit"]);

    repo.git(&["checkout", "-q", "main"]);
    repo.git(&["submodule", "update", "--force"]);
    let ours_oid = commit_in_sub("ours\n", "ours sub");
    std::fs::write(repo.path.join("tracked.txt"), "ours text\n").unwrap();
    repo.git(&["add", "vendor/lib", "tracked.txt"]);
    repo.git(&["commit", "-qm", "main commit"]);

    let merge_result = cli.run(&repo.path, &["merge", "side"]);
    assert!(merge_result.is_err(), "merge should fail with conflicts");

    let context = repo.context();
    let sub_diff = load_submodule_conflict_diff(&context, Path::new("vendor/lib"))
        .expect("submodule conflict diff should not error")
        .expect("conflicted submodule should produce SubmoduleDiff");
    assert_eq!(
        sub_diff.submodule,
        Some(SubmoduleDiff {
            before_oid: Some(ours_oid),
            after_oid: Some(theirs_oid),
            dirty: false,
        })
    );

    let text_diff = load_submodule_conflict_diff(&context, Path::new("tracked.txt"))
        .expect("text conflict check should not error");
    assert!(
        text_diff.is_none(),
        "regular text conflict should return None from load_submodule_conflict_diff"
    );

    let _ = std::fs::remove_dir_all(&module_dir);
}

#[test]
fn pairs_staged_rename_with_modification_in_status_and_diff() {
    let repo = TestRepo::new("staged-rename-modify");
    let original = (1..=10).map(|i| format!("line {i}\n")).collect::<String>();
    std::fs::write(repo.path.join("original.txt"), &original).unwrap();
    repo.git(&["add", "original.txt"]);
    repo.git(&["commit", "-qm", "add original"]);

    repo.git(&["mv", "original.txt", "moved.txt"]);
    let modified = original.replace("line 5\n", "line 5 edited\n");
    std::fs::write(repo.path.join("moved.txt"), &modified).unwrap();
    repo.git(&["add", "moved.txt"]);

    let git_repo = gix::open(&repo.path).unwrap();
    let changes = crate::status::list_changes(&git_repo).unwrap();
    let moved = changes
        .iter()
        .find(|c| c.path == Path::new("moved.txt"))
        .expect("staged rename+modify must be paired under new path");
    assert_eq!(moved.old_path.as_deref(), Some(Path::new("original.txt")));
    assert_eq!(moved.staged, Some(ChangeKind::Modified));
    assert!(
        !changes.iter().any(|c| c.path == Path::new("original.txt")),
        "old path must not remain as a separate deleted entry"
    );

    let diff = load_staged_file_diff(&repo.context(), moved).unwrap();
    assert_eq!(diff.old_path, Some(PathBuf::from("original.txt")));
    assert_eq!(diff.added, 1);
    assert_eq!(diff.removed, 1);
    assert!(diff.patch.contains("-line 5"));
    assert!(diff.patch.contains("+line 5 edited"));
}

#[test]
fn reads_staged_and_unstaged_diffs_on_detached_head() {
    let repo = TestRepo::new("detached-head-diff");
    let head_oid = String::from_utf8(
        Command::new("git")
            .current_dir(&repo.path)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    repo.git(&["checkout", "--quiet", "--detach", head_oid.trim()]);

    // Stage one edit, then make another unstaged edit on detached HEAD.
    std::fs::write(repo.path.join("tracked.txt"), "staged on detached\n").unwrap();
    repo.git(&["add", "tracked.txt"]);
    std::fs::write(repo.path.join("tracked.txt"), "unstaged on detached\n").unwrap();

    let git_repo = gix::open(&repo.path).unwrap();
    let changes = crate::status::list_changes(&git_repo).unwrap();
    let tracked = changes
        .iter()
        .find(|c| c.path == Path::new("tracked.txt"))
        .expect("tracked.txt change on detached HEAD");
    assert_eq!(tracked.staged, Some(ChangeKind::Modified));
    assert_eq!(tracked.unstaged, Some(ChangeKind::Modified));

    let ctx = repo.context();
    let staged_diff = load_staged_file_diff(&ctx, tracked).unwrap();
    assert!(staged_diff.patch.contains("-one"));
    assert!(staged_diff.patch.contains("+staged on detached"));

    let unstaged_diff = load_file_diff(&ctx, tracked).unwrap();
    assert!(unstaged_diff.patch.contains("-staged on detached"));
    assert!(unstaged_diff.patch.contains("+unstaged on detached"));

    let preview = load_repo_file_content(&ctx, Path::new("tracked.txt")).unwrap();
    assert!(matches!(
        preview.content,
        RepoFilePreviewContent::Text { ref text, .. } if text.as_str() == "unstaged on detached\n"
    ));
}

#[test]
fn file_diff_is_equivalent_to_detects_identical_and_changed_diffs() {
    let first = diff_contents(Path::new("a.rs"), b"one\n", b"two\n").unwrap();
    let identical = diff_contents(Path::new("a.rs"), b"one\n", b"two\n").unwrap();
    let changed_content = diff_contents(Path::new("a.rs"), b"one\n", b"three\n").unwrap();
    let changed_path = diff_contents(Path::new("b.rs"), b"one\n", b"two\n").unwrap();

    assert!(first.is_equivalent_to(&identical));
    assert!(!first.is_equivalent_to(&changed_content));
    assert!(!first.is_equivalent_to(&changed_path));

    let mut with_conflict = first.clone();
    with_conflict.conflict_stages = Some(ConflictStages {
        base: Some(Arc::new("base".to_owned())),
        current: Some(Arc::new("ours".to_owned())),
        incoming: Some(Arc::new("theirs".to_owned())),
        working: Arc::new("working".to_owned()),
    });
    assert!(!first.is_equivalent_to(&with_conflict));
}
