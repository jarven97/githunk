use super::super::*;
use super::*;

#[test]
fn duplicate_repository_names_include_the_parent_directory() {
    let first = RepoTab::new(1, PathBuf::from("/repos/one/shared"));
    let second = RepoTab::new(2, PathBuf::from("/repos/two/shared"));
    let unique = RepoTab::new(3, PathBuf::from("/repos/one/unique"));
    let duplicates = HashSet::from(["shared".to_string()]);

    assert_eq!(repository_tab_label(&first, &duplicates), "shared (one)");
    assert_eq!(repository_tab_label(&second, &duplicates), "shared (two)");
    assert_eq!(repository_tab_label(&unique, &duplicates), "unique");
}

#[test]
fn repository_restore_keeps_existing_paths_after_load_errors() {
    with_test_context(
        "repository_restore_keeps_existing_paths_after_load_errors",
        run_failed_restore_keeps_existing_path,
    );
}

#[test]
fn titlebar_opens_singleton_hub_and_settings_tabs_and_closes_back() {
    with_test_context(
        "titlebar_opens_singleton_hub_and_settings_tabs_and_closes_back",
        run_hub_and_settings_tabs,
    );
}

#[test]
fn empty_startup_and_closing_last_repository_show_hub_and_keep_history() {
    with_test_context(
        "empty_startup_and_closing_last_repository_show_hub_and_keep_history",
        run_empty_startup_and_last_repository_close,
    );
}

#[test]
fn settings_controls_apply_and_persist_preferences() {
    with_test_context(
        "settings_controls_apply_and_persist_preferences",
        run_settings_persist_and_apply,
    );
}

#[test]
fn repository_restore_does_not_steal_a_user_selected_tool_tab() {
    with_test_context(
        "repository_restore_does_not_steal_a_user_selected_tool_tab",
        run_restore_does_not_steal_user_focus,
    );
}

#[test]
fn repository_restore_preserves_a_preselected_settings_tab() {
    with_test_context(
        "repository_restore_preserves_a_preselected_settings_tab",
        run_restore_preserves_preselected_tool_tab,
    );
}

#[test]
fn repository_restore_preserves_a_user_selected_repository() {
    with_test_context(
        "repository_restore_preserves_a_user_selected_repository",
        run_restore_preserves_user_selected_repository,
    );
}

#[test]
fn repository_restore_loads_only_the_active_repository() {
    with_test_context(
        "repository_restore_loads_only_the_active_repository",
        run_restore_loads_only_the_active_repository,
    );
}

#[test]
fn repository_restore_shows_the_repository_instead_of_the_hub_page() {
    with_test_context(
        "repository_restore_shows_the_repository_instead_of_the_hub_page",
        run_restore_shows_the_repository_immediately,
    );
}

#[test]
fn repository_restore_keeps_history_for_repositories_closed_while_loading() {
    with_test_context(
        "repository_restore_keeps_history_for_repositories_closed_while_loading",
        run_restore_keeps_repository_closed_while_loading,
    );
}

#[test]
fn failed_repository_restore_shows_hub_and_cleans_invalid_history() {
    with_test_context(
        "failed_repository_restore_shows_hub_and_cleans_invalid_history",
        run_failed_restore_shows_hub,
    );
}

#[test]
fn placeholder_tab_paints_skeleton_panes() {
    with_test_context(
        "placeholder_tab_paints_skeleton_panes",
        run_placeholder_tab_paints_skeleton_panes,
    );
}

#[test]
fn startup_repository_load_creates_a_populated_tab() {
    with_test_context(
        "startup_repository_load_creates_a_populated_tab",
        run_startup_repository_load,
    );
}

#[test]
fn recent_repositories_restore_valid_tabs_and_remove_missing_paths() {
    with_test_context(
        "recent_repositories_restore_valid_tabs_and_remove_missing_paths",
        run_recent_repository_restore,
    );
}

#[test]
fn titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar() {
    with_test_context(
        "titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar",
        run_titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar,
    );
}

