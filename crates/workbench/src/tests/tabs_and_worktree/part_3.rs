use super::super::*;
use super::*;

#[gpui_kit::test]
fn sidebar_panel_defaults_to_local_on_startup_repo_switch_and_submodule_without_persisting(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo1 = submodule_repo();
    let repo2 = test_repo();
    let mut settings = crate::settings::AppSettings::default();
    settings.dock.sidebar_panel = crate::settings::SidebarPanel::Stashes;
    let settings_path = std::env::temp_dir().join(format!(
        "githunk-sidebar-default-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    let startup = crate::app::StartupConfig {
        settings,
        workspaces: crate::workspaces::WorkspaceStore::default(),
        keymap: crate::keymap::KeymapStore::default(),
    };
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) =
        cx.add_window_view(|window, cx| crate::platform_host::new_desktop_app(startup, window, cx));

    // Startup always defaults to Local even if persisted settings had another panel.
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.active_sidebar_panel,
            crate::settings::SidebarPanel::Local
        );
    });

    app.update(cx, |app, cx| {
        app.settings_form.settings_path = Some(settings_path.clone());
        app.open_repository(repo1.path.clone(), cx);
    });
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        app.open_repository(repo2.path.clone(), cx);
    });
    cx.run_until_parked();

    let (tab1_idx, tab2_idx, tab1_id) = app.read_with(cx, |app, cx| {
        let mut indices = app
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(ix, tab)| tab.repository.as_ref().map(|r| (ix, r.read(cx).id)));
        let (ix1, id1) = indices.next().expect("tab1");
        let (ix2, _) = indices.next().expect("tab2");
        (ix1, ix2, id1)
    });

    // Manually change repo2's sidebar panel to Tags; must NOT persist to settings.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.activate_app_tab(tab2_idx, cx);
            app.select_sidebar_panel(crate::settings::SidebarPanel::Tags, window, cx);
        });
    });
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.active_sidebar_panel,
            crate::settings::SidebarPanel::Tags
        );
        assert_eq!(
            app.settings_form.settings.dock.sidebar_panel,
            crate::settings::SidebarPanel::Stashes,
            "manual sidebar selection must not overwrite persisted dock.sidebar_panel"
        );
    });

    // Switching to repo1 (not overridden) defaults to Local.
    app.update(cx, |app, cx| {
        app.activate_app_tab(tab1_idx, cx);
    });
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.active_sidebar_panel,
            crate::settings::SidebarPanel::Local
        );
    });

    // Switching back to repo2 restores the user's in-session override (Tags).
    app.update(cx, |app, cx| {
        app.activate_app_tab(tab2_idx, cx);
    });
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.active_sidebar_panel,
            crate::settings::SidebarPanel::Tags
        );
    });

    // In repo1, manually switch to Submodules, then enter submodule:
    // entering the submodule must default to Local (not stay on Submodules).
    let submodule_path = repo1.path.join("vendor/lib");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.activate_app_tab(tab1_idx, cx);
            app.select_sidebar_panel(crate::settings::SidebarPanel::Submodules, window, cx);
            assert_eq!(
                app.active_sidebar_panel,
                crate::settings::SidebarPanel::Submodules
            );
            app.enter_submodule(tab1_id, submodule_path, cx);
        });
    });
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.active_sidebar_panel,
            crate::settings::SidebarPanel::Local,
            "entering a submodule without a manual override must default to Local"
        );
    });

    let _ = fs::remove_file(settings_path);
}

