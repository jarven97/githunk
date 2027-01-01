use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::workspace::WorkspaceStore;
use githunk_core::{
    ChangeKind, CommitHistory, CommitInfo, CommitPair, CompactAuthor, FileChange, RepoContext,
    RepoSnapshot,
};
use githunk_diff::DiffMode;
use githunk_ui::settings::{AppSettings, DiffInlineMode};
use githunk_ui::state::repo_tab::{ActiveDiff, CenterView, Comparison, RepoTab};
use gpui_kit::{Bounds, WeakEntity, point, px, size};

use super::commit_picker::DetachedContextMode;
use super::compare_select::{CompareSelectRow, CompareSelectSide, build_compare_select_rows};
use super::model::{CompareLanguage, DetachedDiffState, ScratchSession, ScratchViewState};
use super::{
    DetachedDiffInit, ScratchCompareWindowView, SharedParentServices,
    resolve_detached_window_bounds,
};
use crate::shell::{AppShell, ui};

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

    let small = Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(720.0)));
    let bs = resolve_detached_window_bounds(Some(small), 5);
    assert!(f32::from(bs.size.width) <= 1280.0);
    assert!(f32::from(bs.size.height) <= 720.0);
    assert!(f32::from(bs.origin.x) + f32::from(bs.size.width) <= 1280.0);
    assert!(f32::from(bs.origin.y) + f32::from(bs.size.height) <= 720.0);
}

#[test]
fn detached_window_options_omits_native_title_and_aligns_traffic_lights() {
    let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(1400.0), px(900.0)));
    let opts = super::detached_window_options(bounds, 1.0);
    let titlebar = opts
        .titlebar
        .expect("detached window must configure titlebar");
    assert!(
        titlebar.title.is_none(),
        "detached window titlebar.title must stay None so macOS hides the title before positioning traffic lights"
    );
    #[cfg(target_os = "macos")]
    assert_eq!(
        titlebar.traffic_light_position,
        Some(githunk_ui::ui::titlebar::macos_traffic_light_position(1.0))
    );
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
fn detached_app_shell_reuses_full_diff_stack_and_navigates_files(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });

    let (parent_shell, vcx) = cx.add_window_view(crate::tests::platform_host::new_test_desktop_app);

    let repo_dir = PathBuf::from("/tmp/githunk-detached-test-repo");
    let mut tab_snapshot = RepoTab::new(42, repo_dir.clone());
    let snapshot = RepoSnapshot {
        context: RepoContext {
            work_dir: repo_dir.clone(),
            git_dir: repo_dir.join(".git"),
            common_dir: repo_dir.join(".git"),
            parent_stack: Vec::new(),
        },
        branch: "main".to_owned(),
        head: None,
        branches: vec!["main".into()],
        remote_branches: Vec::new(),
        tags: Vec::new(),
        remotes: Vec::new(),
        remote_url: None,
        branch_tips: vec![("main".into(), [0u8; 20])],
        branch_tip_times: Vec::new(),
        branch_upstreams: Vec::new(),
        tag_tips: Vec::new(),
        merge_head: None,
        cherry_pick_head: None,
        revert_head: None,
        rebase_in_progress: false,
        bisect_in_progress: false,
        changes: vec![
            FileChange {
                path: PathBuf::from("src/a.rs"),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Modified),
            },
            FileChange {
                path: PathBuf::from("src/b.rs"),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Modified),
            },
        ],
        stashes: Vec::new(),
        worktrees: Vec::new(),
        submodules: Vec::new(),
        initialized_submodules: Vec::new(),
        refs_fingerprint: 0,
        sidebar_fingerprint: 0,
        remote_and_tag_refs_stamp: None,
    };
    tab_snapshot.apply_snapshot(snapshot);
    tab_snapshot.select(PathBuf::from("src/a.rs"));

    let (services, host, parent_weak) = vcx.update(|_window, cx| {
        let p = parent_shell.read(cx);
        (
            p.services.clone(),
            Arc::clone(&p.host),
            parent_shell.downgrade(),
        )
    });

    let init = DetachedDiffInit {
        window_id: 1,
        source_tab_id: 42,
        repo_name: "githunk-detached-test-repo".into(),
        parent: parent_weak,
        tab_snapshot,
        initial_diff_files: None,
        settings: AppSettings::default(),
        keymap: githunk_ui::keymap::KeymapStore::default(),
        workspaces: WorkspaceStore::default(),
        services,
        host,
        diff_mode: DiffMode::Split,
        diff_split_ratio: 0.5,
        diff_full_context: false,
        diff_inline_mode: DiffInlineMode::Words,
        diff_multi_file: false,
        diff_markdown_preview: false,
        file_tree_view: ui::FileTreeView::Tree,
        commit_file_tree_view: ui::FileTreeView::Tree,
        expanded_tree_items: HashSet::new(),
        shared_services: SharedParentServices {
            diff_renderer_registry: None,
            mailmap_preference: None,
            author_identity: None,
        },
        is_native_window: false,
    };

    let (detached_shell, detached_vcx) =
        cx.add_window_view(move |window, cx| AppShell::new_detached_diff(init, window, cx));

    detached_vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });

    detached_vcx.update(|_window, cx| {
        detached_shell.update(cx, |app, cx| {
            assert!(app.detached_diff_host.is_some());
            assert!(app.detached_diff_host.as_ref().unwrap().inspector_open);
            assert_eq!(app.tab_state.tabs.len(), 1);
            assert_eq!(
                app.active_tab().unwrap().read(cx).center_view(),
                CenterView::Diff
            );
            assert!(
                app.file_tree_diff
                    .unstaged_file_tree
                    .read(cx)
                    .selected_index()
                    .is_some(),
                "originally selected file should be highlighted in the file tree on open"
            );

            let (files, active_idx) = app.detached_file_list(cx);
            assert_eq!(files.len(), 2);
            assert_eq!(active_idx, Some(0));

            app.toggle_detached_inspector(cx);
            assert!(!app.detached_diff_host.as_ref().unwrap().inspector_open);

            app.step_detached_file(1, cx);
            let (_, next_idx) = app.detached_file_list(cx);
            assert_eq!(next_idx, Some(1));
        });
    });

    detached_vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

