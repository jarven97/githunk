use super::super::*;

pub(super) fn run_startup_repository_load(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let repo_path =
        githunk_platform::canonicalize_path(&repo.path).expect("canonical startup repository");
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    let record_path = std::env::temp_dir().join(format!(
        "githunk-startup-recent-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    app.update(cx, |app, cx| {
        app.tab_state.workspaces_path = Some(record_path.clone());
        app.open_repository(repo.path.clone(), cx);
    });
    // The load paints the tab from the refs and only then reads the
    // working tree, so it takes two rounds of the executor to settle.
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.tab_state.tabs.len(), 1);
        let tab = app.active_tab().expect("startup repository tab");
        let tab = tab.read(cx);
        assert!(tab.snapshot.is_some());
        assert!(
            tab.history()
                .is_some_and(|history| !history.commits.is_empty())
        );
        // The fixture is smaller than the first page, so the page already
        // is the complete history and the load session must be closed
        // without a second full walk.
        assert!(!tab.history_loading());
    });
    let saved = crate::workspaces::load(&record_path);
    assert!(saved.repository_paths().contains(&repo_path));
    fs::remove_file(record_path).expect("remove startup recent repository record");
}

pub(super) fn run_recent_repository_restore(cx: &mut gpui_kit::TestAppContext) {
    let first = test_repo();
    let second = test_repo();
    let first_path =
        githunk_platform::canonicalize_path(&first.path).expect("canonical first repository");
    let second_path =
        githunk_platform::canonicalize_path(&second.path).expect("canonical second repository");
    let missing = std::env::temp_dir().join(format!(
        "githunk-missing-repo-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    let record_path = std::env::temp_dir().join(format!(
        "githunk-restore-recent-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    let mut record = crate::workspaces::WorkspaceStore::default();
    let id1 = record.record_repository(&first_path, Some("repo-1"));
    let id2 = record.record_repository(&second_path, Some("repo-2"));
    let id_missing = record.record_repository(&missing, Some("repo-missing"));
    record.set_session_tabs(vec![id1.clone(), id2, id_missing], Some(id1.clone()));
    crate::workspaces::save(&record_path, &record).expect("save workspaces fixture");

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.tab_state.workspaces_path = Some(record_path.clone());
        app.tab_state.workspaces = crate::workspaces::load(&record_path);
        app.restore_repositories(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.repository_tabs().count(), 2);
        let active = app.active_tab().expect("restored active repository");
        assert_eq!(active.read(cx).active_worktree, first_path);
    });
    let saved = crate::workspaces::load(&record_path);
    assert!(!saved.repository_paths().contains(&missing));
    assert!(saved.repository_paths().contains(&first_path));
    assert!(saved.repository_paths().contains(&second_path));
    assert_eq!(saved.active_tab_id(), Some(id1.as_str()));
    fs::remove_file(record_path).expect("remove restored repository record");
}

