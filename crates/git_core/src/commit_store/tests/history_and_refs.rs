use super::*;

#[test]
fn history_parser_packs_subjects_into_shared_arena_and_preserves_utf8() {
    let mut output = log_record('a', Some('c'), "修复 graph 中文标题 🚀", "HEAD -> main");
    output.push_str(&log_record('b', Some('a'), "", ""));
    output.push_str(&log_record('c', None, "feat: third commit", ""));
    let parsed = parse_in_chunks(&[output.as_bytes()]).expect("parse subjects");
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed[0].subject, "修复 graph 中文标题 🚀");
    assert_eq!(parsed[1].subject, "");
    assert_eq!(parsed[2].subject, "feat: third commit");
    assert_eq!(parsed[0].subject.arena_ptr(), parsed[2].subject.arena_ptr());
    assert_eq!(
        parsed[1].subject.arena_ptr(),
        CompactSubject::default().arena_ptr()
    );
    assert_eq!(parsed[1].subject.arena_capacity(), 0);
}

#[test]
fn compact_fields_roundtrip_and_free_when_emptied() {
    let inline = CompactTimestamp::from("2026-12-12T10:00:00+08:00");
    assert!(matches!(inline, CompactTimestamp::Inline { .. }));
    assert_eq!(inline.as_str(), "2026-12-12T10:00:00+08:00");
    assert_eq!(inline, "2026-12-12T10:00:00+08:00");

    let long_ts = "2026-12-12T10:00:00.123456789+08:00";
    let heap = CompactTimestamp::from(long_ts);
    assert!(matches!(heap, CompactTimestamp::Heap(_)));
    assert_eq!(heap.as_str(), long_ts);
    assert!(inline < heap);

    let empty_body = CompactBody::from("");
    assert_eq!(empty_body.as_str(), "");
    assert!(empty_body.is_empty());
    let non_empty_body = CompactBody::from("Line 1\nLine 2");
    assert_eq!(non_empty_body.as_str(), "Line 1\nLine 2");
    assert_eq!(non_empty_body, "Line 1\nLine 2");

    let mut refs = CommitRefs::from(Vec::new());
    assert!(refs.is_empty());
    assert!(refs.as_slice().is_empty());
    refs.push("main".to_owned());
    refs.insert(0, "HEAD -> feature".to_owned());
    assert_eq!(refs.as_slice(), ["HEAD -> feature", "main"]);
    refs.retain_mut(|r| {
        if let Some(stripped) = r.strip_prefix("HEAD -> ") {
            *r = stripped.to_owned();
        }
        r != "main"
    });
    assert_eq!(refs.as_slice(), ["feature"]);
    refs.retain(|_| false);
    assert!(refs.is_empty());
    assert!(refs.as_slice().is_empty());
}

#[test]
fn commit_info_stays_compact_with_single_parent_and_thin_author_arc() {
    assert_eq!(
        std::mem::size_of::<CompactAuthor>(),
        std::mem::size_of::<usize>(),
        "CompactAuthor must remain a single thin pointer"
    );
    assert!(
        std::mem::size_of::<CommitInfo>() <= 128,
        "CommitInfo grew beyond 128 bytes: {} bytes",
        std::mem::size_of::<CommitInfo>()
    );
}