fn test_commit(
    oid: [u8; 20],
    parents: &[[u8; 20]],
    author: &str,
    subject: &str,
    refs: &[&str],
) -> CommitInfo {
    CommitInfo {
        oid,
        parents: parents.iter().copied().collect(),
        author: CompactAuthor::new(
            author,
            format!("{}@example.com", author.to_ascii_lowercase()),
        ),
        authored_at: "2026-12-31T00:00:00Z".into(),
        subject: subject.into(),
        body: Default::default(),
        refs: refs.iter().map(|r| (*r).into()).collect(),
    }
}

#[test]
fn compare_select_groups_refs_and_commits_with_search_and_early_exit_caps() {
    let c2 = [0xab; 20];
    let c1 = [0xcd; 20];
    let c0 = [0xef; 20];
    let repo_dir = PathBuf::from("/tmp/githunk-compare-select-test");
    let snapshot = RepoSnapshot {
        context: RepoContext {
            work_dir: repo_dir.clone(),
            git_dir: repo_dir.join(".git"),
            common_dir: repo_dir.join(".git"),
            parent_stack: Vec::new(),
        },
        branch: "main".to_owned(),
        head: Some(c2),
        branches: vec!["feature/auth".into(), "main".into()],
        remote_branches: vec!["origin/release".into()],
        tags: vec!["v1.2.0".into()],
        remotes: Vec::new(),
        remote_url: None,
        branch_tips: vec![
            ("feature/auth".into(), c1),
            ("main".into(), c2),
            ("origin/release".into(), c0),
        ],
        branch_tip_times: Vec::new(),
        branch_upstreams: Vec::new(),
        tag_tips: vec![("v1.2.0".into(), c1)],
        merge_head: None,
        cherry_pick_head: None,
        revert_head: None,
        rebase_in_progress: false,
        bisect_in_progress: false,
        changes: vec![FileChange {
            path: PathBuf::from("src/a.rs"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        }],
        stashes: Vec::new(),
        worktrees: Vec::new(),
        submodules: Vec::new(),
        initialized_submodules: Vec::new(),
        refs_fingerprint: 7,
        sidebar_fingerprint: 7,
        remote_and_tag_refs_stamp: None,
    };
    let history = CommitHistory {
        head: Some(c2),
        commits: vec![
            test_commit(c2, &[c1], "Alice", "feat: add detached switcher", &["main"]),
            test_commit(c1, &[c0], "Bob", "fix: handle empty tree", &["v1.2.0"]),
            test_commit(c0, &[], "Carol", "chore: initial import", &[]),
        ],
        truncated: false,
        timings: Default::default(),
    };

    // Base default view: Quick (AutoParent + HEAD), Local Branches (current `main` first), Remote, Tags, Commits.
    let base_rows = build_compare_select_rows(
        CompareSelectSide::Base,
        Some(&snapshot),
        Some(&history),
        DetachedContextMode::WorkingTree,
        "",
    );
    assert!(
        base_rows
            .iter()
            .any(|r| matches!(r, CompareSelectRow::AutoParent { .. }))
    );
    assert!(
        base_rows
            .iter()
            .any(|r| matches!(r, CompareSelectRow::Head { oid, .. } if *oid == c2))
    );
    let local_branch_names: Vec<&str> = base_rows
        .iter()
        .filter_map(|r| match r {
            CompareSelectRow::Branch {
                name,
                is_remote: false,
                ..
            } => Some(name.as_ref()),
            _ => None,
        })
        .collect();
    assert_eq!(local_branch_names, vec!["main", "feature/auth"]);
    assert!(base_rows.iter().any(|r| matches!(r, CompareSelectRow::Branch { name, is_remote: true, .. } if name.as_ref() == "origin/release")));
    assert!(
        base_rows
            .iter()
            .any(|r| matches!(r, CompareSelectRow::Tag { name, .. } if name.as_ref() == "v1.2.0"))
    );

    // Target default view includes Working Tree instead of AutoParent.
    let target_rows = build_compare_select_rows(
        CompareSelectSide::Target,
        Some(&snapshot),
        Some(&history),
        DetachedContextMode::WorkingTree,
        "",
    );
    assert!(target_rows.iter().any(|r| matches!(
        r,
        CompareSelectRow::WorkingTree {
            change_count: 1,
            selected: true
        }
    )));
    assert!(
        !target_rows
            .iter()
            .any(|r| matches!(r, CompareSelectRow::AutoParent { .. }))
    );

    // Search across branch, remote branch, tag, commit subject, author, and hex SHA prefix.
    let auth_rows = build_compare_select_rows(
        CompareSelectSide::Base,
        Some(&snapshot),
        Some(&history),
        DetachedContextMode::WorkingTree,
        "auth",
    );
    assert!(auth_rows.iter().any(
        |r| matches!(r, CompareSelectRow::Branch { name, .. } if name.as_ref() == "feature/auth")
    ));

    let remote_rows = build_compare_select_rows(
        CompareSelectSide::Target,
        Some(&snapshot),
        Some(&history),
        DetachedContextMode::WorkingTree,
        "release",
    );
    assert!(remote_rows.iter().any(|r| matches!(r, CompareSelectRow::Branch { name, is_remote: true, .. } if name.as_ref() == "origin/release")));

    let tag_rows = build_compare_select_rows(
        CompareSelectSide::Base,
        Some(&snapshot),
        Some(&history),
        DetachedContextMode::WorkingTree,
        "v1.2.0",
    );
    assert!(
        tag_rows
            .iter()
            .any(|r| matches!(r, CompareSelectRow::Tag { name, .. } if name.as_ref() == "v1.2.0"))
    );
    assert!(
        tag_rows
            .iter()
            .any(|r| matches!(r, CompareSelectRow::Commit { oid, .. } if *oid == c1))
    );

    let sha_rows = build_compare_select_rows(
        CompareSelectSide::Target,
        Some(&snapshot),
        Some(&history),
        DetachedContextMode::WorkingTree,
        "ababab",
    );
    assert!(
        sha_rows
            .iter()
            .any(|r| matches!(r, CompareSelectRow::Commit { oid, .. } if *oid == c2))
    );

    let author_rows = build_compare_select_rows(
        CompareSelectSide::Target,
        Some(&snapshot),
        Some(&history),
        DetachedContextMode::WorkingTree,
        "carol",
    );
    assert!(
        author_rows
            .iter()
            .any(|r| matches!(r, CompareSelectRow::Commit { oid, .. } if *oid == c0))
    );

    // Large history early-exit cap: >60 commits caps at 60 commit rows.
    let mut many_commits = Vec::with_capacity(120);
    for i in 0u8..120 {
        many_commits.push(test_commit(
            [i; 20],
            &[],
            "Dev",
            &format!("commit #{i}"),
            &[],
        ));
    }
    let large_history = CommitHistory {
        head: Some([0; 20]),
        commits: many_commits,
        truncated: false,
        timings: Default::default(),
    };
    let capped = build_compare_select_rows(
        CompareSelectSide::Base,
        None,
        Some(&large_history),
        DetachedContextMode::WorkingTree,
        "",
    );
    let commit_row_count = capped
        .iter()
        .filter(|r| matches!(r, CompareSelectRow::Commit { .. }))
        .count();
    assert_eq!(commit_row_count, 60);
}

#[gpui_kit::test]
fn detached_commit_switcher_cycles_working_tree_commits_and_comparisons(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });

    let (parent_shell, vcx) = cx.add_window_view(crate::tests::platform_host::new_test_desktop_app);

    let c2 = [0x22; 20];
    let c1 = [0x11; 20];
    let c0 = [0x01; 20];
    let repo_dir = PathBuf::from("/tmp/githunk-detached-switcher-test");
    let mut tab_snapshot = RepoTab::new(77, repo_dir.clone());
    let snapshot = RepoSnapshot {
        context: RepoContext {
            work_dir: repo_dir.clone(),
            git_dir: repo_dir.join(".git"),
            common_dir: repo_dir.join(".git"),
            parent_stack: Vec::new(),
        },
        branch: "main".to_owned(),
        head: Some(c2),
        branches: vec!["main".into()],
        remote_branches: Vec::new(),
        tags: Vec::new(),
        remotes: Vec::new(),
        remote_url: None,
        branch_tips: vec![("main".into(), c2)],
        branch_tip_times: Vec::new(),
        branch_upstreams: Vec::new(),
        tag_tips: Vec::new(),
        merge_head: None,
        cherry_pick_head: None,
        revert_head: None,
        rebase_in_progress: false,
        bisect_in_progress: false,
        changes: vec![FileChange {
            path: PathBuf::from("src/a.rs"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        }],
        stashes: Vec::new(),
        worktrees: Vec::new(),
        submodules: Vec::new(),
        initialized_submodules: Vec::new(),
        refs_fingerprint: 1,
        sidebar_fingerprint: 1,
        remote_and_tag_refs_stamp: None,
    };
    tab_snapshot.apply_snapshot(snapshot);

    let history = CommitHistory {
        head: Some(c2),
        commits: vec![
            test_commit(c2, &[c1], "Alice", "feat: second", &["main"]),
            test_commit(c1, &[c0], "Bob", "fix: first", &[]),
            test_commit(c0, &[], "Carol", "init", &[]),
        ],
        truncated: false,
        timings: Default::default(),
    };
    let layout = crate::layout_history_graph(&history, true, false);
    tab_snapshot.apply_history(history, layout);
    tab_snapshot.apply_commit_files(
        c2,
        vec![
            FileChange {
                path: PathBuf::from("src/other.rs"),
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
        ],
    );
    tab_snapshot.apply_commit_files(
        c1,
        vec![FileChange {
            path: PathBuf::from("src/c1.rs"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Added),
        }],
    );
    tab_snapshot.apply_comparison_files(
        Comparison::Commits(CommitPair::new(c1, c2)),
        vec![FileChange {
            path: PathBuf::from("src/a.rs"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        }],
    );
    tab_snapshot.apply_comparison_files(
        Comparison::Commits(CommitPair::new(c2, c1)),
        vec![FileChange {
            path: PathBuf::from("src/a.rs"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        }],
    );
    tab_snapshot.select(PathBuf::from("src/a.rs"));

    let (services, host, parent_weak) = vcx.update(|_window, cx| {
        let p = parent_shell.read(cx);
        (
            p.services.clone(),
            Arc::clone(&p.host),
            parent_shell.downgrade(),
        )
    });

    let init = DetachedDiffInit {
        window_id: 2,
        source_tab_id: 77,
        repo_name: "githunk-detached-switcher-test".into(),
        parent: parent_weak,
        tab_snapshot,
        initial_diff_files: None,
        settings: AppSettings::default(),
        keymap: githunk_ui::keymap::KeymapStore::default(),
        workspaces: WorkspaceStore::default(),
        services,
        host,
        diff_mode: DiffMode::Split,
        diff_split_ratio: 0.5,
        diff_full_context: false,
        diff_inline_mode: DiffInlineMode::Words,
        diff_multi_file: false,
        diff_markdown_preview: false,
        file_tree_view: ui::FileTreeView::Tree,
        commit_file_tree_view: ui::FileTreeView::Tree,
        expanded_tree_items: HashSet::new(),
        shared_services: SharedParentServices {
            diff_renderer_registry: None,
            mailmap_preference: None,
            author_identity: None,
        },
        is_native_window: false,
    };

    let (detached_shell, detached_vcx) =
        cx.add_window_view(move |window, cx| AppShell::new_detached_diff(init, window, cx));

    // 1. Switch from Working Tree to commit c2 -> preserves preferred path `src/a.rs`.
    detached_vcx.update(|_window, cx| {
        detached_shell.update(cx, |app, cx| {
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::WorkingTree
            );
            app.detached_switch_to_commit(c2, cx);
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::Commit(c2)
            );
            assert_eq!(
                app.active_tab().unwrap().read(cx).active_diff_target(),
                Some(ActiveDiff::Commit {
                    oid: c2,
                    path: PathBuf::from("src/a.rs"),
                })
            );
        });
    });
    detached_vcx.update(|window, cx| window.draw(cx).clear(cx));

    // 2. Step older to c1 -> falls back to first changed file `src/c1.rs`, then step newer back to c2.
    detached_vcx.update(|_window, cx| {
        detached_shell.update(cx, |app, cx| {
            assert!(app.detached_step_commit(1, cx));
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::Commit(c1)
            );
            assert_eq!(
                app.active_tab().unwrap().read(cx).active_diff_target(),
                Some(ActiveDiff::Commit {
                    oid: c1,
                    path: PathBuf::from("src/c1.rs"),
                })
            );
            assert!(app.detached_step_commit(-1, cx));
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::Commit(c2)
            );
            assert!(!app.detached_step_commit(-1, cx));
        });
    });

    // 3. Enter two-point comparison (parent c1..c2), swap to (c2..c1), exit back to single commit, then Working Tree.
    detached_vcx.update(|_window, cx| {
        detached_shell.update(cx, |app, cx| {
            app.detached_toggle_compare_mode(cx);
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::Comparison(Comparison::Commits(CommitPair::new(c1, c2)))
            );
            assert_eq!(
                app.active_tab().unwrap().read(cx).center_view(),
                CenterView::Diff
            );
        });
    });
    detached_vcx.update(|window, cx| window.draw(cx).clear(cx));

    detached_vcx.update(|_window, cx| {
        detached_shell.update(cx, |app, cx| {
            app.detached_swap_comparison(cx);
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::Comparison(Comparison::Commits(CommitPair::new(c2, c1)))
            );
            app.detached_toggle_compare_mode(cx);
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::Commit(c1)
            );
            assert!(
                app.detached_titlebar_context_summary(cx)
                    .contains("fix: first"),
                "titlebar summary should include commit subject"
            );

            // 4. Top Compare Bar Base / Target select transitions.
            // Currently Commit(c1); picking Base=c0 enters CommitPair(c0, c1).
            app.detached_select_base_oid(c0, cx);
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::Comparison(Comparison::Commits(CommitPair::new(c0, c1)))
            );
            // Picking Target=c2 updates target while keeping base=c0.
            app.detached_select_target_oid(c2, cx);
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::Comparison(Comparison::Commits(CommitPair::new(c0, c2)))
            );
            // Picking Base=AutoParent collapses back to single Commit(c2).
            app.detached_select_base_auto_parent(cx);
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::Commit(c2)
            );
            // Picking Base=c1 then Target=WorkingTree enters Comparison::WorkingTree { oid: c1 }.
            app.detached_select_base_oid(c1, cx);
            app.detached_select_target_working_tree(cx);
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::Comparison(Comparison::WorkingTree { oid: c1 })
            );
            // Picking Base=HEAD (c2) while Target is WorkingTree returns to native WorkingTree mode.
            app.detached_select_base_oid(c2, cx);
            assert_eq!(
                app.detached_context_mode(cx),
                DetachedContextMode::WorkingTree
            );
            assert_eq!(
                app.active_tab().unwrap().read(cx).active_diff_target(),
                Some(ActiveDiff::WorkingTree {
                    path: PathBuf::from("src/a.rs"),
                })
            );
        });
    });

    // 5. Open dropdown, verify cache Rc pointer reuse, keyboard highlight & draw open/closed.
    detached_vcx.update(|window, cx| {
        detached_shell.update(cx, |app, cx| {
            app.open_detached_compare_select(CompareSelectSide::Base, window, cx);
            assert_eq!(
                app.detached_diff_host.as_ref().unwrap().open_select,
                Some(CompareSelectSide::Base)
            );
            let rows_a = app.cached_compare_select_rows(CompareSelectSide::Base, cx);
            let rows_b = app.cached_compare_select_rows(CompareSelectSide::Base, cx);
            assert!(
                Rc::ptr_eq(&rows_a, &rows_b),
                "cache should reuse Rc without rebuilding"
            );

            let initial_hi = app.detached_diff_host.as_ref().unwrap().select_highlight;
            app.step_detached_compare_highlight(1, cx);
            let next_hi = app.detached_diff_host.as_ref().unwrap().select_highlight;
            assert_ne!(initial_hi, next_hi);
        });
    });
    detached_vcx.update(|window, cx| window.draw(cx).clear(cx));

    detached_vcx.update(|window, cx| {
        detached_shell.update(cx, |app, cx| {
            app.confirm_detached_compare_highlight(window, cx);
            assert_eq!(app.detached_diff_host.as_ref().unwrap().open_select, None);
            assert!(!app.close_detached_compare_select(window, cx));
        });
    });
    detached_vcx.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui_kit::test]