pub(super) fn run_three_column_dragging_only_resizes_the_adjacent_column(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let (_, cx) = mount_repo(cx, &repo);
    let sidebar_before = width(cx, "workspace-sidebar");
    let center_before = width(cx, "workspace-center");
    let inspector_before = width(cx, "workspace-inspector");
    let sidebar = cx.debug_bounds("workspace-sidebar").unwrap();
    let sidebar_seam = gpui_kit::point(sidebar.right() - gpui_kit::px(1.), sidebar.center().y);
    drag(cx, sidebar_seam, gpui_kit::px(41.0));
    assert!((width(cx, "workspace-sidebar") - sidebar_before - 40.0).abs() < 1.0);
    assert!((width(cx, "workspace-center") - center_before + 40.0).abs() < 1.0);
    assert!((width(cx, "workspace-inspector") - inspector_before).abs() < 1.0);

    let sidebar_after_left_drag = width(cx, "workspace-sidebar");
    let center_after_left_drag = width(cx, "workspace-center");
    let inspector = cx.debug_bounds("workspace-inspector").unwrap();
    drag(cx, inspector.left_center(), gpui_kit::px(-30.0));
    assert!((width(cx, "workspace-sidebar") - sidebar_after_left_drag).abs() < 1.0);
    assert!(
        (width(cx, "workspace-center") - center_after_left_drag + 30.0).abs() < 1.0,
        "center before={center_after_left_drag}, after={}, inspector before={inspector_before}, after={}",
        width(cx, "workspace-center"),
        width(cx, "workspace-inspector")
    );
    let inspector_after_right_drag = width(cx, "workspace-inspector");
    assert!(
        (inspector_after_right_drag - inspector_before - 30.0).abs() < 1.0,
        "inspector before={inspector_before}, after={inspector_after_right_drag}"
    );

    let sidebar = cx.debug_bounds("workspace-sidebar").unwrap();
    let sidebar_seam = gpui_kit::point(sidebar.right() - gpui_kit::px(1.), sidebar.center().y);
    let rem_size = cx.update(|window, _| window.rem_size());
    let sidebar_max = f32::from(rems(24.).to_pixels(rem_size));
    drag(cx, sidebar_seam, gpui_kit::px(1000.0));
    let sidebar_at_max = width(cx, "workspace-sidebar");
    let inspector_at_max = width(cx, "workspace-inspector");
    assert_eq!(sidebar_at_max, sidebar_max);
    assert_eq!(inspector_at_max, inspector_after_right_drag);

    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1420.), gpui_kit::px(840.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(width(cx, "workspace-sidebar"), sidebar_at_max);
    assert_eq!(width(cx, "workspace-inspector"), inspector_at_max);
}

pub(super) fn run_hub_and_settings_tabs(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.update(|window, cx| window.click("titlebar-add-repository", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Hub);
        assert!(app.active_tab().is_none());
        assert_eq!(
            app.tab_state
                .tabs
                .iter()
                .filter(|tab| tab.id == AppTabId::Hub)
                .count(),
            1
        );
    });
    assert!(cx.debug_bounds("hub").is_some());
    assert!(cx.debug_bounds("app-command-toolbar").is_none());

    cx.update(|window, cx| window.click("titlebar-settings", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Settings);
        assert!(app.active_tab().is_none());
        assert_eq!(
            app.tab_state
                .tabs
                .iter()
                .filter(|tab| tab.id == AppTabId::Settings)
                .count(),
            1
        );
    });
    assert!(cx.debug_bounds("settings-page").is_some());
    assert!(cx.debug_bounds("hub").is_none());
    assert!(cx.debug_bounds("app-command-toolbar").is_none());

    cx.update(|window, cx| window.click(("close-app-tab", AppTabId::Settings.key()), cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        assert_eq!(app.read(cx).active_app_tab().unwrap().id, AppTabId::Hub);
    });

    cx.update(|window, cx| window.click("titlebar-settings", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.click(("repo-tab", 1_u64), cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.click("titlebar-settings", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.click(("close-app-tab", AppTabId::Settings.key()), cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(1));
        assert!(app.active_tab().is_some());
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("app-command-toolbar").is_some());

    cx.update(|window, cx| window.click("titlebar-add-repository", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.click("titlebar-settings", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.click("titlebar-add-repository", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Hub);
        assert_eq!(
            app.tab_state.tool_return_tabs.get(&AppTabId::Hub),
            Some(&AppTabId::Settings)
        );
        assert!(
            !app.tab_state
                .tool_return_tabs
                .contains_key(&AppTabId::Settings)
        );
    });

    // The pinned Workspaces tab on the far left cannot be closed.
    assert!(cx.update(|window, _| {
        window
            .try_find(("close-app-tab", AppTabId::Hub.key()))
            .is_none()
    }));
    cx.update(|window, cx| window.render_frame(cx));
    let settings_tab_bounds =
        cx.update(|window, _| window.find(("tool-tab", AppTabId::Settings.key())).bounds());
    cx.simulate_mouse_move(
        settings_tab_bounds.center(),
        None,
        gpui_kit::Modifiers::default(),
    );
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|window, cx| window.click(("close-app-tab", AppTabId::Settings.key()), cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.click(("repo-tab", 1_u64), cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(1));
    });
}

pub(super) fn run_empty_startup_and_last_repository_close(cx: &mut gpui_kit::TestAppContext) {
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| app.show_initial_hub(cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Hub);
        assert!(app.repository_tabs().next().is_none());
    });
    assert!(cx.debug_bounds("hub").is_some());
    assert!(cx.debug_bounds("commit-history-view").is_none());
    assert!(cx.debug_bounds("close-hub-tab").is_none());

    let repo = test_repo();
    let path = repo.snapshot.context.work_dir.clone();
    app.update(cx, |app, cx| {
        app.open_repository(path.clone(), cx);
    });
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let index = app
            .app_tab_index(AppTabId::Repository(1))
            .expect("repository tab");
        app.close_tab(index, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Hub);
        assert!(app.repository_tabs().next().is_none());
        assert!(app.tab_state.workspaces.repository_paths().contains(&path));
        assert!(app.file_tree_diff.file_tree_revision.is_none());
        assert!(app.file_tree_diff.commit_file_tree_revision.is_none());
    });
}