#[gpui_kit::test]
fn floating_pet_pointer_hover_tracks_pet_bounds(cx: &mut gpui_kit::TestAppContext) {
    let settings = githunk_pet::PetSettings {
        habitat: githunk_pet::PetHabitatMode::FreeRoam,
        ..Default::default()
    };
    let controller = cx.new(|_| {
        githunk_pet::PetController::new(settings, githunk_pet::PetGrowthSnapshot::default())
    });
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let _subscription = cx.update(|cx| {
        let events = events.clone();
        cx.subscribe(
            &controller,
            move |_, event: &githunk_pet::PetControllerEvent, _| {
                if let githunk_pet::PetControllerEvent::FloatingPointerOverChanged(over) = event {
                    events.borrow_mut().push(*over);
                }
            },
        )
    });
    let geom = controller.update(cx, |ctrl, _| {
        ctrl.runtime.pos_norm = (0.5, 0.5);
        githunk_pet::compute_pet_floating_geometry(
            &ctrl.runtime,
            ctrl.window_size_px,
            ctrl.rem_scale,
        )
    });
    let inside = (
        geom.pet_main_x + geom.pet_w * 0.5,
        geom.pet_main_y + geom.pet_h * 0.5,
    );
    let beside = (geom.pet_main_x - 4.0, inside.1);

    controller.update(cx, |ctrl, cx| ctrl.update_floating_pointer(beside, cx));
    controller.update(cx, |ctrl, cx| ctrl.update_floating_pointer(inside, cx));
    controller.update(cx, |ctrl, cx| ctrl.update_floating_pointer(inside, cx));
    // The pet walking away from a stationary pointer must release the mouse again.
    controller.update(cx, |ctrl, cx| {
        ctrl.runtime.pos_norm = (0.95, 0.95);
        ctrl.refresh_floating_pointer_over(cx);
    });
    // Exiting the floating window clears idle hover, but preserves active drag tracking.
    controller.update(cx, |ctrl, cx| {
        ctrl.runtime.pos_norm = (0.5, 0.5);
        ctrl.update_floating_pointer(inside, cx);
        assert!(ctrl.floating_pointer_over());
        ctrl.clear_floating_pointer(cx);
        assert!(!ctrl.floating_pointer_over());
        ctrl.runtime.dragging = true;
        ctrl.clear_floating_pointer(cx);
        assert!(ctrl.floating_pointer_over());
        ctrl.runtime.dragging = false;
        ctrl.clear_floating_pointer(cx);
    });
    cx.run_until_parked();

    assert_eq!(
        *events.borrow(),
        vec![true, false, true, false, true, false]
    );
    assert!(!controller.read_with(cx, |ctrl, _| ctrl.floating_pointer_over()));
}