fn detached_compare_dropdown_blocks_scroll_passthrough(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{Modifiers, PlatformInput, ScrollDelta, ScrollEvent, TouchPhase};

    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });

    let (parent_shell, vcx) = cx.add_window_view(crate::tests::platform_host::new_test_desktop_app);

    let repo_dir = PathBuf::from("/tmp/githunk-detached-scroll-test");
    let mut tab_snapshot = RepoTab::new(88, repo_dir.clone());
    let head_oid = [0x10; 20];
    let snapshot = RepoSnapshot {
        context: RepoContext {
            work_dir: repo_dir.clone(),
            git_dir: repo_dir.join(".git"),
            common_dir: repo_dir.join(".git"),
            parent_stack: Vec::new(),
        },
        branch: "main".to_owned(),
        head: Some(head_oid),
        branches: vec!["main".into()],
        remote_branches: Vec::new(),
        tags: Vec::new(),
        remotes: Vec::new(),
        remote_url: None,
        branch_tips: vec![("main".into(), head_oid)],
        branch_tip_times: Vec::new(),
        branch_upstreams: Vec::new(),
        tag_tips: Vec::new(),
        merge_head: None,
        cherry_pick_head: None,
        revert_head: None,
        rebase_in_progress: false,
        bisect_in_progress: false,
        changes: vec![FileChange {
            path: PathBuf::from("src/a.rs"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        }],
        stashes: Vec::new(),
        worktrees: Vec::new(),
        submodules: Vec::new(),
        initialized_submodules: Vec::new(),
        refs_fingerprint: 1,
        sidebar_fingerprint: 1,
        remote_and_tag_refs_stamp: None,
    };
    tab_snapshot.apply_snapshot(snapshot);

    // Populate enough commits so the dropdown uniform_list overflows and can scroll.
    let commits: Vec<CommitInfo> = (0u8..30)
        .map(|i| test_commit([i + 1; 20], &[], "Dev", &format!("commit #{i}"), &[]))
        .collect();
    let history = CommitHistory {
        head: Some(head_oid),
        commits,
        truncated: false,
        timings: Default::default(),
    };
    let layout = crate::layout_history_graph(&history, true, false);
    tab_snapshot.apply_history(history, layout);

    let (services, host, parent_weak) = vcx.update(|_window, cx| {
        let p = parent_shell.read(cx);
        (
            p.services.clone(),
            Arc::clone(&p.host),
            parent_shell.downgrade(),
        )
    });

    let init = DetachedDiffInit {
        window_id: 3,
        source_tab_id: 88,
        repo_name: "githunk-detached-scroll-test".into(),
        parent: parent_weak,
        tab_snapshot,
        initial_diff_files: None,
        settings: AppSettings::default(),
        keymap: githunk_ui::keymap::KeymapStore::default(),
        workspaces: WorkspaceStore::default(),
        services,
        host,
        diff_mode: DiffMode::Split,
        diff_split_ratio: 0.5,
        diff_full_context: false,
        diff_inline_mode: DiffInlineMode::Words,
        diff_multi_file: false,
        diff_markdown_preview: false,
        file_tree_view: ui::FileTreeView::Tree,
        commit_file_tree_view: ui::FileTreeView::Tree,
        expanded_tree_items: HashSet::new(),
        shared_services: SharedParentServices {
            diff_renderer_registry: None,
            mailmap_preference: None,
            author_identity: None,
        },
        is_native_window: false,
    };

    let (detached_shell, detached_vcx) =
        cx.add_window_view(move |window, cx| AppShell::new_detached_diff(init, window, cx));

    detached_vcx.update(|window, cx| {
        detached_shell.update(cx, |app, cx| {
            app.open_detached_compare_select(CompareSelectSide::Base, window, cx);
        });
        window.draw(cx).clear(cx);
    });

    // Scroll inside the open dropdown list: must scroll the dropdown and stop propagation.
    let dropdown_result = detached_vcx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(px(140.0), px(220.0)),
                delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                ..Default::default()
            }),
            cx,
        )
    });
    assert!(
        !dropdown_result.propagate,
        "scrolling inside compare dropdown must stop propagation to underlying diff view"
    );

    // Scroll on the backdrop outside the dropdown: must also be occluded and stopped.
    let backdrop_result = detached_vcx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(px(760.0), px(300.0)),
                delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                ..Default::default()
            }),
            cx,
        )
    });
    assert!(
        !backdrop_result.propagate,
        "scrolling on compare dropdown backdrop must not pass through to underlying diff view"
    );
}