pub(super) fn run_settings_persist_and_apply(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let path = std::env::temp_dir().join(format!(
        "githunk-settings-ui-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    app.update(cx, |app, _| {
        app.settings_form.settings_path = Some(path.clone())
    });
    cx.update(|window, cx| window.click("titlebar-settings", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|window, cx| window.click("settings-language-en", cx));
    cx.run_until_parked();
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
    cx.update(|window, cx| window.click("settings-theme-light", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(
            app.settings_form.settings.theme,
            crate::settings::ThemePreference::Light
        );
        assert_eq!(
            app.settings_form.settings.language,
            crate::settings::LanguagePreference::English
        );
    });
    let saved = crate::settings::AppSettings::load(&path);
    assert_eq!(saved.theme, crate::settings::ThemePreference::Light);
    assert_eq!(saved.language, crate::settings::LanguagePreference::English);
    fs::remove_file(path).expect("remove settings fixture");
}

pub(super) fn run_restore_does_not_steal_user_focus(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let mut record = crate::workspaces::WorkspaceStore::default();
    let id1 = record.record_repository(&repo.path, Some("repo-1"));
    record.set_session_tabs(vec![id1.clone()], Some(id1));
    let record_path = std::env::temp_dir().join(format!(
        "githunk-restore-focus-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    crate::workspaces::save(&record_path, &record).expect("save restore focus fixture");
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        app.tab_state.workspaces_path = Some(record_path.clone());
        app.tab_state.workspaces = crate::workspaces::load(&record_path);
        app.restore_repositories(cx);
        app.open_settings(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Settings);
        assert_eq!(app.repository_tabs().count(), 1);
    });
    fs::remove_file(record_path).expect("remove restore focus record");
}

pub(super) fn run_failed_restore_shows_hub(cx: &mut gpui_kit::TestAppContext) {
    let missing = std::env::temp_dir().join(format!(
        "githunk-missing-restore-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    let mut record = crate::workspaces::WorkspaceStore::default();
    let id_missing = record.record_repository(&missing, Some("repo-missing"));
    record.set_session_tabs(vec![id_missing.clone()], Some(id_missing));
    let record_path = std::env::temp_dir().join(format!(
        "githunk-failed-restore-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    crate::workspaces::save(&record_path, &record).expect("save failed restore fixture");
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        app.tab_state.workspaces_path = Some(record_path.clone());
        app.tab_state.workspaces = crate::workspaces::load(&record_path);
        app.restore_repositories(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Hub);
        assert!(app.repository_tabs().next().is_none());
        assert!(app.tab_state.last_active_repository.is_none());
    });
    let saved = crate::workspaces::load(&record_path);
    assert!(saved.repository_paths().is_empty());
    assert_eq!(saved.active_tab_id(), Some(crate::workspaces::HUB_TAB_ID));
    fs::remove_file(record_path).expect("remove failed restore record");
}

pub(super) fn run_failed_restore_keeps_existing_path(cx: &mut gpui_kit::TestAppContext) {
    let existing = std::env::temp_dir().join(format!(
        "githunk-existing-restore-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&existing).expect("create existing restore directory");
    let existing = githunk_platform::canonicalize_path(&existing)
        .expect("canonicalize existing restore directory");
    let mut record = crate::workspaces::WorkspaceStore::default();
    let id_existing = record.record_repository(&existing, Some("repo-existing"));
    record.set_session_tabs(vec![id_existing.clone()], Some(id_existing));
    let record_path = std::env::temp_dir().join(format!(
        "githunk-existing-restore-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    crate::workspaces::save(&record_path, &record).expect("save existing restore fixture");
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        app.tab_state.workspaces_path = Some(record_path.clone());
        app.tab_state.workspaces = crate::workspaces::load(&record_path);
        app.restore_repositories(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Hub);
        assert!(app.repository_tabs().next().is_none());
        assert_eq!(
            app.tab_state.workspaces.repository_paths(),
            vec![existing.clone()]
        );
        assert_eq!(app.tab_state.last_active_repository, Some(existing.clone()));
    });
    let saved = crate::workspaces::load(&record_path);
    assert_eq!(saved.repository_paths(), vec![existing.clone()]);
    fs::remove_file(record_path).expect("remove existing restore record");
    fs::remove_dir_all(existing).expect("remove existing restore directory");
}

pub(super) fn run_restore_preserves_preselected_tool_tab(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let restored_path = repo.snapshot.context.work_dir.clone();
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        let id = app
            .tab_state
            .workspaces
            .record_repository(&restored_path, Some("repo-restored"));
        app.tab_state
            .workspaces
            .set_session_tabs(vec![id.clone()], Some(id));
        app.open_settings(cx);
        app.restore_repositories(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Settings);
        assert_eq!(app.repository_tabs().count(), 1);
        assert!(
            app.tab_state
                .workspaces
                .repository_paths()
                .contains(&restored_path)
        );
    });
}

pub(super) fn run_restore_keeps_repository_closed_while_loading(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let restored_path = repo.snapshot.context.work_dir.clone();
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        let id = app
            .tab_state
            .workspaces
            .record_repository(&restored_path, Some("repo-restored"));
        app.tab_state
            .workspaces
            .set_session_tabs(vec![id.clone()], Some(id));
        app.restore_repositories(cx);
        let index = app
            .app_tab_index(AppTabId::Repository(1))
            .expect("restored repository tab");
        app.close_tab(index, cx);
    });
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Hub);
        assert!(app.repository_tabs().next().is_none());
        assert_eq!(
            app.tab_state.workspaces.repository_paths(),
            vec![restored_path.clone()]
        );
    });
}

