use std::path::Path;
use std::sync::Arc;

use githunk_core::{DiffRow, LineKind};
use githunk_plugin_review_api::{
    ReviewAuthorRef, ReviewComment, ReviewRecord, ReviewSource, ReviewTarget, ReviewVerdict,
};

use super::{
    MultiRepoReviewCandidate, branch_ref_for, extract_code_excerpt_from_full_patch,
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
fn extracts_excerpt_from_full_patch_outside_three_line_hunk() {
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

    assert_eq!(
        extract_code_excerpt_from_rows(&diff.rows, Some("modified"), Some(5), Some(8)),
        None
    );
    let excerpt = extract_code_excerpt_from_full_patch(
        &diff.full_patch,
        "src/demo.rs",
        Some("modified"),
        Some(5),
        Some(8),
    )
    .expect("excerpt from full patch");
    assert!(excerpt.contains("let line_3 = 3;"));
    assert!(excerpt.contains("let line_5 = 5;"));
    assert!(excerpt.contains("let line_8 = 8;"));
    assert!(excerpt.contains("let line_10 = 10;"));

    let removed = extract_code_excerpt_from_full_patch(
        &diff.full_patch,
        "src/demo.rs",
        Some("original"),
        Some(25),
        Some(25),
    )
    .expect("removed line excerpt");
    assert!(removed.contains("let line_25 = 25;"));

    let unchanged_orig = extract_code_excerpt_from_full_patch(
        &diff.full_patch,
        "src/demo.rs",
        Some("original"),
        Some(6),
        Some(7),
    )
    .expect("unchanged original line excerpt");
    assert!(unchanged_orig.contains("let line_6 = 6;"));
    assert!(unchanged_orig.contains("let line_7 = 7;"));

    assert_eq!(
        extract_code_excerpt_from_full_patch(
            &diff.full_patch,
            "src/other.rs",
            Some("modified"),
            Some(5),
            Some(8)
        ),
        None
    );

    let capped = extract_code_excerpt_from_full_patch(
        &diff.full_patch,
        "src/demo.rs",
        Some("modified"),
        Some(1),
        Some(30),
    )
    .expect("capped excerpt");
    assert_eq!(capped.lines().count(), 24);
}

#[test]
fn smart_default_verdict_distinguishes_empty_and_commented() {
    assert_eq!(smart_default_verdict(&[]), ReviewVerdict::Approved);
    let comment = ReviewComment {
        id: "1".into(),
        path: "a.rs".into(),
        side: None,
        start_line: Some(1),
        end_line: Some(1),
        code_excerpt: None,
        body: "fix".into(),
        target_author: None,
        resolved: false,
        created_at: 1,
    };
    assert_eq!(smart_default_verdict(&[comment]), ReviewVerdict::Commented);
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

#[gpui_kit::test]
fn save_review_retains_draft_clears_dirty_and_clear_draft_resets(
    cx: &mut gpui_kit::TestAppContext,
) {
    use githunk_plugin_api::{CloseGuardScope, PluginSettingsStore};
    use githunk_plugin_review_api::{
        MemoryAsyncReviewStore, ReviewAuthorRef, ReviewComment, ReviewDraft, ReviewRecord,
        ReviewSource, ReviewTarget, ReviewVerdict,
    };
    use gpui_kit::AppContext as _;
    use std::path::PathBuf;
    use std::rc::Rc;

    let store = Rc::new(MemoryAsyncReviewStore::default());
    let settings = Rc::new(PluginSettingsStore::new(Default::default()))
        .scoped(githunk_plugin_review_api::REVIEW_PLUGIN_ID);
    let ctrl = cx.new(|_| super::ReviewController::new(store, None, settings, None));
    let key = "repo-1:commit:abc".to_owned();
    let draft = ReviewDraft {
        key: key.clone(),
        repo_id: "repo-1".to_owned(),
        submodule_path: None,
        target: ReviewTarget::Commit {
            oid: "0123456789abcdef0123456789abcdef01234567".to_owned(),
        },
        comments: vec![ReviewComment {
            id: "c1".to_owned(),
            path: "src/lib.rs".to_owned(),
            side: Some("modified".to_owned()),
            start_line: Some(10),
            end_line: Some(10),
            code_excerpt: None,
            body: "Check error handling".to_owned(),
            target_author: None,
            resolved: false,
            created_at: 100,
        }],
        summary: "Mostly good".to_owned(),
        selected_reviewees: Vec::new(),
        verdict: Some(ReviewVerdict::Commented),
        updated_at: 100,
    };
    let record = ReviewRecord {
        id: "rev-1".to_owned(),
        source: ReviewSource::Local,
        repo_id: "repo-1".to_owned(),
        submodule_path: None,
        target: draft.target.clone(),
        reviewer: ReviewAuthorRef {
            name: "Me".to_owned(),
            email: "me@example.com".to_owned(),
        },
        reviewees: Vec::new(),
        verdict: ReviewVerdict::Commented,
        summary: draft.summary.clone(),
        comments: draft.comments.clone(),
        total_files: 1,
        covered_commits: 1,
        covered_insertions: 1,
        covered_deletions: 0,
        created_at: 100,
        updated_at: 100,
    };
    let scope = CloseGuardScope {
        closing_all: false,
        closing_tab_ids: Vec::new(),
        closing_active_tab: false,
        closing_repo_ids: vec!["repo-1".to_owned()],
        closing_bottom_panel_has_repo: None,
    };

    ctrl.update(cx, |c, _| {
        c.drafts.insert(key.clone(), draft);
        c.dirty_draft_keys.insert(key.clone());
    });
    assert_eq!(
        cx.update(|cx| ctrl.read(cx).check_close_guard(&scope, cx).len()),
        1
    );

    let win = cx.add_empty_window();
    win.update(|window, cx| {
        ctrl.update(cx, |c, cx| {
            c.finish_save_review(
                &key,
                &record,
                githunk_core::RepoOrigin::Local,
                PathBuf::from("/tmp/repo"),
                "repo",
                window,
                cx,
            );
        });
    });

    cx.read(|cx| {
        let c = ctrl.read(cx);
        assert!(
            c.drafts.contains_key(&key),
            "saved review should retain draft for immediate export"
        );
        assert!(
            !c.dirty_draft_keys.contains(&key),
            "saved review should clear dirty flag"
        );
        assert_eq!(
            c.saved_record_ids.get(&key),
            Some(&("rev-1".to_owned(), 100))
        );
        assert!(c.check_close_guard(&scope, cx).is_empty());
    });
}

#[gpui_kit::test]
fn finish_tab_state_is_isolated_per_window(cx: &mut gpui_kit::TestAppContext) {
    use githunk_plugin_api::PluginSettingsStore;
    use githunk_plugin_review_api::MemoryAsyncReviewStore;
    use gpui_kit::AppContext as _;
    use std::rc::Rc;

    let main_win = cx.add_empty_window();
    let main_win_id = main_win.update(|window, _| window.window_handle().window_id());
    let detached_win = cx.add_empty_window();
    let detached_win_id = detached_win.update(|window, _| window.window_handle().window_id());
    assert_ne!(main_win_id, detached_win_id);

    let store = Rc::new(MemoryAsyncReviewStore::default());
    let settings = Rc::new(PluginSettingsStore::new(Default::default()))
        .scoped(githunk_plugin_review_api::REVIEW_PLUGIN_ID);
    let ctrl = cx.new(|_| super::ReviewController::new(store, None, settings, None));

    cx.update(|cx| {
        ctrl.update(cx, |c, cx| {
            assert!(!c.is_finish_tab_open(main_win_id));
            assert!(!c.is_finish_tab_open(detached_win_id));

            c.set_finish_popover_open(detached_win_id, true, cx);
            assert!(c.is_finish_tab_open(detached_win_id));
            assert!(
                !c.is_finish_tab_open(main_win_id),
                "switching detached window to Finish tab must not switch main window"
            );

            c.set_finish_popover_open(main_win_id, true, cx);
            assert!(c.is_finish_tab_open(main_win_id));
            assert!(c.is_finish_tab_open(detached_win_id));

            c.set_finish_popover_open(detached_win_id, false, cx);
            assert!(!c.is_finish_tab_open(detached_win_id));
            assert!(
                c.is_finish_tab_open(main_win_id),
                "closing Finish tab in detached window must not close it in main window"
            );

            // Panel collapse and comment filter must also be isolated per window.
            assert!(!c.is_panel_collapsed_for_window(Some(main_win_id)));
            assert!(!c.is_panel_collapsed_for_window(Some(detached_win_id)));
            c.toggle_panel_collapsed_for_window(Some(detached_win_id), cx);
            assert!(c.is_panel_collapsed_for_window(Some(detached_win_id)));
            assert!(!c.is_panel_collapsed_for_window(Some(main_win_id)));

            c.set_comment_filter_for_window(
                Some(detached_win_id),
                crate::ReviewCommentFilter::Unresolved,
                cx,
            );
            assert_eq!(
                c.comment_filter_for_window(Some(detached_win_id)),
                crate::ReviewCommentFilter::Unresolved
            );
            assert_eq!(
                c.comment_filter_for_window(Some(main_win_id)),
                crate::ReviewCommentFilter::All
            );
        });
    });
}
