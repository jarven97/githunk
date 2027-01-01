use std::path::PathBuf;
use std::sync::Arc;

use githunk_core::{ChangeKind, FileChange};
use githunk_diff::{DiffMode, parse_unified_patch};
use githunk_file_tree::FileTreeView;
use githunk_ui::settings::DiffInlineMode;
use gpui_kit::{Bounds, WeakEntity, point, px, size};

use super::model::{
    CompareLanguage, DetachedDiffState, DetachedRepoContext, DetachedRepoFileEntry,
    DetachedRepoFileKind, DetachedRepoSnapshot, ScratchSession, ScratchViewState,
};
use super::{DetachedRepoDiffWindowView, ScratchCompareWindowView, resolve_detached_window_bounds};
use crate::shell::AppShell;

#[test]
fn scratch_session_auto_detects_json_and_filename() {
    let mut s = ScratchSession::new(1, "Compare 1".into(), "Original".into(), "Modified".into());
    assert!(!s.effective_is_json());
    assert_eq!(s.effective_filename(), "compare.txt");

    s.left_text = r#"{"b": 1, "a": 2}"#.into();
    assert!(s.effective_is_json());
    assert_eq!(s.effective_filename(), "compare.json");

    s.language = CompareLanguage::Rust;
    assert_eq!(s.effective_filename(), "compare.rs");
    assert_eq!(s.effective_syntax_lang(), "rust");
}

#[test]
fn detached_window_bounds_scales_to_display_and_cascades_safely() {
    let display = Bounds::new(point(px(0.0), px(0.0)), size(px(1920.0), px(1080.0)));
    let b0 = resolve_detached_window_bounds(Some(display), 0);
    let b1 = resolve_detached_window_bounds(Some(display), 1);

    assert!(f32::from(b0.size.width) >= 1360.0 && f32::from(b0.size.width) <= 1760.0);
    assert!(f32::from(b0.size.height) >= 860.0 && f32::from(b0.size.height) <= 1120.0);
    assert_eq!(f32::from(b1.origin.x) - f32::from(b0.origin.x), 28.0);
    assert_eq!(f32::from(b1.origin.y) - f32::from(b0.origin.y), 28.0);

    // Small display clamps cleanly inside visible bounds
    let small = Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(720.0)));
    let bs = resolve_detached_window_bounds(Some(small), 5);
    assert!(f32::from(bs.size.width) <= 1280.0);
    assert!(f32::from(bs.size.height) <= 720.0);
    assert!(f32::from(bs.origin.x) + f32::from(bs.size.width) <= 1280.0);
    assert!(f32::from(bs.origin.y) + f32::from(bs.size.height) <= 720.0);
}

#[test]
fn repo_snapshot_identifies_json_candidates() {
    let make = |path: &str| DetachedRepoSnapshot {
        tab_id: 1,
        repo_name: "demo".into(),
        worktree: PathBuf::from("/tmp/demo"),
        context: DetachedRepoContext::WorkingTree,
        target: None,
        path: Some(PathBuf::from(path)),
        old_path: None,
        is_working_tree: true,
        has_change: true,
        change_is_staged: false,
        added: 1,
        removed: 1,
        patch: Arc::new(String::new()),
        full_patch: Arc::new(String::new()),
        raw_changes: Vec::new(),
        submodules: Vec::new(),
        in_conflict: false,
        files: Vec::new(),
        active_file_index: None,
        busy: false,
        error: None,
        loading: false,
    };

    assert!(make("package.json").is_json_candidate());
    assert!(make("config/settings.JSONC").is_json_candidate());
    assert!(make("geo/map.geojson").is_json_candidate());
    assert!(!make("src/main.rs").is_json_candidate());
}

#[gpui_kit::test]
fn detached_diff_state_tracks_singleton_scratch_and_allocates_repo_window_ids(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        let mut state = DetachedDiffState::new();
        assert!(!state.is_scratch_open(cx));
        assert!(!state.has_any_repo_window(cx));
        assert_eq!(state.allocate_repo_window_id(), 1);
        assert_eq!(state.allocate_repo_window_id(), 2);

        state.scratch_web_tab_open = true;
        assert!(state.is_scratch_open(cx));
        state.clear_scratch();
        assert!(!state.is_scratch_open(cx));
    });
}