#[gpui_kit::test]
fn idle_ttl_parks_expired_inactive_tabs_without_touching_active_or_recent_tabs(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo_a = test_repo();
    let repo_b = test_repo();
    let repo_c = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.open_repository(repo_a.path.clone(), cx);
        app.open_repository(repo_b.path.clone(), cx);
        app.open_repository(repo_c.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    let (tab_a, tab_b, tab_c) = app.read_with(cx, |app, cx| {
        let mut ids = app.repository_tabs().map(|t| t.read(cx).id);
        (
            ids.next().expect("tab a"),
            ids.next().expect("tab b"),
            ids.next().expect("tab c"),
        )
    });

    // Simulate: tab_a expired beyond TTL, tab_b is recently inactive, tab_c is active (even if old).
    let base = std::time::Instant::now();
    let future = base + crate::app::WARM_INACTIVE_REPO_IDLE_TTL + std::time::Duration::from_secs(5);
    app.update(cx, |app, cx| {
        app.repository_tab(tab_a, cx)
            .unwrap()
            .update(cx, |t, _| t.last_active_at = base);
        app.repository_tab(tab_b, cx).unwrap().update(cx, |t, _| {
            t.last_active_at = base + std::time::Duration::from_secs(60);
        });
        app.repository_tab(tab_c, cx)
            .unwrap()
            .update(cx, |t, _| t.last_active_at = base);

        let parked = app.park_idle_inactive_repositories(future, cx);
        assert_eq!(parked, 1, "only expired inactive tab_a should be parked");
    });

    app.read_with(cx, |app, cx| {
        assert!(
            app.repository_tab(tab_a, cx).unwrap().read(cx).is_parked(),
            "expired inactive tab_a must be parked"
        );
        assert!(
            !app.repository_tab(tab_b, cx).unwrap().read(cx).is_parked(),
            "recent inactive tab_b must stay warm"
        );
        assert!(
            !app.repository_tab(tab_c, cx).unwrap().read(cx).is_parked(),
            "active tab_c must never be parked by idle TTL"
        );
    });
}

#[test]
fn entering_submodule_preserves_top_level_tab_id_and_restores_root_repo_on_restart() {
    with_test_context(
        "entering_submodule_preserves_top_level_tab_id_and_restores_root_repo_on_restart",
        run_entering_submodule_preserves_top_level_tab_id_and_restores_root_repo,
    );
}

#[test]
fn activity_host_callbacks_do_not_reentrantly_update_githunk() {
    with_test_context(
        "activity_host_callbacks_do_not_reentrantly_update_githunk",
        run_activity_host_callbacks_do_not_reentrantly_update_githunk,
    );
}

#[gpui_kit::test]
fn rapid_tab_switching_and_parking_emit_no_error_logs(cx: &mut gpui_kit::TestAppContext) {
    let repo_a = test_repo();
    let repo_b = test_repo();
    let repo_c = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(|window, cx| {
        let mut app = crate::platform_host::new_test_desktop_app(window, cx);
        app.open_repository(repo_a.path.clone(), cx);
        app.open_repository(repo_b.path.clone(), cx);
        app.open_repository(repo_c.path.clone(), cx);
        app
    });
    cx.run_until_parked();
    cx.run_until_parked();

    let baseline_max_id = githunk_logger::app_log::entries()
        .into_iter()
        .map(|e| e.id)
        .max()
        .unwrap_or(0);
    let mut owned_needles: Vec<String> = [&repo_a, &repo_b, &repo_c]
        .into_iter()
        .flat_map(|repo| {
            let raw = repo.path.display().to_string();
            let canon = std::fs::canonicalize(&repo.path)
                .map(|p| p.display().to_string())
                .ok();
            std::iter::once(raw).chain(canon)
        })
        .collect();
    owned_needles.push("simulated stale diff error".to_owned());

    // Rapidly cycle through tabs and force parking mid-flight without waiting
    // between activations.
    app.update(cx, |app, cx| {
        let repo_indices: Vec<usize> = app
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(idx, tab)| matches!(tab.id, AppTabId::Repository(_)).then_some(idx))
            .collect();
        assert_eq!(repo_indices.len(), 3);

        for round in 0..4 {
            for &idx in &repo_indices {
                app.activate_app_tab(idx, cx);
            }
            if round % 2 == 1
                && let AppTabId::Repository(first_id) = app.tab_state.tabs[repo_indices[0]].id
            {
                app.park_repository_tab(first_id, cx);
            }
        }

        // Simulate a stale diff load error arriving for a parked tab: must not
        // log an Error entry or mutate tab.error.
        if let AppTabId::Repository(first_id) = app.tab_state.tabs[repo_indices[0]].id {
            app.park_repository_tab(first_id, cx);
            if let Some(tab) = app.repository_tab(first_id, cx) {
                let (generation, worktree) = {
                    let t = tab.read(cx);
                    (t.generation, t.active_worktree.clone())
                };
                app.finish_diff_load_timed(
                    tab.clone(),
                    ActiveDiff::Worktree {
                        path: PathBuf::from("a.txt"),
                    },
                    generation,
                    worktree,
                    0,
                    Err("simulated stale diff error".to_string()),
                    Some(("worktree:a.txt".to_string(), std::time::Instant::now())),
                    cx,
                );
                assert!(tab.read(cx).error.is_none());
            }
        }
    });
    cx.run_until_parked();

    let unexpected_errors: Vec<_> = githunk_logger::app_log::entries()
        .into_iter()
        .filter(|e| {
            e.id > baseline_max_id
                && e.level == githunk_logger::app_log::AppLogLevel::Error
                && owned_needles
                    .iter()
                    .any(|needle| e.detail.contains(needle.as_str()))
        })
        .collect();
    assert!(
        unexpected_errors.is_empty(),
        "rapid tab switching and parking must not emit Error app logs: {unexpected_errors:?}"
    );
}