pub(super) fn run_restore_preserves_user_selected_repository(cx: &mut gpui_kit::TestAppContext) {
    let first = test_repo();
    let second = test_repo();
    let first_path = first.snapshot.context.work_dir.clone();
    let second_path = second.snapshot.context.work_dir.clone();
    let (app, cx) = mount_empty(cx);
    let id2 = app.update(cx, |app, cx| {
        let id1 = app
            .tab_state
            .workspaces
            .record_repository(&first_path, Some("repo-1"));
        let id2 = app
            .tab_state
            .workspaces
            .record_repository(&second_path, Some("repo-2"));
        app.tab_state
            .workspaces
            .set_session_tabs(vec![id1.clone(), id2.clone()], Some(id1));
        app.restore_repositories(cx);
        // The user picks the other restored tab while the recorded one is
        // still loading.
        let index = app
            .app_tab_index(AppTabId::Repository(2))
            .expect("second restored repository tab");
        app.activate_app_tab(index, cx);
        id2
    });
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(2));
        assert_eq!(app.tab_state.workspaces.active_tab_id(), Some(id2.as_str()));
    });
}

/// Startup used to show the welcome page and swap it for the repository tab
/// once the snapshot was ready, which read as a second, unexplained load.
pub(super) fn run_restore_shows_the_repository_immediately(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let restored_path = repo.snapshot.context.work_dir.clone();
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        let id = app
            .tab_state
            .workspaces
            .record_repository(&restored_path, Some("repo-restored"));
        app.tab_state
            .workspaces
            .set_session_tabs(vec![id.clone()], Some(id));
        app.restore_repositories(cx);
    });

    // Before the snapshot lands the tab is already the active view, and no
    // welcome page is waiting behind it.
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(app.app_tab_index(AppTabId::Hub).is_none());
        let tab = app.active_app_tab().expect("restored tab is active");
        assert_eq!(tab.id, AppTabId::Repository(1));
        let repository = tab.repository.clone().expect("repository tab");
        assert!(repository.read(cx).loading);
        assert!(repository.read(cx).snapshot.is_none());
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("hub").is_none());

    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(1));
        let tab = app
            .active_tab()
            .expect("restored tab stays active")
            .read(cx);
        assert!(!tab.loading);
        assert!(tab.snapshot.is_some());
    });
    assert!(cx.debug_bounds("hub").is_none());
}

