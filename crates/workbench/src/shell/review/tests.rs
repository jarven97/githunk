use std::path::Path;
use std::sync::Arc;

use githunk_core::{DiffRow, LineKind};
use githunk_plugin_review_api::{
    ReviewAuthorRef, ReviewCategory, ReviewComment, ReviewRecord, ReviewSeverity, ReviewSource,
    ReviewTarget, ReviewVerdict,
};

use super::{
    MultiRepoReviewCandidate, branch_ref_for, extract_code_excerpt_from_diff_files,
    extract_code_excerpt_from_rows, extract_excerpts_async, finalize_multi_repo_review_candidates,
    format_review_repo_breadcrumb, smart_default_verdict, submodule_relative_path,
};

fn code_line(old_line: Option<u32>, new_line: Option<u32>, kind: LineKind, text: &str) -> DiffRow {
    DiffRow::CodeLine {
        old_line,
        new_line,
        kind,
        content: Arc::from(text),
        word_highlights: Default::default(),
    }
}

#[test]
fn resolves_local_before_remote_branch_refs() {
    let branches = vec!["main".to_string(), "origin/feat".to_string()];
    let remotes = vec!["origin/main".to_string(), "origin/feat".to_string()];
    assert_eq!(
        branch_ref_for(&branches, &remotes, "main").as_deref(),
        Some("refs/heads/main")
    );
    assert_eq!(
        branch_ref_for(&branches, &remotes, "origin/feat").as_deref(),
        Some("refs/heads/origin/feat")
    );
    assert_eq!(
        branch_ref_for(&["main".to_string()], &remotes, "origin/main").as_deref(),
        Some("refs/remotes/origin/main")
    );
    assert_eq!(branch_ref_for(&branches, &remotes, "missing"), None);
}

#[test]
fn extracts_diff_excerpt_with_context_and_prefixes() {
    let rows = vec![
        code_line(Some(10), Some(10), LineKind::Context, "fn pay() {"),
        code_line(Some(11), None, LineKind::Removed, "    charge();"),
        code_line(
            None,
            Some(11),
            LineKind::Added,
            "    charge_idempotent(key);",
        ),
        code_line(Some(12), Some(12), LineKind::Context, "}"),
    ];
    let excerpt =
        extract_code_excerpt_from_rows(&rows, Some("modified"), Some(11), Some(11)).unwrap();
    assert!(excerpt.contains("fn pay() {"));
    assert!(excerpt.contains("    charge();"));
    assert!(excerpt.contains("    charge_idempotent(key);"));
    assert!(!excerpt.starts_with('+'));
    assert!(!excerpt.starts_with('-'));
}

#[test]
fn extracts_excerpt_from_diff_files_outside_three_line_hunk() {
    use gpui_kit::component::diff::DiffFile;

    let before: String = (1..=30).map(|i| format!("let line_{i} = {i};\n")).collect();
    let after: String = (1..=30)
        .map(|i| {
            if i == 25 {
                "let line_25 = 250;\n".to_string()
            } else {
                format!("let line_{i} = {i};\n")
            }
        })
        .collect();
    let diff = githunk_core::diff_blobs(
        Path::new("src/demo.rs"),
        before.as_bytes(),
        after.as_bytes(),
    )
    .expect("diff blobs");
    let files = DiffFile::parse(&diff.full_patch).expect("parse full patch");

    // Lines 5..=8 are far outside the ±3-line hunk around line 25, so
    // `diff.rows` does not contain them, whereas the diff viewer's `DiffFile`
    // (`source_lines()`) has the full file.
    assert_eq!(
        extract_code_excerpt_from_rows(&diff.rows, Some("modified"), Some(5), Some(8)),
        None
    );
    let excerpt =
        extract_code_excerpt_from_diff_files(&files, "src/demo.rs", Some("modified"), Some(5), Some(8))
            .expect("excerpt from diff viewer source_lines");
    assert!(excerpt.contains("let line_3 = 3;"));
    assert!(excerpt.contains("let line_5 = 5;"));
    assert!(excerpt.contains("let line_8 = 8;"));
    assert!(excerpt.contains("let line_10 = 10;"));

    // Removed line on the original side and unchanged lines on the original side.
    let removed = extract_code_excerpt_from_diff_files(
        &files,
        "src/demo.rs",
        Some("original"),
        Some(25),
        Some(25),
    )
    .expect("removed line excerpt");
    assert!(removed.contains("let line_25 = 25;"));

    let unchanged_orig = extract_code_excerpt_from_diff_files(
        &files,
        "src/demo.rs",
        Some("original"),
        Some(6),
        Some(7),
    )
    .expect("unchanged original line excerpt");
    assert!(unchanged_orig.contains("let line_6 = 6;"));
    assert!(unchanged_orig.contains("let line_7 = 7;"));

    // Non-matching path returns None.
    assert_eq!(
        extract_code_excerpt_from_diff_files(&files, "src/other.rs", Some("modified"), Some(5), Some(8)),
        None
    );

    // Caps excerpt length at 24 lines.
    let capped = extract_code_excerpt_from_diff_files(
        &files,
        "src/demo.rs",
        Some("modified"),
        Some(1),
        Some(30),
    )
    .expect("capped excerpt");
    assert_eq!(capped.lines().count(), 24);
}