#[gpui_kit::test]
fn show_graph_and_tab_parking_release_heavy_graph_and_editor_caches(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::settings::ThemePreference;
    use std::time::Duration;

    let repo_a = test_repo();
    let repo_b = test_repo();

    let (app, cx) = mount_repo(cx, &repo_a);
    cx.update(|window, cx| window.render_frame(cx));

    // Verify apply_theme configures CursorBlink idle timeout on both component and base Theme.
    cx.update(|window, cx| {
        crate::app::apply_theme(ThemePreference::Dark, Some(window), cx);
    });
    cx.read(|cx| {
        assert_eq!(
            gpui_kit::component::Theme::global(cx)
                .cursor_blink
                .idle_timeout(),
            Some(Duration::from_secs(10)),
            "component Theme must configure 10s CursorBlink idle timeout"
        );
        assert_eq!(
            gpui_kit::base::Theme::global(cx)
                .cursor_blink
                .idle_timeout(),
            Some(Duration::from_secs(10)),
            "base Theme must configure 10s CursorBlink idle timeout"
        );
    });

    // Open file preview so `file_preview_editor` is allocated, and verify graph view is populated.
    app.update(cx, |app, cx| {
        app.open_repo_file(PathBuf::from("notes.txt"), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    app.read_with(cx, |app, _| {
        assert!(app.file_tree_diff.file_preview_editor.is_some());
    });

    app.update(cx, |app, cx| {
        app.show_graph(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    app.read_with(cx, |app, cx| {
        assert!(
            app.file_tree_diff.file_preview_editor.is_none(),
            "show_graph must release file_preview_editor"
        );
        assert!(
            app.file_tree_diff.diff_states.is_empty(),
            "show_graph must clear diff_states LRU"
        );
        assert!(
            !app.graph_ui.commit_graph_view.read(cx).is_empty(),
            "active repo graph view should be populated"
        );
    });

    // Open repo_b (parking repo_a under WARM_INACTIVE_REPO_BUDGET=0), then switch to Hub -> graph clears.
    app.update(cx, |app, cx| {
        app.open_repository(repo_b.path.clone(), cx);
        app.open_hub(cx);
    });
    cx.run_until_parked();

    app.read_with(cx, |app, cx| {
        assert!(
            app.graph_ui.commit_graph_view.read(cx).is_empty(),
            "switching to Hub must clear CommitGraphBodyView retained history/layout"
        );
    });

    // Verify ACTIVITY_VIEW_IDLE_TTL evicts hidden ActivityView once elapsed.
    assert_eq!(
        crate::app::ACTIVITY_VIEW_IDLE_TTL,
        Duration::from_secs(10 * 60)
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_activity(None, window, cx);
        });
    });
    cx.run_until_parked();

    let repo_tab_idx = app.read_with(cx, |app, _| {
        app.tab_state
            .tabs
            .iter()
            .position(|tab| matches!(tab.id, AppTabId::Repository(_)))
            .expect("repository tab present")
    });
    app.update(cx, |app, cx| {
        app.activate_app_tab(repo_tab_idx, cx);
        assert!(app.activity_view.is_some());
        assert!(app.activity_view_last_active_at.is_some());
        let future =
            std::time::Instant::now() + crate::app::ACTIVITY_VIEW_IDLE_TTL + Duration::from_secs(1);
        app.park_idle_inactive_repositories(future, cx);
        assert!(
            app.activity_view.is_none(),
            "hidden ActivityView must be evicted once ACTIVITY_VIEW_IDLE_TTL elapses"
        );
    });
}

#[gpui_kit::test]
fn tree_expand_collapse_preserves_scroll_offset_without_re_revealing(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = test_repo();
    std::fs::create_dir_all(repo.path.join("a/b")).expect("create nested dir a/b");
    std::fs::write(repo.path.join("a/b/file1.txt"), "hello\n").expect("write a/b/file1.txt");
    for idx in 0..50 {
        let dir = repo.path.join(format!("dir_{idx:02}"));
        std::fs::create_dir_all(&dir).expect("create top-level dir");
        std::fs::write(dir.join("file.txt"), format!("content {idx}\n")).expect("write file");
    }
    repo.snapshot = load_snapshot(&repo.path, &GitCli::default()).expect("reload test snapshot");

    let (app, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    app.update(cx, |app, cx| {
        app.set_file_tree_view(crate::ui::FileTreeView::Tree, cx);
        app.select_path(PathBuf::from("a/b/file1.txt"), false, cx);
        app.sync_file_tree(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let expected_offset = gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-120.));
    app.update(cx, |app, cx| {
        app.file_tree_diff
            .unstaged_file_tree
            .update(cx, |tree, _cx| {
                tree.scroll_handle()
                    .0
                    .borrow()
                    .base_handle
                    .set_offset(expected_offset);
            });
    });
    app.read_with(cx, |app, cx| {
        let tree = app.file_tree_diff.unstaged_file_tree.read(cx);
        assert_eq!(
            tree.scroll_handle().0.borrow().base_handle.offset(),
            expected_offset,
            "precondition: scroll offset should be settable on overflowing tree"
        );
    });

    // Collapsing all folders must preserve the vertical scroll offset and must not
    // call reveal_item() to re-expand collapsed ancestor folders of the selected file.
    app.update(cx, |app, cx| {
        app.set_all_file_items_expanded(false, cx);
    });
    cx.update(|window, cx| window.render_frame(cx));
    app.read_with(cx, |app, cx| {
        let tree = app.file_tree_diff.unstaged_file_tree.read(cx);
        let offset = tree.scroll_handle().0.borrow().base_handle.offset();
        assert_eq!(
            offset, expected_offset,
            "collapsing all folders must preserve tree scroll offset"
        );
        assert!(
            !app.file_tree_diff
                .expanded_tree_items
                .contains("dir:unstaged:a"),
            "collapsing all folders must keep ancestor directory collapsed"
        );
    });

    // Expanding all folders must also keep the preserved scroll offset intact.
    app.update(cx, |app, cx| {
        app.set_all_file_items_expanded(true, cx);
    });
    cx.update(|window, cx| window.render_frame(cx));
    app.read_with(cx, |app, cx| {
        let tree = app.file_tree_diff.unstaged_file_tree.read(cx);
        let offset = tree.scroll_handle().0.borrow().base_handle.offset();
        assert_eq!(
            offset, expected_offset,
            "expanding all folders must preserve tree scroll offset"
        );
    });
}

#[gpui_kit::test]
fn closing_settings_tab_destroys_view_state_and_cancels_keymap_recording(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_settings(cx);
            app.ensure_settings_form_initialized(window, cx);
            app.start_recording_keymap_action("open_settings".to_owned(), window, cx);
            if let Some(state) = &app.settings_form.settings_view_state {
                state.update(cx, |state, cx| {
                    state.set_selected_index(
                        gpui_kit::component::setting::SelectIndex {
                            page_ix: 2,
                            group_ix: None,
                        },
                        cx,
                    );
                });
            }
        });
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(app.settings_form.settings_view_state.is_some());
        assert_eq!(
            app.settings_form.recording_keymap_action.as_deref(),
            Some("open_settings")
        );
    });

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            if let Some(ix) = app.app_tab_index(AppTabId::Settings) {
                app.close_tab(ix, cx);
            }
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(
            app.settings_form.settings_view_state.is_none(),
            "closing Settings must destroy SettingsState so reopening starts on the default page"
        );
        assert!(
            app.settings_form.recording_keymap_action.is_none(),
            "closing Settings must cancel any active shortcut recording"
        );
        assert_eq!(
            app.settings_form.active_section,
            crate::app::SettingsSection::General
        );
    });

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_settings(cx);
            app.ensure_settings_form_initialized(window, cx);
        });
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app = app.read(cx);
        let state = app
            .settings_form
            .settings_view_state
            .as_ref()
            .expect("fresh SettingsState after reopen");
        assert_eq!(state.read(cx).selected_index().page_ix, 0);
        assert!(app.settings_form.recording_keymap_action.is_none());
    });
}