/// Startup used to read every recorded repository up front. Only the tab
/// that is activated should cost a snapshot; the rest load on first show.
pub(super) fn run_restore_loads_only_the_active_repository(cx: &mut gpui_kit::TestAppContext) {
    let first = test_repo();
    let second = test_repo();
    let third = test_repo();
    let first_path = first.snapshot.context.work_dir.clone();
    let second_path = second.snapshot.context.work_dir.clone();
    let third_path = third.snapshot.context.work_dir.clone();
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        let id1 = app
            .tab_state
            .workspaces
            .record_repository(&first_path, Some("repo-1"));
        let id2 = app
            .tab_state
            .workspaces
            .record_repository(&second_path, Some("repo-2"));
        let id3 = app
            .tab_state
            .workspaces
            .record_repository(&third_path, Some("repo-3"));
        app.tab_state
            .workspaces
            .set_session_tabs(vec![id1, id2.clone(), id3], Some(id2));
        app.restore_repositories(cx);
    });

    // All three tabs are on screen before a single snapshot is read, and
    // only the recorded active one has a load in flight.
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.repository_tabs().count(), 3);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(2));
        let loaded = app
            .repository_tabs()
            .filter(|tab| tab.read(cx).loading)
            .map(|tab| tab.read(cx).id)
            .collect::<Vec<_>>();
        assert_eq!(loaded, vec![1, 2, 3]);
        let local_key = githunk_core::RepoOrigin::Local.connection_key();
        assert!(
            app.tab_state
                .pending_repositories
                .contains(&(local_key.clone(), second_path.clone()))
        );
        assert!(
            !app.tab_state
                .pending_repositories
                .contains(&(local_key.clone(), first_path))
        );
        assert!(
            !app.tab_state
                .pending_repositories
                .contains(&(local_key, third_path.clone()))
        );
    });

    cx.run_until_parked();
    with_app(cx, |cx| {
        let app = app.read(cx);
        let active = app.active_tab().expect("restored active tab").read(cx);
        assert!(!active.loading);
        assert!(active.snapshot.is_some());
        let untouched = app
            .repository_tabs()
            .filter(|tab| tab.read(cx).snapshot.is_none())
            .map(|tab| tab.read(cx).id)
            .collect::<Vec<_>>();
        assert_eq!(untouched, vec![1, 3]);
        // The watcher follows the tab that is on screen, not every tab.
        assert_eq!(app.watcher.watched_worktree(), Some(second_path.as_path()));
    });

    app.update(cx, |app, cx| {
        let index = app
            .app_tab_index(AppTabId::Repository(3))
            .expect("third restored tab");
        app.activate_app_tab(index, cx);
    });
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app = app.read(cx);
        let third = app
            .repository_tab(3, cx)
            .expect("third restored tab")
            .read(cx);
        assert!(!third.loading);
        assert!(third.snapshot.is_some());
        assert_eq!(app.watcher.watched_worktree(), Some(third_path.as_path()));
    });
}