#[test]
fn repository_tabs_scroll_and_reorder_without_losing_the_active_repository() {
    with_test_context(
        "repository_tabs_scroll_and_reorder_without_losing_the_active_repository",
        run_repository_tabs_scroll_and_reorder,
    );
}

#[test]
fn three_column_dragging_only_resizes_the_adjacent_column() {
    with_test_context(
        "three_column_dragging_only_resizes_the_adjacent_column",
        run_three_column_dragging_only_resizes_the_adjacent_column,
    );
}

#[test]
fn submodule_entry_requires_double_click() {
    with_test_context(
        "submodule_entry_requires_double_click",
        run_submodule_entry_requires_double_click,
    );
}

#[test]
fn switching_to_an_option_like_branch_does_not_reset_another_branch() {
    with_test_context(
        "switching_to_an_option_like_branch_does_not_reset_another_branch",
        |cx| {
            let repo = test_repo();
            let cli = GitCli::default();
            cli.run(&repo.path, &["branch", "victim"])
                .expect("create victim branch");
            let victim = cli
                .output(&repo.path, &["rev-parse", "victim"], None)
                .expect("read victim branch")
                .stdout;
            cli.output(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "--allow-empty",
                    "-m",
                    "Advance main",
                ],
                None,
            )
            .expect("advance main beyond victim");
            cli.run(&repo.path, &["update-ref", "refs/heads/-Cvictim", "HEAD"])
                .expect("create option-like branch");
            let (app, cx) = mount_repo(cx, &repo);

            app.update(cx, |app, cx| app.switch_branch("-Cvictim".into(), cx));
            cx.run_until_parked();

            let head = cli
                .output(&repo.path, &["symbolic-ref", "--short", "HEAD"], None)
                .expect("read current branch")
                .stdout;
            assert_eq!(String::from_utf8(head).unwrap().trim(), "-Cvictim");
            let victim_after = cli
                .output(&repo.path, &["rev-parse", "victim"], None)
                .expect("read victim branch after switching")
                .stdout;
            assert_eq!(victim_after, victim);
        },
    );
}

#[test]
fn open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error() {
    with_test_context(
        "open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error",
        run_open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error,
    );
}

#[test]
fn tab_context_menu_batch_close_and_side_aware_reorder() {
    with_test_context(
        "tab_context_menu_batch_close_and_side_aware_reorder",
        run_tab_context_menu_batch_close_and_side_aware_reorder,
    );
}

#[test]
fn mru_inactive_repository_parking_and_transparent_wakeup() {
    with_test_context(
        "mru_inactive_repository_parking_and_transparent_wakeup",
        run_mru_inactive_repository_parking_and_transparent_wakeup,
    );
}