#[gpui_kit::test]
fn linked_worktree_breadcrumb_returns_to_main_worktree(cx: &mut gpui_kit::TestAppContext) {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let worktree_dir = std::env::temp_dir().join(format!(
        "githunk-crumb-wt-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    cli.run(
        &repo.path,
        &[
            "worktree",
            "add",
            worktree_dir.to_str().expect("utf8 worktree path"),
            "-b",
            "linked-crumb",
        ],
    )
    .expect("create linked worktree");
    repo.extra_paths.push(worktree_dir.clone());
    let canonical_main = fs::canonicalize(&repo.path).expect("canonical main worktree");
    let canonical_wt = fs::canonicalize(&worktree_dir).expect("canonical linked worktree");

    let (app, cx) = mount_repo(cx, &repo);
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

    app.update(cx, |app, cx| {
        app.switch_worktree(tab_id, worktree_dir.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("active tab").read(cx);
        assert_eq!(tab.active_worktree, canonical_wt);
    });
    assert!(cx.debug_bounds("repo-breadcrumb").is_some());
    assert!(cx.debug_bounds("worktree-breadcrumb").is_some());
    assert!(
        cx.debug_bounds("branch-breadcrumb-worktree-linked")
            .is_some()
    );
    assert!(cx.debug_bounds("worktree-switcher").is_none());

    cx.update(|window, cx| window.click(("repo-crumb", tab_id), cx));
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("active tab").read(cx);
        assert_eq!(tab.active_worktree, canonical_main);
    });
    assert!(cx.debug_bounds("worktree-breadcrumb").is_none());
    assert!(cx.debug_bounds("branch-breadcrumb-worktree-main").is_some());
}