#[test]
fn scratch_file_bytes_auto_decodes_non_utf8_and_rejects_binary() {
    use super::scratch_actions::decode_scratch_file_bytes;

    // GB18030 encoded Chinese text (non-UTF-8; long enough for reliable chardetng detection).
    let sample =
        "这是一段使用 GB18030 编码保存的中文测试文本，用于验证自由对比窗口的自动编码检测。\n";
    let gb_bytes = githunk_core::encode_text(sample, githunk_core::TextEncoding::Gb18030);
    let decoded = decode_scratch_file_bytes(&gb_bytes).expect("decode GB18030 text");
    assert_eq!(decoded, sample);

    // Binary bytes containing NUL should be rejected.
    let bin_bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
    assert!(decode_scratch_file_bytes(bin_bytes).is_none());
}

#[gpui_kit::test]
fn scratch_compare_ux_hunk_nav_auto_diff_and_patch_guard(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (view, vcx) = cx.add_window_view(|window, cx| {
        let weak_app: WeakEntity<AppShell> = WeakEntity::new_invalid();
        ScratchCompareWindowView::new(weak_app, DiffMode::Split, false, false, window, cx)
    });

    // Build two multi-hunk texts separated by 12 unchanged lines so diff produces 2 hunks.
    let mut left_lines: Vec<String> = (1..=20).map(|i| format!("line {i}")).collect();
    let mut right_lines = left_lines.clone();
    left_lines[1] = "line 2 old".into();
    right_lines[1] = "line 2 new".into();
    left_lines[18] = "line 19 old".into();
    right_lines[18] = "line 19 new".into();
    let left_text = left_lines.join("\n") + "\n";
    let right_text = right_lines.join("\n") + "\n";

    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            // Starts in Edit mode; populating only one side stays in Edit mode.
            assert_eq!(v.active_session().view_state, ScratchViewState::Edit);
            v.set_scratch_side_text(true, None, left_text.clone(), window, cx);
            v.auto_enter_diff_if_both_populated(window, cx);
            assert_eq!(v.active_session().view_state, ScratchViewState::Edit);

            // Populating the second side auto-transitions to Diff mode.
            v.set_scratch_side_text(false, None, right_text.clone(), window, cx);
            v.auto_enter_diff_if_both_populated(window, cx);
            assert_eq!(v.active_session().view_state, ScratchViewState::Diff);

            // Copy patch is allowed for raw diff, disabled when JSON normalization is active.
            assert!(v.can_copy_scratch_patch());
            v.toggle_scratch_format_json(cx);
            assert!(!v.can_copy_scratch_patch());
            v.toggle_scratch_format_json(cx);
            assert!(v.can_copy_scratch_patch());

            // Hunk navigation steps across both hunks and updates active_hunk_index.
            assert_eq!(v.diff_state.read(cx).hunk_count(), 2);
            assert!(v.step_scratch_hunk(true, cx));
            let first_hunk = v.diff_state.read(cx).active_hunk_index();
            assert_eq!(first_hunk, Some(0));
            assert!(v.step_scratch_hunk(true, cx));
            let second_hunk = v.diff_state.read(cx).active_hunk_index();
            assert_eq!(second_hunk, Some(1));
            assert!(v.step_scratch_hunk(false, cx));
            assert_eq!(v.diff_state.read(cx).active_hunk_index(), Some(0));
        });
    });
}