#[gpui_kit::test]
fn scratch_compare_window_sessions_json_format_and_error_pills(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (view, vcx) = cx.add_window_view(|window, cx| {
        let weak_app: WeakEntity<AppShell> = WeakEntity::new_invalid();
        ScratchCompareWindowView::new(weak_app, DiffMode::Split, false, false, window, cx)
    });

    // 1. Add JSON texts with reversed keys, enable Format + Sort Keys, switch to Diff -> identical!
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.set_scratch_side_text(true, None, r#"{"b":1,"a":2}"#.into(), window, cx);
            v.set_scratch_side_text(false, None, r#"{"a":2,"b":1}"#.into(), window, cx);
            v.toggle_scratch_sort_keys(cx);
            v.set_scratch_view_state(ScratchViewState::Diff, window, cx);
            assert!(v.active_session().identical);
            assert!(v.active_session().left_json_error.is_none());
            assert!(v.active_session().right_json_error.is_none());
        });
    });

    // 2. Invalid JSON produces non-blocking error location while still computing raw diff.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.set_scratch_side_text(false, None, "{\"a\": 2, broken}".into(), window, cx);
            assert!(v.active_session().right_json_error.is_some());
            assert!(!v.active_session().identical);
            assert!(!v.active_session().diff_patch.is_empty());
        });
    });

    // 3. Multi-session creation, swap, and closing.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.new_scratch_session(window, cx);
            assert_eq!(v.sessions.len(), 2);
            assert_eq!(v.active_session, 1);
            v.set_scratch_side_text(true, Some("a.txt".into()), "left".into(), window, cx);
            v.set_scratch_side_text(false, Some("b.txt".into()), "right".into(), window, cx);
            v.swap_scratch_sides(window, cx);
            assert_eq!(v.active_session().left_text, "right");
            assert_eq!(v.active_session().right_text, "left");
            assert_eq!(v.active_session().left_label, "b.txt");
            v.close_scratch_session(1, window, cx);
            assert_eq!(v.sessions.len(), 1);
            assert_eq!(v.active_session, 0);
        });
    });
}

#[gpui_kit::test]
fn detached_repo_window_tree_panel_and_json_format_work_independently(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let full_patch = concat!(
        "diff --git a/config/data.json b/config/data.json\n",
        "--- a/config/data.json\n",
        "+++ b/config/data.json\n",
        "@@ -1,1 +1,1 @@\n",
        "-{\"b\":1,\"a\":2}\n",
        "+{\"a\":2,\"b\":3}\n",
    );
    let snapshot = DetachedRepoSnapshot {
        tab_id: 7,
        repo_name: "demo".into(),
        worktree: PathBuf::from("/tmp/demo"),
        context: DetachedRepoContext::WorkingTree,
        target: None,
        path: Some(PathBuf::from("config/data.json")),
        old_path: None,
        is_working_tree: true,
        has_change: true,
        change_is_staged: false,
        added: 1,
        removed: 1,
        patch: Arc::new(full_patch.to_owned()),
        full_patch: Arc::new(full_patch.to_owned()),
        raw_changes: vec![FileChange {
            path: PathBuf::from("config/data.json"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        }],
        submodules: Vec::new(),
        in_conflict: false,
        files: vec![DetachedRepoFileEntry {
            path: PathBuf::from("config/data.json"),
            old_path: None,
            kind: DetachedRepoFileKind::WorkingTreeUnstaged,
            status: ChangeKind::Modified,
            is_selected: true,
        }],
        active_file_index: Some(0),
        busy: false,
        error: None,
        loading: false,
    };

    let (view, vcx) = cx.add_window_view(move |window, cx| {
        let weak_app: WeakEntity<AppShell> = WeakEntity::new_invalid();
        DetachedRepoDiffWindowView::new(
            1,
            weak_app,
            snapshot.clone(),
            DiffMode::Split,
            false,
            DiffInlineMode::Words,
            0.5,
            false,
            false,
            window,
            cx,
        )
    });

    vcx.update(|_window, cx| {
        view.update(cx, |v, cx| {
            // File tree starts open by default in Tree view
            assert!(v.tree_open);
            assert_eq!(v.tree_view, FileTreeView::Tree);
            assert!(!v.can_toggle_multi_file());
            v.toggle_tree_view(cx);
            assert_eq!(v.tree_view, FileTreeView::List);
            v.toggle_tree_panel(cx);
            assert!(!v.tree_open);

            // Format + Sort keys on Repo JSON patch
            v.toggle_json_sort_keys(cx);
            assert!(v.json_format);
            assert!(v.json_sort_keys);
            assert!(v.json_error_before.is_none());
            assert!(v.json_error_after.is_none());
            assert!(v.rendered_patch.contains("\"a\": 2"));
            assert!(v.rendered_patch.contains("\"b\": 3"));
        });
    });
}

#[gpui_kit::test]
fn detached_repo_window_multi_file_scope_toggle_and_batch_apply(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch_a = concat!(
        "diff --git a/src/a.rs b/src/a.rs\n",
        "--- a/src/a.rs\n",
        "+++ b/src/a.rs\n",
        "@@ -1,1 +1,1 @@\n",
        "-let a = 1;\n",
        "+let a = 2;\n",
    );
    let patch_b = concat!(
        "diff --git a/z.rs b/z.rs\n",
        "--- a/z.rs\n",
        "+++ b/z.rs\n",
        "@@ -1,1 +1,1 @@\n",
        "-let z = 1;\n",
        "+let z = 2;\n",
    );
    let snapshot = DetachedRepoSnapshot {
        tab_id: 9,
        repo_name: "demo".into(),
        worktree: PathBuf::from("/tmp/demo"),
        context: DetachedRepoContext::WorkingTree,
        target: None,
        path: Some(PathBuf::from("src/a.rs")),
        old_path: None,
        is_working_tree: true,
        has_change: true,
        change_is_staged: false,
        added: 1,
        removed: 1,
        patch: Arc::new(patch_a.to_owned()),
        full_patch: Arc::new(patch_a.to_owned()),
        raw_changes: vec![
            FileChange {
                path: PathBuf::from("z.rs"),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Modified),
            },
            FileChange {
                path: PathBuf::from("src/a.rs"),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Modified),
            },
            FileChange {
                path: PathBuf::from("staged_only.rs"),
                old_path: None,
                staged: Some(ChangeKind::Added),
                unstaged: None,
            },
        ],
        submodules: Vec::new(),
        in_conflict: false,
        files: vec![
            DetachedRepoFileEntry {
                path: PathBuf::from("z.rs"),
                old_path: None,
                kind: DetachedRepoFileKind::WorkingTreeUnstaged,
                status: ChangeKind::Modified,
                is_selected: false,
            },
            DetachedRepoFileEntry {
                path: PathBuf::from("src/a.rs"),
                old_path: None,
                kind: DetachedRepoFileKind::WorkingTreeUnstaged,
                status: ChangeKind::Modified,
                is_selected: true,
            },
            DetachedRepoFileEntry {
                path: PathBuf::from("staged_only.rs"),
                old_path: None,
                kind: DetachedRepoFileKind::WorkingTreeStaged,
                status: ChangeKind::Added,
                is_selected: false,
            },
        ],
        active_file_index: Some(1),
        busy: false,
        error: None,
        loading: false,
    };

    let (view, vcx) = cx.add_window_view(move |window, cx| {
        let weak_app: WeakEntity<AppShell> = WeakEntity::new_invalid();
        DetachedRepoDiffWindowView::new(
            2,
            weak_app,
            snapshot.clone(),
            DiffMode::Split,
            false,
            DiffInlineMode::Words,
            0.5,
            true,
            false,
            window,
            cx,
        )
    });

    vcx.update(|_window, cx| {
        view.update(cx, |v, cx| {
            // Inherits initial_multi_file = true because unstaged scope has 2 files
            assert!(v.can_toggle_multi_file());
            assert!(v.multi_file_active());
            assert_eq!(v.multi_file_scope_count(), 2);

            // Tree view orders directories ("src/a.rs") before root files ("z.rs")
            let order = v.multi_file_canonical_order();
            assert_eq!(order, vec!["src/a.rs".to_string(), "z.rs".to_string()]);

            // Apply a multi-file batch into diff_state
            let req_gen = v.multi_file_gen();
            let combined = format!("{patch_a}\n{patch_b}");
            let parsed = parse_unified_patch(&combined);
            assert_eq!(parsed.len(), 2);
            v.apply_multi_file_batch(
                req_gen,
                true,
                parsed,
                &order,
                Arc::new(combined),
                2,
                2,
                2,
                2,
                cx,
            );
            assert_eq!(v.diff_state.read(cx).files().len(), 2);
            assert_eq!(v.multi_file_added, 2);
            assert_eq!(v.multi_file_removed, 2);
            assert!(v.multi_file_loading.is_none());

            // Switching back to single-file mode restores the single selected file
            v.toggle_multi_file(cx);
            assert!(!v.multi_file_active());
            assert_eq!(v.diff_state.read(cx).files().len(), 1);
            assert_eq!(v.diff_state.read(cx).files()[0].path, "src/a.rs");

            // diff_state_entity exposes the same underlying DiffState for plugin annotation leases
            assert_eq!(v.diff_state_entity(), v.diff_state);
        });
    });
}