#[test]
fn smart_default_verdict_reflects_unresolved_blockers() {
    assert_eq!(smart_default_verdict(&[]), ReviewVerdict::Approved);
    let mut blocker = ReviewComment {
        id: "1".into(),
        path: "a.rs".into(),
        side: None,
        start_line: Some(1),
        end_line: Some(1),
        code_excerpt: None,
        extra_snippets: Vec::new(),
        severity: ReviewSeverity::Blocker,
        category: ReviewCategory::Bug,
        body: "fix".into(),
        target_author: None,
        resolved: false,
        created_at: 1,
    };
    assert_eq!(
        smart_default_verdict(&[blocker.clone()]),
        ReviewVerdict::ChangesRequested
    );
    blocker.resolved = true;
    assert_eq!(smart_default_verdict(&[blocker]), ReviewVerdict::Commented);
}

#[test]
fn formats_repo_and_submodule_breadcrumb() {
    assert_eq!(format_review_repo_breadcrumb("GitHunk", None), "GitHunk");
    assert_eq!(
        format_review_repo_breadcrumb("GitHunk", Some("")),
        "GitHunk"
    );
    assert_eq!(
        format_review_repo_breadcrumb("GitHunk", Some("vendor/lib")),
        "GitHunk / vendor/lib"
    );
}

#[test]
fn computes_submodule_relative_path_only_when_nested() {
    let root = Path::new("/tmp/nonexistent-root");
    let sub = Path::new("/tmp/nonexistent-root/vendor/lib");
    assert_eq!(submodule_relative_path(root, sub, false), None);
    assert_eq!(
        submodule_relative_path(root, sub, true).as_deref(),
        Some("vendor/lib")
    );
    assert_eq!(submodule_relative_path(root, root, true), None);
}

#[gpui_kit::test]
fn extract_excerpts_from_git_falls_back_cleanly_when_repo_missing(
    cx: &mut gpui_kit::TestAppContext,
) {
    let comment = ReviewComment {
        id: "c1".into(),
        path: "src/lib.rs".into(),
        side: Some("modified".into()),
        start_line: Some(1),
        end_line: Some(2),
        code_excerpt: None,
        extra_snippets: Vec::new(),
        severity: ReviewSeverity::Suggestion,
        category: ReviewCategory::General,
        body: "note".into(),
        target_author: None,
        resolved: false,
        created_at: 1,
    };
    let target = ReviewTarget::Commit {
        oid: "1111111111111111111111111111111111111111".into(),
    };
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_bg = slot.clone();
    cx.spawn(move |_| async move {
        let bundle = githunk_backend::RepoServiceBundle::noop();
        let excerpts = extract_excerpts_async(
            &bundle,
            Some(Path::new("/tmp/githunk-does-not-exist-repo")),
            &target,
            &[comment],
        )
        .await;
        *slot_bg.borrow_mut() = Some(excerpts);
    })
    .detach();
    cx.run_until_parked();
    assert!(
        slot.borrow()
            .as_ref()
            .expect("async excerpt task finished")
            .is_empty()
    );
}

fn test_candidate(
    id: &str,
    repo_id: &str,
    submodule_path: Option<&str>,
    target: ReviewTarget,
    display_name: &str,
    workspace_id: Option<&str>,
    updated_at: i64,
) -> MultiRepoReviewCandidate {
    MultiRepoReviewCandidate {
        record: ReviewRecord {
            id: id.into(),
            source: ReviewSource::Local,
            repo_id: repo_id.into(),
            submodule_path: submodule_path.map(str::to_owned),
            target,
            reviewer: ReviewAuthorRef {
                name: "Reviewer".into(),
                email: "r@example.com".into(),
            },
            reviewees: Vec::new(),
            verdict: ReviewVerdict::Commented,
            summary: String::new(),
            comments: Vec::new(),
            total_files: 0,
            covered_commits: 0,
            covered_insertions: 0,
            covered_deletions: 0,
            created_at: updated_at,
            updated_at,
        },
        excerpts: std::collections::HashMap::new(),
        display_name: display_name.into(),
        workspace_id: workspace_id.map(str::to_owned),
        workspace_name: workspace_id.map(|id| format!("WS-{id}")),
        selected: false,
    }
}