#[gpui_kit::test]
fn default_zero_warm_budget_parks_inactive_repo_immediately(cx: &mut gpui_kit::TestAppContext) {
    let repo1 = test_repo();
    let repo2 = test_repo();
    let (app, cx) = mount_empty(cx);

    app.update(cx, |app, cx| {
        assert_eq!(app.tab_state.warm_inactive_repo_budget, 0);
        app.open_repository(repo1.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    app.update(cx, |app, cx| {
        app.open_repository(repo2.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app = app.read(cx);
        let tab1 = app.repository_tab(1, cx).unwrap().read(cx);
        let tab2 = app.repository_tab(2, cx).unwrap().read(cx);
        assert!(
            tab1.is_parked(),
            "with default warm budget 0, switching to repo2 should park repo1 immediately"
        );
        assert!(tab2.snapshot.is_some(), "active repo2 should remain loaded");
    });
}

#[test]
fn persisted_tab_path_keeps_parent_repository_when_viewing_submodule() {
    let parent = PathBuf::from("/tmp/parent-repo");
    let submodule = PathBuf::from("/tmp/parent-repo/vendor/sub");
    let mut tab = RepoTab::new(1, parent.clone());
    assert!(tab.begin_context_switch(submodule.clone(), vec![parent.clone()]));
    let sub_snapshot = githunk_git_core::RepoSnapshot {
        context: githunk_git_core::RepoContext {
            work_dir: submodule.clone(),
            git_dir: parent.join(".git/modules/vendor/sub"),
            common_dir: parent.join(".git/modules/vendor/sub"),
            parent_stack: vec![parent.clone()],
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
        changes: Vec::new(),
        stashes: Vec::new(),
        worktrees: vec![githunk_git_core::WorktreeInfo {
            path: submodule,
            branch: Some("main".to_owned()),
            is_main: true,
            is_current: true,
            uncommitted_changes: 0,
            ahead: 0,
            behind: 0,
        }],
        submodules: Vec::new(),
        initialized_submodules: Vec::new(),
        refs_fingerprint: 0,
        sidebar_fingerprint: 0,
        remote_and_tag_refs_stamp: None,
    };
    tab.apply_snapshot(sub_snapshot);
    assert_eq!(GitHunk::persisted_tab_path_fast(&tab), parent);
}

#[gpui_kit::test]
fn waking_parked_submodule_tab_preserves_parent_stack_and_root_identity(
    cx: &mut gpui_kit::TestAppContext,
) {
    let parent = test_repo();
    let submodule = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.open_repository(parent.path.clone(), cx);
    });
    cx.run_until_parked();

    let tab_id = app.read_with(cx, |app, cx| {
        app.active_tab().expect("active tab").read(cx).id
    });

    // Simulate entering a submodule and parking the tab when switching away.
    app.update(cx, |app, cx| {
        let tab = app.repository_tab(tab_id, cx).expect("repo tab");
        tab.update(cx, |tab, _| {
            assert!(tab.begin_context_switch(submodule.path.clone(), vec![parent.path.clone()],));
            tab.park();
        });
        app.tab_state.restored_tabs.insert(tab_id);
        app.start_repository_load(tab_id, submodule.path.clone(), false, cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    app.read_with(cx, |app, cx| {
        let tab = app.repository_tab(tab_id, cx).expect("repo tab").read(cx);
        assert_eq!(tab.parent_stack, vec![parent.path.clone()]);
        assert_eq!(
            tab.snapshot
                .as_ref()
                .expect("reloaded snapshot")
                .context
                .parent_stack,
            vec![parent.path.clone()]
        );
        assert_eq!(
            GitHunk::persisted_tab_path(tab),
            crate::workspaces::canonicalize_cached(&parent.path)
        );
        assert_eq!(
            tab.repo_name(),
            parent
                .path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string()
        );
    });
}

#[gpui_kit::test]
fn titlebar_nprogress_renders_for_branch_switch_refresh_pull_and_push(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("toolbar-busy-indicator").is_none());
    assert!(
        cx.debug_bounds("titlebar-nprogress-bar").is_none(),
        "titlebar progress bar has been removed in favor of status-bar pet"
    );
    assert!(cx.debug_bounds("titlebar-nprogress-pet").is_none());
    assert!(cx.debug_bounds("titlebar-nprogress-spinner").is_none());
    app.read_with(cx, |app, _| {
        assert!(
            !app.last_plugin_runtime_sync
                .as_ref()
                .is_some_and(|s| s.fast.is_busy)
        );
    });
    let settings_before = cx.update(|window, _| window.find("titlebar-settings").bounds());

    // 1. Branch switch (tab.busy) switches status-bar pet into Busy motion without shifting settings.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active repository tab");
        tab.update(cx, |tab, cx| {
            tab.busy = Some("Switching branch…".to_owned());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("toolbar-busy-indicator").is_none());
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    app.read_with(cx, |app, _| {
        assert!(
            app.last_plugin_runtime_sync
                .as_ref()
                .is_some_and(|s| s.fast.is_busy)
        );
    });
    let settings_during = cx.update(|window, _| window.find("titlebar-settings").bounds());
    assert_eq!(
        settings_during, settings_before,
        "settings button bounds must not shift when busy activates"
    );

    // 2. Completing operation returns pet to non-busy motion.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active repository tab");
        tab.update(cx, |tab, cx| {
            tab.busy = None;
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, _| {
        assert!(
            !app.last_plugin_runtime_sync
                .as_ref()
                .is_some_and(|s| s.fast.is_busy)
        );
    });

    // 3. Background/automatic refreshing alone does NOT trigger busy motion.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active repository tab");
        tab.update(cx, |tab, cx| {
            tab.refreshing = true;
            tab.manual_refreshing = false;
            tab.busy = None;
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, _| {
        assert!(
            !app.last_plugin_runtime_sync
                .as_ref()
                .is_some_and(|s| s.fast.is_busy)
        );
    });
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active repository tab");
        tab.update(cx, |tab, cx| {
            tab.refreshing = false;
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // 4. Manual refreshing, Pull, and Push activate pet busy motion.
    for (op, busy_label, manual_refreshing) in [
        (None, None, true),
        (
            Some(crate::state::repo_tab::ActiveToolbarOperation::Pull),
            Some("Pulling…"),
            false,
        ),
        (
            Some(crate::state::repo_tab::ActiveToolbarOperation::Push),
            Some("Pushing…"),
            false,
        ),
    ] {
        app.update(cx, |app, cx| {
            let tab = app.active_tab().expect("active repository tab");
            tab.update(cx, |tab, cx| {
                tab.active_toolbar_op = op;
                tab.busy = busy_label.map(str::to_owned);
                tab.refreshing = manual_refreshing;
                tab.manual_refreshing = manual_refreshing;
                cx.notify();
            });
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
        app.read_with(cx, |app, _| {
            assert!(
                app.last_plugin_runtime_sync
                    .as_ref()
                    .is_some_and(|s| s.fast.is_busy)
            );
        });

        app.update(cx, |app, cx| {
            let tab = app.active_tab().expect("active repository tab");
            tab.update(cx, |tab, cx| {
                tab.active_toolbar_op = None;
                tab.busy = None;
                tab.refreshing = false;
                tab.manual_refreshing = false;
                cx.notify();
            });
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        app.read_with(cx, |app, _| {
            assert!(
                !app.last_plugin_runtime_sync
                    .as_ref()
                    .is_some_and(|s| s.fast.is_busy)
            );
        });
    }
}

#[gpui_kit::test]
fn settings_page_opens_cleanly_without_group_box_outlines(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
        app.open_settings(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    assert!(cx.debug_bounds("settings-page").is_some());
    assert!(cx.update(|window, _| window.try_find("settings-language-en").is_some()));

    // Switch to Appearance page (page_ix = 1) and verify unified theme controls render.
    app.update(cx, |app, cx| {
        if let Some(state) = &app.settings_form.settings_view_state {
            state.update(cx, |state, cx| {
                state.set_selected_index(
                    gpui_kit::component::setting::SelectIndex {
                        page_ix: 1,
                        group_ix: None,
                    },
                    cx,
                );
            });
        }
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    assert!(cx.update(|window, _| window.try_find("settings-theme-system").is_some()));
    assert!(cx.update(|window, _| window.try_find("settings-theme-chip-Dark Modern").is_some()));
}

#[gpui_kit::test]
fn titlebar_nprogress_keeps_workspace_group_underline_and_tab_border(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
        app.settings_form.settings.tab_bar_display_mode =
            crate::settings::TabBarDisplayMode::WorkspaceGroups;
        app.tab_state.workspaces.create_workspace_with(
            "Group A".to_owned(),
            crate::workspaces::WorkspaceColor::Blue,
            None,
            vec![repo.path.clone()],
            crate::workspaces::canonicalize_cached,
        );
        app.tab_state.workspaces.create_workspace(
            "Group B".to_owned(),
            crate::workspaces::WorkspaceColor::Green,
            None,
            vec![PathBuf::from("/tmp/other-workspace-repo")],
        );
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(
        cx.debug_bounds("tabbar-ws-group-underline").is_some(),
        "workspace group underline renders while idle"
    );
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());

    app.update(cx, |app, cx| {
        if let Some(tab) = app.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.busy = Some("Fetching…".to_owned());
                cx.notify();
            });
        }
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    assert!(
        cx.debug_bounds("tabbar-ws-group-underline").is_some(),
        "workspace group underline stays visible while busy"
    );
    app.read_with(cx, |app, _| {
        assert!(
            app.last_plugin_runtime_sync
                .as_ref()
                .is_some_and(|s| s.fast.is_busy)
        );
    });

    app.update(cx, |app, cx| {
        if let Some(tab) = app.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.busy = None;
                cx.notify();
            });
        }
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    assert!(cx.debug_bounds("tabbar-ws-group-underline").is_some());
    app.read_with(cx, |app, _| {
        assert!(
            !app.last_plugin_runtime_sync
                .as_ref()
                .is_some_and(|s| s.fast.is_busy)
        );
    });
}

#[gpui_kit::test]
fn collapsed_workspace_pill_stays_vertically_centered_in_titlebar(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    let ws_id = app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
        app.settings_form.settings.tab_bar_display_mode =
            crate::settings::TabBarDisplayMode::WorkspaceGroups;
        let ws_id = app.tab_state.workspaces.create_workspace_with(
            "Group A".to_owned(),
            crate::workspaces::WorkspaceColor::Blue,
            None,
            vec![repo.path.clone()],
            crate::workspaces::canonicalize_cached,
        );
        app.tab_state.workspaces.create_workspace(
            "Group B".to_owned(),
            crate::workspaces::WorkspaceColor::Green,
            None,
            vec![PathBuf::from("/tmp/other-workspace-repo")],
        );
        cx.notify();
        ws_id
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let expanded_bounds = cx
        .debug_bounds("tabbar-ws-group-pill")
        .expect("expanded workspace pill bounds");

    app.update(cx, |app, cx| {
        app.toggle_workspace_tabbar_collapsed(&ws_id, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let collapsed_bounds = cx
        .debug_bounds("tabbar-ws-group-pill")
        .expect("collapsed workspace pill bounds");
    assert_eq!(
        collapsed_bounds.origin.y, expanded_bounds.origin.y,
        "collapsed workspace pill should stay vertically centered at the same Y as when expanded"
    );
    assert_eq!(
        collapsed_bounds.size.height, expanded_bounds.size.height,
        "collapsed workspace pill height should match expanded pill height"
    );
}

#[gpui_kit::test]
fn workspace_group_tags_stick_to_left_and_right_edges_while_scrolling(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let paths: Vec<PathBuf> = (1..=9)
        .map(|i| PathBuf::from(format!("/repos/sticky-ws/repo-long-name-{i}")))
        .collect();
    let (ws1_id, ws2_id, ws3_id) = app.update(cx, |app, cx| {
        app.settings_form.settings.tab_bar_display_mode =
            crate::settings::TabBarDisplayMode::WorkspaceGroups;
        for (offset, path) in paths.iter().enumerate() {
            let id = offset as u64 + 2;
            let repository = cx.new(|_| RepoTab::new(id, path.clone()));
            app.push_test_repository_tab(id, repository, cx);
            app.tab_state.restored_tabs.insert(id);
        }
        app.tab_state.next_tab_id = paths.len() as u64 + 2;
        let ws1_id = app.tab_state.workspaces.create_workspace_with(
            "Alpha".to_owned(),
            crate::workspaces::WorkspaceColor::Blue,
            None,
            vec![
                repo.path.clone(),
                paths[0].clone(),
                paths[1].clone(),
                paths[2].clone(),
            ],
            crate::workspaces::canonicalize_cached,
        );
        let ws2_id = app.tab_state.workspaces.create_workspace(
            "Beta".to_owned(),
            crate::workspaces::WorkspaceColor::Green,
            None,
            vec![paths[3].clone(), paths[4].clone(), paths[5].clone()],
        );
        let ws3_id = app.tab_state.workspaces.create_workspace(
            "Gamma".to_owned(),
            crate::workspaces::WorkspaceColor::Orange,
            None,
            vec![paths[6].clone(), paths[7].clone(), paths[8].clone()],
        );
        cx.notify();
        (ws1_id, ws2_id, ws3_id)
    });
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    let ws1_selector: &'static str =
        Box::leak(format!("tabbar-ws-group-pill:{ws1_id}").into_boxed_str());
    let ws2_selector: &'static str =
        Box::leak(format!("tabbar-ws-group-pill:{ws2_id}").into_boxed_str());
    let ws3_selector: &'static str =
        Box::leak(format!("tabbar-ws-group-pill:{ws3_id}").into_boxed_str());

    let viewport = with_app(cx, |cx| {
        gpui_kit::base::ScrollbarHandle::viewport_bounds(&app.read(cx).tab_state.tab_bar_scroll)
    });
    let content = with_app(cx, |cx| {
        gpui_kit::base::ScrollbarHandle::content_size(&app.read(cx).tab_state.tab_bar_scroll)
    });
    assert!(
        content.width > viewport.size.width + gpui_kit::px(200.0),
        "grouped tabs should overflow horizontally: content={content:?}, viewport={viewport:?}"
    );

    // At scroll=0, Alpha is on the left, while Beta & Gamma (naturally off-screen right)
    // must stick inside the right edge in order without overlapping.
    let p1_initial = cx
        .debug_bounds(ws1_selector)
        .expect("Alpha pill bounds at initial scroll");
    let p2_initial = cx
        .debug_bounds(ws2_selector)
        .expect("Beta pill bounds at initial scroll");
    let p3_initial = cx
        .debug_bounds(ws3_selector)
        .expect("Gamma pill bounds at initial scroll");
    assert!(
        p1_initial.left() >= viewport.left() - gpui_kit::px(0.5),
        "Alpha stays within left viewport edge: pill={p1_initial:?}, viewport={viewport:?}"
    );
    assert!(
        p3_initial.right() <= viewport.right() + gpui_kit::px(0.5)
            && p3_initial.right() >= viewport.right() - gpui_kit::px(1.5),
        "Gamma sticks flush to right viewport edge: pill={p3_initial:?}, viewport={viewport:?}"
    );
    assert!(
        p2_initial.right() < p3_initial.left(),
        "Beta stacks cleanly to the left of Gamma on the right edge: p2={p2_initial:?}, p3={p3_initial:?}"
    );
    assert!(
        p2_initial.left() >= viewport.left(),
        "Beta remains visible inside viewport: p2={p2_initial:?}, viewport={viewport:?}"
    );

    // Scroll right past Alpha and Beta: both Alpha and Beta stick on the left edge in order.
    let max_offset = (content.width - viewport.size.width).max(gpui_kit::px(0.0));
    app.update(cx, |app, cx| {
        app.tab_state
            .tab_bar_scroll
            .set_offset(gpui_kit::point(-max_offset, gpui_kit::px(0.0)));
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    let p1_scrolled = cx
        .debug_bounds(ws1_selector)
        .expect("Alpha pill bounds after scroll");
    let p2_scrolled = cx
        .debug_bounds(ws2_selector)
        .expect("Beta pill bounds after scroll");
    let p3_scrolled = cx
        .debug_bounds(ws3_selector)
        .expect("Gamma pill bounds after scroll");
    assert!(
        (f32::from(p1_scrolled.left()) - f32::from(viewport.left())).abs() <= 1.0,
        "Alpha sticks flush to left viewport edge: p1={p1_scrolled:?}, viewport={viewport:?}"
    );
    assert!(
        p2_scrolled.left() > p1_scrolled.right(),
        "Beta stacks cleanly to the right of Alpha on the left edge: p1={p1_scrolled:?}, p2={p2_scrolled:?}"
    );
    assert!(
        p3_scrolled.left() > p2_scrolled.right()
            && p3_scrolled.right() <= viewport.right() + gpui_kit::px(0.5),
        "Gamma stays visible inside viewport without overlapping Beta: p2={p2_scrolled:?}, p3={p3_scrolled:?}, viewport={viewport:?}"
    );

    // Clicking a left-stuck workspace tag jumps the tab bar back to it without collapsing;
    // clicking it again once in its natural position toggles its collapsed state.
    cx.simulate_click(p1_scrolled.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let ws1 = app_ref
            .tab_state
            .workspaces
            .workspaces()
            .iter()
            .find(|w| w.id == ws1_id)
            .expect("Alpha workspace");
        assert!(
            !ws1.collapsed_in_tabbar,
            "clicking left-stuck Alpha pill should jump to it instead of collapsing"
        );
        assert!(
            app_ref.tab_state.tab_bar_scroll.offset().x > -max_offset,
            "clicking left-stuck Alpha pill should scroll back toward Alpha"
        );
    });

    let p1_natural = cx
        .debug_bounds(ws1_selector)
        .expect("Alpha pill bounds after jump");
    cx.simulate_click(p1_natural.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    with_app(cx, |cx| {
        let ws1 = app
            .read(cx)
            .tab_state
            .workspaces
            .workspaces()
            .iter()
            .find(|w| w.id == ws1_id)
            .expect("Alpha workspace");
        assert!(
            ws1.collapsed_in_tabbar,
            "clicking Alpha pill at its natural position should collapse its group"
        );
    });
}

#[gpui_kit::test]
fn switch_tab_follows_workspace_group_visual_order_and_skips_hidden_tabs(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo1 = test_repo();
    let (app, cx) = mount_repo(cx, &repo1);
    let path2 = PathBuf::from("/repos/order-test/repo-two");
    let path3 = PathBuf::from("/repos/order-test/repo-three");

    app.update(cx, |app, cx| {
        app.settings_form.settings.tab_bar_display_mode =
            crate::settings::TabBarDisplayMode::WorkspaceGroups;
        let tab2 = cx.new(|_| RepoTab::new(2, path2.clone()));
        let tab3 = cx.new(|_| RepoTab::new(3, path3.clone()));
        app.push_test_repository_tab(2, tab2, cx);
        app.push_test_repository_tab(3, tab3, cx);
        app.tab_state.restored_tabs.insert(2);
        app.tab_state.restored_tabs.insert(3);
        app.tab_state.next_tab_id = 4;

        app.tab_state.workspaces.create_workspace_with(
            "Alpha".to_owned(),
            crate::workspaces::WorkspaceColor::Blue,
            None,
            vec![repo1.path.clone(), path3.clone()],
            crate::workspaces::canonicalize_cached,
        );
        app.tab_state.workspaces.create_workspace(
            "Beta".to_owned(),
            crate::workspaces::WorkspaceColor::Green,
            None,
            vec![path2.clone()],
        );
        app.open_hub(cx);
        app.open_settings(cx);
        app.activate_app_tab(0, cx);
    });

    app.update(cx, |app, cx| {
        app.settings_form.settings.dock.tab_bar_placement =
            crate::settings::TabBarPlacement::Top;
        app.switch_tab(1, cx);
        assert_eq!(app.active_tab().map(|t| t.read(cx).id), Some(3));
        app.switch_tab(1, cx);
        assert_eq!(app.active_tab().map(|t| t.read(cx).id), Some(2));
        app.switch_tab(1, cx);
        assert_eq!(
            app.tab_state
                .active_tab
                .and_then(|idx| app.tab_state.tabs.get(idx))
                .map(|t| t.id.clone()),
            Some(crate::shell::AppTabId::Settings)
        );
        app.switch_tab(1, cx);
        assert_eq!(app.active_tab().map(|t| t.read(cx).id), Some(1));

        app.settings_form.settings.dock.tab_bar_placement =
            crate::settings::TabBarPlacement::SidebarStandalone;
        app.switch_tab(-1, cx);
        assert_eq!(app.active_tab().map(|t| t.read(cx).id), Some(2));
    });
}

#[gpui_kit::test]
fn clicking_outside_keymap_recorder_cancels_recording(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    app.update(cx, |app, cx| {
        app.open_settings(cx);
        app.settings_form.recording_keymap_action = Some("git.refresh".to_owned());
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let bounds = cx.debug_bounds("settings-page").expect("settings bounds");
    cx.simulate_click(
        gpui_kit::point(
            bounds.origin.x + gpui_kit::px(8.0),
            bounds.origin.y + gpui_kit::px(8.0),
        ),
        gpui_kit::Modifiers::default(),
    );
    cx.run_until_parked();

    with_app(cx, |cx| {
        assert_eq!(app.read(cx).settings_form.recording_keymap_action, None);
    });
}