#[test]
fn detached_repo_snapshot_commit_and_comparison_support_annotations() {
    let oid = [0xab; 20];
    let base_oid = [0x11; 20];
    let commit_snap = DetachedRepoSnapshot {
        tab_id: 1,
        repo_name: "demo".into(),
        worktree: PathBuf::from("/tmp/demo"),
        context: DetachedRepoContext::Commit {
            oid,
            short_sha: "abababab".into(),
        },
        target: None,
        path: Some(PathBuf::from("src/lib.rs")),
        old_path: None,
        is_working_tree: false,
        has_change: false,
        change_is_staged: false,
        added: 1,
        removed: 0,
        patch: Arc::new(String::new()),
        full_patch: Arc::new(String::new()),
        raw_changes: Vec::new(),
        submodules: Vec::new(),
        in_conflict: false,
        files: Vec::new(),
        active_file_index: None,
        busy: false,
        error: None,
        loading: false,
    };
    assert!(!commit_snap.is_working_tree);
    assert!(matches!(
        commit_snap.context,
        DetachedRepoContext::Commit { oid: got, .. } if got == oid
    ));

    let pair = githunk_core::CommitPair::new(base_oid, oid);
    let compare_snap = DetachedRepoSnapshot {
        context: DetachedRepoContext::Comparison {
            comparison: githunk_ui::state::repo_tab::Comparison::Commits(pair),
            label: "Compare".into(),
        },
        ..commit_snap
    };
    assert!(!compare_snap.is_working_tree);
    assert!(matches!(
        compare_snap.context,
        DetachedRepoContext::Comparison {
            comparison: githunk_ui::state::repo_tab::Comparison::Commits(p),
            ..
        } if p.base == base_oid && p.target == oid
    ));
}