#[test]
fn multi_repo_draft_candidates_dedupe_sort_and_select_workspace() {
    let commit_a = ReviewTarget::Commit {
        oid: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
    };
    let commit_b = ReviewTarget::Commit {
        oid: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
    };
    let range_c = ReviewTarget::CommitRange {
        base_oid: "1111111111111111111111111111111111111111".into(),
        target_oid: "2222222222222222222222222222222222222222".into(),
        branch_name: Some("feat/x".into()),
    };

    let raw = vec![
        test_candidate(
            "draft-old",
            "repo-1",
            None,
            commit_a.clone(),
            "App",
            Some("ws1"),
            400,
        ),
        test_candidate(
            "draft-new",
            "repo-1",
            Some(""),
            commit_a,
            "App",
            Some("ws1"),
            500,
        ),
        test_candidate(
            "draft-sub",
            "repo-1",
            Some("libs/core"),
            commit_b.clone(),
            "App / libs/core",
            Some("ws1"),
            600,
        ),
        test_candidate(
            "draft-r2",
            "repo-2",
            None,
            range_c,
            "Backend",
            Some("ws1"),
            700,
        ),
        test_candidate(
            "draft-r3",
            "repo-3",
            None,
            commit_b,
            "Infra",
            Some("ws2"),
            300,
        ),
    ];

    let result = finalize_multi_repo_review_candidates(raw, Some("ws1"));
    let ids: Vec<&str> = result.iter().map(|c| c.record.id.as_str()).collect();
    assert_eq!(ids, vec!["draft-r2", "draft-sub", "draft-new", "draft-r3"]);
    let selected: Vec<bool> = result.iter().map(|c| c.selected).collect();
    assert_eq!(selected, vec![true, true, true, false]);
}

#[test]
fn multi_repo_draft_candidates_fallback_selects_all_when_no_preferred_match() {
    let target = ReviewTarget::Commit {
        oid: "cccccccccccccccccccccccccccccccccccccccc".into(),
    };

    let no_match = finalize_multi_repo_review_candidates(
        vec![
            test_candidate("d1", "repo-1", None, target.clone(), "A", Some("ws2"), 100),
            test_candidate("d2", "repo-2", None, target.clone(), "B", None, 200),
        ],
        Some("ws1"),
    );
    assert!(no_match.iter().all(|c| c.selected));

    let no_ws = finalize_multi_repo_review_candidates(
        vec![
            test_candidate("d1", "repo-1", None, target.clone(), "A", Some("ws1"), 100),
            test_candidate("d2", "repo-2", None, target, "B", Some("ws2"), 200),
        ],
        None,
    );
    assert!(no_ws.iter().all(|c| c.selected));
}

#[gpui_kit::test]
fn export_writes_directly_when_host_cannot_pick_local_paths(cx: &mut gpui_kit::TestAppContext) {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    struct RecordingWebLikeHost(Mutex<Vec<(PathBuf, Vec<u8>)>>);

    impl githunk_platform::AppHost for RecordingWebLikeHost {
        fn capabilities(&self) -> githunk_platform::HostCapabilities {
            githunk_platform::HostCapabilities::web()
        }

        fn write_exported_file(
            &self,
            path: &std::path::Path,
            contents: &[u8],
        ) -> Result<(), githunk_platform::PlatformError> {
            self.0
                .lock()
                .expect("lock exported files")
                .push((path.to_path_buf(), contents.to_vec()));
            Ok(())
        }
    }

    let host = Arc::new(RecordingWebLikeHost(Mutex::new(Vec::new())));
    let host_dyn: Arc<dyn githunk_platform::AppHost> = host.clone();
    cx.update(|cx| {
        super::export_markdown_bytes_to_downloads(
            "review-demo.md".to_owned(),
            b"# Review".to_vec(),
            host_dyn,
            cx,
        );
    });
    let recorded = host.0.lock().expect("lock exported files");
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].0, PathBuf::from("review-demo.md"));
    assert_eq!(recorded[0].1, b"# Review");
}