#[gpui_kit::test]
fn switching_to_branch_checked_out_in_other_worktree_enters_that_worktree(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let worktree_dir = std::env::temp_dir().join(format!(
        "githunk-branch-wt-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    cli.run(
        &repo.path,
        &[
            "worktree",
            "add",
            worktree_dir.to_str().expect("utf8 worktree path"),
            "-b",
            "feat/wt",
        ],
    )
    .expect("create linked worktree");
    repo.extra_paths.push(worktree_dir.clone());
    reload_test_repo(&mut repo);
    let canonical_main = fs::canonicalize(&repo.path).expect("canonical main worktree");
    let canonical_wt = fs::canonicalize(&worktree_dir).expect("canonical linked worktree");

    let (app, cx) = mount_repo(cx, &repo);
    let (tab_entity, oid) = with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("active tab");
        let oid = tab
            .read(cx)
            .history()
            .and_then(|h| h.commits.first().map(|c| c.oid))
            .unwrap_or([0; 20]);
        (tab, oid)
    });

    // 1. Toolbar / graph ref click (`switch_branch`) enters the linked worktree.
    app.update(cx, |app, cx| {
        app.switch_branch("feat/wt".to_owned(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab_entity.read(cx);
        assert_eq!(tab.active_worktree, canonical_wt);
        assert!(tab.error.is_none());
    });

    // 2. Sidebar branch checkout (`execute_sidebar_git_action`) enters the main worktree.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert!(app.execute_sidebar_git_action(
                tab_entity.clone(),
                crate::ui::sidebar::SidebarGitAction::CheckoutBranch("main".to_owned()),
                canonical_wt.clone(),
                window,
                cx,
            ));
        });
    });
    cx.run_until_parked();
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab_entity.read(cx);
        assert_eq!(tab.active_worktree, canonical_main);
        assert!(tab.error.is_none());
    });

    // 3. Commit history menu (`run_commit_operation`) enters the linked worktree.
    app.update(cx, |app, cx| {
        assert!(app.run_commit_operation(
            tab_entity.clone(),
            oid,
            crate::CommitHistoryAction::CheckoutBranch("feat/wt".to_owned()),
            cx,
        ));
    });
    cx.run_until_parked();
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab_entity.read(cx);
        assert_eq!(tab.active_worktree, canonical_wt);
        assert!(tab.error.is_none());
    });
}
