use std::path::PathBuf;
use std::sync::Arc;

use githunk_core::ChangeKind;
use githunk_diff::DiffMode;
use gpui_kit::WeakEntity;

use super::model::{
    CompareLanguage, DetachedDiffMode, DetachedDiffState, DetachedRepoFileEntry,
    DetachedRepoFileKind, DetachedRepoSnapshot, ScratchSession, ScratchViewState,
};
use super::window_view::DetachedDiffWindowView;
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
fn repo_snapshot_identifies_json_candidates() {
    let make = |path: &str| DetachedRepoSnapshot {
        tab_id: 1,
        repo_name: "demo".into(),
        worktree: PathBuf::from("/tmp/demo"),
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
fn detached_diff_state_routes_only_bound_tab_in_follow_mode(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let mut state = DetachedDiffState::new();
        assert!(!state.should_route_diff(1, cx));

        // Simulate web fallback tab open in Repository + Follow mode bound to tab 1
        state.web_tab_open = true;
        state.mode = DetachedDiffMode::Repository;
        state.follow = true;
        state.bound_tab_id = Some(1);
        assert!(state.should_route_diff(1, cx));
        assert!(!state.should_route_diff(2, cx));

        // Pin mode stops routing
        state.follow = false;
        assert!(!state.should_route_diff(1, cx));

        // Scratch mode stops routing
        state.follow = true;
        state.mode = DetachedDiffMode::Scratch;
        assert!(!state.should_route_diff(1, cx));
    });
}

#[gpui_kit::test]
fn scratch_compare_sessions_json_format_and_error_pills(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (view, vcx) = cx.add_window_view(|window, cx| {
        let weak_app: WeakEntity<AppShell> = WeakEntity::new_invalid();
        DetachedDiffWindowView::new(
            weak_app,
            DetachedDiffMode::Scratch,
            None,
            DiffMode::Split,
            false,
            false,
            window,
            cx,
        )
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
fn repo_mode_json_format_and_drawer_follow_toggles(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let full_patch = concat!(
        "diff --git a/data.json b/data.json\n",
        "--- a/data.json\n",
        "+++ b/data.json\n",
        "@@ -1,1 +1,1 @@\n",
        "-{\"b\":1,\"a\":2}\n",
        "+{\"a\":2,\"b\":3}\n",
    );
    let snapshot = DetachedRepoSnapshot {
        tab_id: 7,
        repo_name: "demo".into(),
        worktree: PathBuf::from("/tmp/demo"),
        target: None,
        path: Some(PathBuf::from("data.json")),
        old_path: None,
        is_working_tree: true,
        has_change: true,
        change_is_staged: false,
        added: 1,
        removed: 1,
        patch: Arc::new(full_patch.to_owned()),
        full_patch: Arc::new(full_patch.to_owned()),
        files: vec![DetachedRepoFileEntry {
            path: PathBuf::from("data.json"),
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
        DetachedDiffWindowView::new(
            weak_app,
            DetachedDiffMode::Repository,
            Some(snapshot.clone()),
            DiffMode::Split,
            false,
            false,
            window,
            cx,
        )
    });

    vcx.update(|_window, cx| {
        view.update(cx, |v, cx| {
            assert!(!v.drawer_open);
            v.toggle_drawer(cx);
            assert!(v.drawer_open);

            assert!(v.follow);
            v.toggle_follow(cx);
            assert!(!v.follow);

            // Format + Sort keys on Repo JSON patch
            v.toggle_repo_json_sort_keys(cx);
            assert!(v.repo_json_format);
            assert!(v.repo_json_sort_keys);
            assert!(v.repo_json_error_before.is_none());
            assert!(v.repo_json_error_after.is_none());
            assert!(v.repo_rendered_patch.contains("\"a\": 2"));
            assert!(v.repo_rendered_patch.contains("\"b\": 3"));
        });
    });
}