#[test]
fn gix_history_decorates_annotated_tags_detached_head_and_iso8601_dates() {
    let (temp, context, cli) = initialized_repo("gix-decorations");
    cli.run_program(
        &temp.0,
        "env",
        &[
            "GIT_AUTHOR_DATE=2026-12-12T10:27:22+08:00",
            "GIT_COMMITTER_DATE=2026-12-12T10:27:22+08:00",
            "git",
            "commit",
            "--allow-empty",
            "-qm",
            "release title\n\nbody line that stays omitted",
        ],
    )
    .expect("create release commit");
    let release_oid = tip(&cli, &temp, "HEAD");
    cli.run(
        &temp.0,
        &["tag", "-a", "v1.0.0", "-m", "annotated release tag"],
    )
    .expect("create annotated tag");
    cli.run(&temp.0, &["tag", "lightweight"])
        .expect("create lightweight tag");

    let attached = load_history(&context, &cli).expect("load attached history");
    let release = attached
        .commits
        .iter()
        .find(|commit| commit.oid == release_oid)
        .expect("find release commit");
    assert_eq!(release.authored_at, "2026-12-12T10:27:22+08:00");
    assert_eq!(&*release.subject, "release title");
    assert!(release.body.is_empty());
    assert!(release.refs.iter().any(|r| r == "HEAD -> main"));
    assert!(!release.refs.iter().any(|r| r == "main"));
    assert!(release.refs.iter().any(|r| r == "tag: v1.0.0"));
    assert!(release.refs.iter().any(|r| r == "tag: lightweight"));

    // Fast first page skips remote-only commits and tags while keeping local HEAD.
    let fast_page = load_history_first_page_fast(
        &context,
        &cli,
        release_oid,
        HISTORY_FIRST_PAGE_SIZE,
        &HistoryVisibility::default(),
    )
    .expect("load fast first page");
    assert_eq!(fast_page.commits[0].oid, release_oid);
    assert!(
        fast_page.commits[0]
            .refs
            .iter()
            .any(|r| r == "HEAD -> main")
    );

    // Detached HEAD shows `HEAD` alongside the branch name.
    cli.run(&temp.0, &["checkout", "-q", "--detach", "HEAD"])
        .expect("detach HEAD");
    let detached = load_history(&context, &cli).expect("load detached history");
    let detached_release = detached
        .commits
        .iter()
        .find(|commit| commit.oid == release_oid)
        .expect("find detached release commit");
    assert!(detached_release.refs.iter().any(|r| r == "HEAD"));
    assert!(detached_release.refs.iter().any(|r| r == "main"));

    // Single-ref loader works on tags as well as branches.
    let tag_history = load_history_for(&context, &cli, Some("v1.0.0")).expect("load tag history");
    assert_eq!(tag_history.commits.len(), 2);
    assert_eq!(tag_history.commits[0].oid, release_oid);
}

#[test]
fn gix_history_handles_unborn_empty_repo() {
    let temp = TempRepo::new("gix-unborn");
    let cli = GitCli::default();
    cli.run(&temp.0, &["init", "-q", "-b", "main"])
        .expect("init empty repo");
    let context = RepoContext::open(&temp.0).expect("open empty repo");

    let history = load_history(&context, &cli).expect("unborn repo should not fail");
    assert!(history.head.is_none());
    assert!(history.commits.is_empty());
    assert!(!history.truncated);
}

#[test]
fn gix_history_skips_non_commit_refs_such_as_tree_and_blob_refs() {
    let (temp, context, cli) = initialized_repo("gix-non-commit-refs");
    let head_oid = tip(&cli, &temp, "HEAD");

    // Empty tree OID (`4b825dc642cb6eb9a060e54bf8d69288fbee4904`) referenced by a custom ref.
    let empty_tree_out = cli
        .output(
            &temp.0,
            &["hash-object", "-t", "tree", "-w", "--stdin"],
            None,
        )
        .expect("write empty tree");
    let empty_tree_hex = String::from_utf8_lossy(&empty_tree_out.stdout)
        .trim()
        .to_owned();
    cli.run(
        &temp.0,
        &["update-ref", "refs/meta/empty-tree", &empty_tree_hex],
    )
    .expect("create tree ref");
    cli.run(
        &temp.0,
        &["update-ref", "refs/tags/tree-tag", &empty_tree_hex],
    )
    .expect("create tree tag");

    // Blob object referenced by a custom ref.
    std::fs::write(temp.0.join("blob.txt"), "hello\n").expect("write blob file");
    let blob_out = cli
        .output(&temp.0, &["hash-object", "-w", "blob.txt"], None)
        .expect("hash blob");
    let blob_hex = String::from_utf8_lossy(&blob_out.stdout).trim().to_owned();
    cli.run(&temp.0, &["update-ref", "refs/meta/blob-ref", &blob_hex])
        .expect("create blob ref");

    let full = load_history(&context, &cli).expect("full history must skip non-commit refs");
    assert_eq!(full.head, Some(head_oid));
    assert_eq!(full.commits.len(), 1);
    assert_eq!(full.commits[0].oid, head_oid);

    let paged =
        load_history_page(&context, &cli, 50).expect("paged history must skip non-commit refs");
    assert_eq!(paged.commits.len(), 1);
    assert_eq!(paged.commits[0].oid, head_oid);
}