pub(super) fn run_placeholder_tab_paints_skeleton_panes(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| app.open_repository(repo.path.clone(), cx));
    // Nothing has been read yet. The tab is a placeholder, and both panes
    // paint a skeleton of the content they are about to receive instead of
    // a spinner.
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("sidebar-loading").is_some());
}

pub(super) fn run_titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let titlebar = cx.update(|window, _| window.find("title-bar").bounds());
    let toolbar = cx.update(|window, _| window.find("app-toolbar").bounds());
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    let repo_tab = cx.update(|window, _| window.find(("repo-tab", tab_id)).bounds());
    assert!(repo_tab.origin.y >= titlebar.origin.y);
    assert!(repo_tab.bottom() <= titlebar.bottom());
    assert!(toolbar.origin.y >= titlebar.bottom());
    assert!((f32::from(toolbar.size.width) - f32::from(titlebar.size.width)).abs() <= 1.0);
    assert!(cx.debug_bounds("worktree-switcher").is_none());
    assert!(cx.debug_bounds("submodule-breadcrumb").is_none());
    assert!(cx.debug_bounds("branch-breadcrumb-worktree-main").is_some());
    assert!(
        cx.debug_bounds("branch-breadcrumb-worktree-linked")
            .is_none()
    );

    app.update(cx, |app, cx| {
        if let Some(tab) = app.active_tab() {
            tab.update(cx, |tab, cx| {
                if let Some(snapshot) = &mut tab.snapshot {
                    let linked_path = tab.path.join("linked-worktree");
                    snapshot.worktrees = vec![
                        githunk_git_core::WorktreeInfo {
                            path: tab.path.clone(),
                            branch: Some("main".into()),
                            is_current: false,
                            is_main: true,
                            uncommitted_changes: 0,
                            ahead: 0,
                            behind: 0,
                        },
                        githunk_git_core::WorktreeInfo {
                            path: linked_path.clone(),
                            branch: Some(snapshot.branch.clone()),
                            is_current: true,
                            is_main: false,
                            uncommitted_changes: 1,
                            ahead: 0,
                            behind: 0,
                        },
                    ];
                    snapshot.context.parent_stack.push(tab.path.clone());
                    snapshot.context.work_dir = linked_path;
                    snapshot.context.git_dir = snapshot.context.work_dir.join(".git");
                    tab.active_worktree = snapshot.context.work_dir.clone();
                }
                cx.notify();
            });
        }
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    let repo = cx
        .debug_bounds("repo-breadcrumb")
        .expect("repository breadcrumb");
    assert!(cx.debug_bounds("worktree-switcher").is_none());
    let submodule = cx
        .debug_bounds("submodule-breadcrumb")
        .expect("submodule breadcrumb");
    let branch = cx
        .debug_bounds("branch-breadcrumb")
        .expect("branch breadcrumb");
    assert!(
        cx.debug_bounds("branch-breadcrumb-worktree-linked")
            .is_some()
    );
    assert!(cx.debug_bounds("branch-breadcrumb-worktree-main").is_none());
    assert!(repo.origin.x <= submodule.origin.x);
    assert!(submodule.origin.x <= branch.origin.x);
    for action in ["pull", "push", "stash", "pop", "header-refresh", "open"] {
        assert!(
            cx.update(|window, _| window.try_find(action).is_some()),
            "{action} is in the toolbar"
        );
        let bounds = cx.update(|window, _| window.find(action).bounds());
        assert!(
            bounds.origin.y >= titlebar.bottom(),
            "{action} must be below the title bar"
        );
    }
    assert!(cx.debug_bounds("show-history").is_none());
    assert!(cx.debug_bounds("commit-history-view").is_some());
    assert!(cx.debug_bounds("diff-view").is_none());
}
