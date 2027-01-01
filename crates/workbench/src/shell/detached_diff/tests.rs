use std::path::PathBuf;
use std::sync::Arc;

use githunk_core::{ChangeKind, FileChange};
use githunk_diff::DiffMode;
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
            window,
            cx,
        )
    });

    vcx.update(|_window, cx| {
        view.update(cx, |v, cx| {
            // File tree starts open by default in Tree view
            assert!(v.tree_open);
            assert_eq!(v.tree_view, FileTreeView::Tree);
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
