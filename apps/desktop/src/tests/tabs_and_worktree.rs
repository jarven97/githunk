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

fn run_startup_repository_load(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let repo_path = fs::canonicalize(&repo.path).expect("canonical startup repository");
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

fn run_recent_repository_restore(cx: &mut gpui_kit::TestAppContext) {
    let first = test_repo();
    let second = test_repo();
    let first_path = fs::canonicalize(&first.path).expect("canonical first repository");
    let second_path = fs::canonicalize(&second.path).expect("canonical second repository");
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

fn run_three_column_dragging_only_resizes_the_adjacent_column(cx: &mut gpui_kit::TestAppContext) {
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

fn run_hub_and_settings_tabs(cx: &mut gpui_kit::TestAppContext) {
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
    cx.update(|window, cx| window.click(("close-app-tab", AppTabId::Settings.key()), cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.click(("repo-tab", 1_u64), cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(1));
    });
}

fn run_empty_startup_and_last_repository_close(cx: &mut gpui_kit::TestAppContext) {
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

fn run_settings_persist_and_apply(cx: &mut gpui_kit::TestAppContext) {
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
    cx.update(|window, cx| window.click("settings-theme-light", cx));
    cx.update(|window, cx| window.click("settings-language-en", cx));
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

fn run_restore_does_not_steal_user_focus(cx: &mut gpui_kit::TestAppContext) {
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

fn run_failed_restore_shows_hub(cx: &mut gpui_kit::TestAppContext) {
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

fn run_failed_restore_keeps_existing_path(cx: &mut gpui_kit::TestAppContext) {
    let existing = std::env::temp_dir().join(format!(
        "githunk-existing-restore-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&existing).expect("create existing restore directory");
    let existing = fs::canonicalize(&existing).expect("canonicalize existing restore directory");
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

fn run_restore_preserves_preselected_tool_tab(cx: &mut gpui_kit::TestAppContext) {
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

fn run_restore_keeps_repository_closed_while_loading(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn repository_restore_preserves_a_preselected_settings_tab() {
    with_test_context(
        "repository_restore_preserves_a_preselected_settings_tab",
        run_restore_preserves_preselected_tool_tab,
    );
}

fn run_restore_preserves_user_selected_repository(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn repository_restore_preserves_a_user_selected_repository() {
    with_test_context(
        "repository_restore_preserves_a_user_selected_repository",
        run_restore_preserves_user_selected_repository,
    );
}

/// Startup used to show the welcome page and swap it for the repository tab
/// once the snapshot was ready, which read as a second, unexplained load.
fn run_restore_shows_the_repository_immediately(cx: &mut gpui_kit::TestAppContext) {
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
fn run_restore_loads_only_the_active_repository(cx: &mut gpui_kit::TestAppContext) {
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
        let local_key = githunk_git_types::RepoOrigin::Local.connection_key();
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

fn run_placeholder_tab_paints_skeleton_panes(cx: &mut gpui_kit::TestAppContext) {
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

fn run_titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar(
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

#[test]
fn titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar() {
    with_test_context(
        "titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar",
        run_titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar,
    );
}

fn run_repository_tabs_scroll_and_reorder(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    #[cfg(windows)]
    let paths = [
        r"C:\repos\one\shared",
        r"C:\repos\two\shared",
        r"C:\repos\three\another-long-repository-name",
        r"C:\repos\four\another-long-repository-name",
        r"C:\repos\five\project",
        r"C:\repos\six\project",
        r"C:\repos\seven\project",
    ];
    #[cfg(not(windows))]
    let paths = [
        "/repos/one/shared",
        "/repos/two/shared",
        "/repos/three/another-long-repository-name",
        "/repos/four/another-long-repository-name",
        "/repos/five/project",
        "/repos/six/project",
        "/repos/seven/project",
    ];
    app.update(cx, |app, cx| {
        for (offset, path) in paths.iter().enumerate() {
            let id = offset as u64 + 2;
            let repository = cx.new(|_| RepoTab::new(id, PathBuf::from(path)));
            app.push_test_repository_tab(id, repository, cx);
            app.tab_state.restored_tabs.insert(id);
        }
        app.tab_state.next_tab_id = paths.len() as u64 + 2;
        cx.notify();
    });
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(640.)));
    cx.run_until_parked();
    let window_size = cx.update(|window, _| window.bounds().size);
    assert_eq!(
        window_size,
        gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(640.)),
        "window size: {window_size:?}"
    );
    cx.update(|window, cx| window.render_frame(cx));
    let tab_bar_bounds = cx.update(|window, _| window.find(("repo-tab", 1_u64)).bounds());
    let root_bounds = cx.update(|window, _| window.find("title-bar").bounds());
    assert_eq!(
        tab_bar_bounds.origin.y,
        root_bounds.origin.y + gpui_kit::px(3.0)
    );
    assert_eq!(tab_bar_bounds.size.height, gpui_kit::px(36.0));
    let tab_close_bounds = cx.update(|window, _| window.find(("close-app-tab", 1_u64)).bounds());
    assert!(
        tab_close_bounds.right() - tab_bar_bounds.left() >= gpui_kit::px(120.0),
        "repo tab should have comfortable minimum width: label={tab_bar_bounds:?}, close={tab_close_bounds:?}"
    );

    let viewport = cx.update(|window, _| window.find("title-bar").bounds());
    let last = cx.update(|window, _| window.find(("repo-tab", 8_u64)).bounds());
    assert!(
        last.right() > viewport.right(),
        "tabs overflow horizontally: viewport={viewport:?}, last={last:?}, window={window_size:?}"
    );
    let duplicate_label =
        cx.update(|window, _| window.find(("repo-tab", 2_u64)).label().map(str::to_owned));
    let expected_duplicate_label = format!("shared (one): {}", paths[0]);
    assert_eq!(
        duplicate_label.as_deref(),
        Some(expected_duplicate_label.as_str())
    );

    let scroll_target = with_app(cx, |cx| {
        gpui_kit::base::ScrollbarHandle::viewport_bounds(&app.read(cx).tab_state.tab_bar_scroll)
    });
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: scroll_target.center(),
        delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -8.0)),
        ..Default::default()
    });
    cx.run_until_parked();
    with_app(cx, |cx| {
        let handle = &app.read(cx).tab_state.tab_bar_scroll;
        assert!(
            handle.offset().x < gpui_kit::px(0.0),
            "vertical wheel scrolls the tab strip horizontally: offset={:?}, content={:?}, viewport={:?}",
            handle.offset(),
            gpui_kit::base::ScrollbarHandle::content_size(handle),
            gpui_kit::base::ScrollbarHandle::viewport_bounds(handle)
        );
    });

    app.update(cx, |app, cx| {
        app.tab_state
            .tab_bar_scroll
            .set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)));
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.drag_to(("repo-tab", 1_u64), ("repo-tab", 2_u64), cx);
    });
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(
            app.tab_state
                .tabs
                .iter()
                .map(|tab| tab.id)
                .collect::<Vec<_>>(),
            vec![
                AppTabId::Repository(2),
                AppTabId::Repository(1),
                AppTabId::Repository(3),
                AppTabId::Repository(4),
                AppTabId::Repository(5),
                AppTabId::Repository(6),
                AppTabId::Repository(7),
                AppTabId::Repository(8),
            ]
        );
        assert_eq!(
            app.active_app_tab().map(|tab| tab.id),
            Some(AppTabId::Repository(1))
        );
    });

    cx.update(|window, cx| {
        window.render_frame(cx);
        window.drag_to(("repo-tab", 1_u64), ("repo-tab", 2_u64), cx);
    });
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.tab_state.tabs[0].id, AppTabId::Repository(1));
        assert_eq!(app.tab_state.active_tab, Some(0));
        let persisted_repo_paths: Vec<PathBuf> = app
            .tab_state
            .workspaces
            .tabs()
            .iter()
            .filter_map(|id| app.tab_state.workspaces.repo_path(id).cloned())
            .collect();
        assert_eq!(
            persisted_repo_paths,
            app.repository_tabs()
                .map(|tab| tab.read(cx).active_worktree.clone())
                .collect::<Vec<_>>()
        );
    });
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

fn run_submodule_entry_requires_double_click(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let repo = submodule_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

    cx.update(|window, cx| window.click("activity-bar-submodules", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let entry = sidebar_entry(tab_id, "Submodules", "vendor/lib");
    assert!(
        element_exists(cx, entry.clone()),
        "submodule entry is visible"
    );

    cx.update(|window, cx| window.click(entry.clone(), cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(
            app.tab_state.tabs.len(),
            1,
            "a single click must not open the submodule"
        );
        assert!(app.tab_state.open_error.is_none());
        assert!(
            app.sidebar_view.read(cx).selected_entry().is_none(),
            "a single click must not select the submodule entry"
        );
    });

    double_click_element(cx, entry);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(
            app.tab_state.tabs.len(),
            1,
            "the submodule opens in the current tab"
        );
        let tab = app.active_tab().expect("active tab");
        let tab = tab.read(cx);
        assert!(
            tab.active_worktree.ends_with("vendor/lib"),
            "the submodule becomes the active worktree"
        );
        assert_eq!(
            tab.parent_stack,
            vec![std::fs::canonicalize(&repo.path).unwrap()],
            "the parent repository stays in the breadcrumb chain"
        );
        assert_eq!(
            std::fs::canonicalize(&tab.path).unwrap(),
            std::fs::canonicalize(&repo.path).unwrap(),
            "the tab keeps the parent repository identity"
        );
    });
    assert!(cx.debug_bounds("repo-breadcrumb").is_some());
    assert!(cx.debug_bounds("submodule-breadcrumb").is_some());

    cx.update(|window, cx| window.click(("repo-crumb", tab_id), cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.tab_state.tabs.len(), 1);
        let tab = app.active_tab().expect("active tab");
        let tab = tab.read(cx);
        assert_eq!(
            tab.active_worktree,
            std::fs::canonicalize(&repo.path).unwrap()
        );
        assert!(tab.parent_stack.is_empty());
    });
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
fn default_window_size_scales_comfortably_across_displays() {
    assert_eq!(
        crate::default_window_size(None),
        gpui_kit::size(gpui_kit::px(1800.), gpui_kit::px(1080.)),
    );
    assert_eq!(
        crate::default_window_size(Some(gpui_kit::size(
            gpui_kit::px(1512.),
            gpui_kit::px(944.),
        ))),
        gpui_kit::size(gpui_kit::px(1512.), gpui_kit::px(944.)),
    );
    assert_eq!(
        crate::default_window_size(Some(gpui_kit::size(
            gpui_kit::px(1728.),
            gpui_kit::px(1079.),
        ))),
        gpui_kit::size(gpui_kit::px(1728.), gpui_kit::px(1060.)),
    );
    assert_eq!(
        crate::default_window_size(Some(gpui_kit::size(
            gpui_kit::px(1920.),
            gpui_kit::px(1040.),
        ))),
        gpui_kit::size(gpui_kit::px(1766.), gpui_kit::px(1040.)),
    );
    assert_eq!(
        crate::default_window_size(Some(gpui_kit::size(
            gpui_kit::px(2560.),
            gpui_kit::px(1415.),
        ))),
        gpui_kit::size(gpui_kit::px(2048.), gpui_kit::px(1240.)),
    );
}

#[test]
fn resolve_initial_window_bounds_clamps_across_monitors_and_unplugged_displays() {
    let min_size = gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.));
    let primary = gpui_kit::Bounds::new(
        gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(25.)),
        gpui_kit::size(gpui_kit::px(1512.), gpui_kit::px(944.)),
    );
    let left_secondary = gpui_kit::Bounds::new(
        gpui_kit::point(gpui_kit::px(-1920.), gpui_kit::px(0.)),
        gpui_kit::size(gpui_kit::px(1920.), gpui_kit::px(1080.)),
    );

    // 1. Saved window on negative-X secondary display stays on that display and clamps overflow.
    let saved_secondary = crate::settings::SavedWindowBounds {
        x: -1800.0,
        y: -40.0,
        width: 1400.0,
        height: 900.0,
        maximized: false,
    };
    let resolved = crate::resolve_initial_window_bounds(
        Some(saved_secondary),
        &[primary, left_secondary],
        Some(primary),
        min_size,
    )
    .expect("clamped secondary window");
    assert_eq!(
        resolved,
        gpui_kit::WindowBounds::Windowed(gpui_kit::Bounds::new(
            gpui_kit::point(gpui_kit::px(-1800.), gpui_kit::px(0.)),
            gpui_kit::size(gpui_kit::px(1400.), gpui_kit::px(900.)),
        ))
    );

    // 2. Unplugging the secondary display falls back to centering on the primary display
    //    and clamps an oversized 4K window to the laptop screen size.
    let saved_4k_unplugged = crate::settings::SavedWindowBounds {
        x: 2600.0,
        y: 120.0,
        width: 2400.0,
        height: 1400.0,
        maximized: true,
    };
    let resolved_fallback = crate::resolve_initial_window_bounds(
        Some(saved_4k_unplugged),
        &[primary],
        Some(primary),
        min_size,
    )
    .expect("fallback primary window");
    assert_eq!(
        resolved_fallback,
        gpui_kit::WindowBounds::Maximized(gpui_kit::Bounds::new(
            gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(25.)),
            gpui_kit::size(gpui_kit::px(1512.), gpui_kit::px(944.)),
        ))
    );
}

fn run_open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let worktree_dir = std::env::temp_dir().join(format!(
        "githunk-open-wt-{}-{}",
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
            "linked-wt",
        ],
    )
    .expect("create linked worktree");
    repo.extra_paths.push(worktree_dir.clone());

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);

    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
        assert_eq!(app.tab_state.tabs.len(), 1);
        let tab = app.active_tab().expect("immediate placeholder tab");
        assert!(tab.read(cx).loading);
        assert!(tab.read(cx).snapshot.is_none());
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });

    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.tab_state.tabs.len(), 1);
        let tab = app.active_tab().expect("populated repo tab").read(cx);
        assert!(!tab.loading);
        assert!(tab.snapshot.is_some());
    });

    app.update(cx, |app, cx| {
        app.open_repository(worktree_dir.clone(), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(
            app.tab_state.tabs.len(),
            1,
            "opening a linked worktree must reuse the existing repository tab"
        );
        let tab = app.active_tab().expect("active tab").read(cx);
        let canonical_wt = fs::canonicalize(&worktree_dir).unwrap_or(worktree_dir.clone());
        assert_eq!(tab.active_worktree, canonical_wt);
    });

    let missing = std::env::temp_dir().join(format!(
        "githunk-missing-placeholder-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    app.update(cx, |app, cx| {
        app.open_repository(missing, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });

    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.tab_state.tabs.len(), 1);
        assert!(app.tab_state.open_error.is_some());
    });
}

#[test]
fn open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error() {
    with_test_context(
        "open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error",
        run_open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error,
    );
}

fn run_tab_context_menu_batch_close_and_side_aware_reorder(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    app.update(cx, |app, cx| {
        for id in 2..=5 {
            let tab = cx.new(|_| RepoTab::new(id, PathBuf::from(format!("/repos/tab-{id}"))));
            app.push_test_repository_tab(id, tab, cx);
        }
        app.tab_state.next_tab_id = 6;
        cx.notify();
    });

    // Side-aware reorder: move tab 1 after tab 3 -> [2, 3, 1, 4, 5], active stays tab 1.
    app.update(cx, |app, cx| {
        app.move_app_tab_with_side(
            AppTabId::Repository(1),
            AppTabId::Repository(3),
            crate::DragInsertSide::After,
            cx,
        );
    });
    with_app(cx, |cx| {
        let app = app.read(cx);
        let ids: Vec<_> = app.tab_state.tabs.iter().map(|t| t.id).collect();
        assert_eq!(
            ids,
            vec![
                AppTabId::Repository(2),
                AppTabId::Repository(3),
                AppTabId::Repository(1),
                AppTabId::Repository(4),
                AppTabId::Repository(5),
            ]
        );
        assert_eq!(
            app.active_app_tab().map(|t| t.id),
            Some(AppTabId::Repository(1))
        );
    });

    // Close to the right of tab 1 -> closes 4 and 5 -> [2, 3, 1].
    app.update(cx, |app, cx| {
        app.close_tabs_to_right(AppTabId::Repository(1), cx);
    });
    with_app(cx, |cx| {
        let ids: Vec<_> = app.read(cx).tab_state.tabs.iter().map(|t| t.id).collect();
        assert_eq!(
            ids,
            vec![
                AppTabId::Repository(2),
                AppTabId::Repository(3),
                AppTabId::Repository(1),
            ]
        );
    });

    // Close to the left of tab 3 -> closes 2 -> [3, 1].
    app.update(cx, |app, cx| {
        app.close_tabs_to_left(AppTabId::Repository(3), cx);
    });
    with_app(cx, |cx| {
        let ids: Vec<_> = app.read(cx).tab_state.tabs.iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![AppTabId::Repository(3), AppTabId::Repository(1)]);
    });

    // Close others keeping tab 1 -> [1].
    app.update(cx, |app, cx| {
        app.close_other_tabs(AppTabId::Repository(1), cx);
    });
    with_app(cx, |cx| {
        let ids: Vec<_> = app.read(cx).tab_state.tabs.iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![AppTabId::Repository(1)]);
    });

    // Close all -> falls back to Welcome tab.
    app.update(cx, |app, cx| {
        app.close_all_tabs(cx);
    });
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().map(|t| t.id), Some(AppTabId::Hub));
    });
}

#[test]
fn tab_context_menu_batch_close_and_side_aware_reorder() {
    with_test_context(
        "tab_context_menu_batch_close_and_side_aware_reorder",
        run_tab_context_menu_batch_close_and_side_aware_reorder,
    );
}

fn run_mru_inactive_repository_parking_and_transparent_wakeup(cx: &mut gpui_kit::TestAppContext) {
    let repo1 = test_repo();
    let repo2 = test_repo();
    let repo3 = test_repo();
    let repo4 = test_repo();
    let (app, cx) = mount_empty(cx);
    // Use a tight warm budget of 1 inactive repo so 3+ open repos exercise MRU eviction.
    app.update(cx, |app, cx| {
        app.tab_state.warm_inactive_repo_budget = 1;
        app.open_repository(repo1.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    app.update(cx, |app, cx| {
        app.open_repository(repo2.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    // Both repo1 (inactive, within budget=1) and repo2 (active) stay warm.
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(
            app.repository_tab(1, cx)
                .unwrap()
                .read(cx)
                .snapshot
                .is_some()
        );
        assert!(
            app.repository_tab(2, cx)
                .unwrap()
                .read(cx)
                .snapshot
                .is_some()
        );
    });

    // Opening repo3 makes repo1 the oldest inactive tab -> repo1 gets parked, repo2 stays warm.
    app.update(cx, |app, cx| {
        app.open_repository(repo3.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app = app.read(cx);
        let tab1 = app.repository_tab(1, cx).unwrap().read(cx);
        let tab2 = app.repository_tab(2, cx).unwrap().read(cx);
        let tab3 = app.repository_tab(3, cx).unwrap().read(cx);
        assert!(tab1.is_parked(), "oldest inactive tab 1 should be parked");
        assert!(
            app.tab_state.restored_tabs.contains(&1),
            "parked tab 1 should be tracked for transparent lazy reload"
        );
        assert!(
            tab2.snapshot.is_some(),
            "MRU inactive tab 2 should stay warm"
        );
        assert!(tab3.snapshot.is_some(), "active tab 3 should stay warm");
    });

    // Guard check: an inactive tab with an unsaved commit draft must NOT be parked.
    app.update(cx, |app, cx| {
        let tab2 = app.repository_tab(2, cx).unwrap();
        tab2.update(cx, |tab, _| tab.set_commit_message("WIP draft".into()));
        app.open_repository(repo4.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app = app.read(cx);
        let tab2 = app.repository_tab(2, cx).unwrap().read(cx);
        assert!(
            tab2.snapshot.is_some(),
            "inactive tab with unsaved commit message draft must not be parked"
        );
        assert!(tab2.has_unsaved_commit_draft());
    });

    // Transparent wake-up: switching back to parked tab 1 reloads its snapshot automatically.
    app.update(cx, |app, cx| {
        let index = app
            .app_tab_index(AppTabId::Repository(1))
            .expect("parked tab 1 index");
        app.activate_app_tab(index, cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app = app.read(cx);
        let tab1 = app.repository_tab(1, cx).unwrap().read(cx);
        assert!(
            tab1.snapshot.is_some(),
            "re-activating parked tab 1 should transparently reload its snapshot"
        );
        assert!(!tab1.is_parked());
        assert!(!app.tab_state.restored_tabs.contains(&1));
    });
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
    assert!(cx.debug_bounds("status-bar-pet-slot").is_some());
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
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
    assert!(cx.debug_bounds("status-bar-pet-slot").is_some());
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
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
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(!rt.is_busy);
        assert_ne!(rt.motion, githunk_pet::PetMotion::Busy);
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
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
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
        assert!(cx.debug_bounds("status-bar-pet-slot").is_some());
        app.read_with(cx, |app, cx| {
            let rt = &app.pet_controller.read(cx).runtime;
            assert!(rt.is_busy);
            assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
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
        app.read_with(cx, |app, cx| {
            let rt = &app.pet_controller.read(cx).runtime;
            assert!(!rt.is_busy);
            assert_ne!(rt.motion, githunk_pet::PetMotion::Busy);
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
    assert!(cx.update(|window, _| window.try_find("settings-theme-system").is_some()));
    assert!(cx.update(|window, _| window.try_find("settings-theme-dracula").is_some()));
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
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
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
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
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
fn watcher_scoped_refresh_does_not_trigger_titlebar_progress(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active repository tab");
        app.refresh_tab_scoped(
            tab.clone(),
            githunk_git_core::WatchScope::WORKTREE_FILES,
            false,
            cx,
        );
        let tab_ref = tab.read(cx);
        assert!(tab_ref.refreshing);
        assert!(!tab_ref.manual_refreshing);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
    });

    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
    });
}

#[gpui_kit::test]
fn status_bar_pet_tracks_active_tab_busy_state_across_switches(cx: &mut gpui_kit::TestAppContext) {
    let repo1 = test_repo();
    let repo2 = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.open_repository(repo1.path.clone(), cx);
        app.open_repository(repo2.path.clone(), cx);
    });
    cx.run_until_parked();

    let (tab1_index, tab2_index, tab1_id) = app.update(cx, |app, cx| {
        let repo_indices: Vec<usize> = app
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(ix, tab)| tab.repository.as_ref().map(|_| ix))
            .collect();
        assert_eq!(repo_indices.len(), 2, "expected two open repository tabs");
        let tab1_index = repo_indices[0];
        let tab2_index = repo_indices[1];
        app.activate_app_tab(tab1_index, cx);
        let tab1_id = app.active_tab().expect("tab1 active").read(cx).id;
        (tab1_index, tab2_index, tab1_id)
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("status-bar-pet-slot").is_some());
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());

    app.update(cx, |app, cx| {
        let tab1 = app.repository_tab(tab1_id, cx).expect("tab1");
        tab1.update(cx, |tab, cx| {
            tab.busy = Some("Pulling…".to_owned());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
    });

    // Switching to an idle tab clears busy motion for the active view.
    app.update(cx, |app, cx| app.activate_app_tab(tab2_index, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(!rt.is_busy);
        assert_ne!(rt.motion, githunk_pet::PetMotion::Busy);
    });

    // Switching back resumes busy motion because tab1 is still busy.
    app.update(cx, |app, cx| app.activate_app_tab(tab1_index, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
    });
}

#[gpui_kit::test]
fn settings_desktop_pet_persists_habitat_and_fallback_spinner(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut app_slot = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| crate::platform_host::new_test_desktop_app(window, cx));
        let (pet_controller, pet_overlay) = {
            let app_ref = app.read(cx);
            (
                app_ref.pet_controller.clone(),
                app_ref.pet_roam_overlay_view.clone(),
            )
        };
        app_slot = Some(app.clone());
        crate::drag_drop::DropTarget::new_with_pet_overlay(
            app,
            pet_controller,
            pet_overlay,
            |_, _| {},
        )
    });
    let app = app_slot.expect("GitHunk mounted inside DropTarget");
    let path = std::env::temp_dir().join(format!(
        "githunk-desktop-pet-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    app.update(cx, |app, cx| {
        app.settings_form.settings_path = Some(path.clone());
        app.open_repository(repo.path.clone(), cx);
        app.open_settings(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    // Switch species to Dog and verify preview stage + persistence.
    app.update(cx, |app, cx| {
        app.set_pet_species(crate::settings::PetSpecies::Dog, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("settings-pet-preview-stage").is_some());
    assert!(cx.debug_bounds("status-bar-pet-slot").is_some());
    assert_eq!(
        crate::settings::AppSettings::load(&path).pet.species,
        crate::settings::PetSpecies::Dog
    );

    // Undock to FreeRoam: status bar slot hides and whole-app overlay mounts.
    app.update(cx, |app, cx| {
        app.set_pet_habitat(crate::settings::PetHabitatMode::FreeRoam, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("status-bar-pet-slot").is_none());
    assert!(cx.debug_bounds("pet-roam-hit-box").is_some());
    assert_eq!(
        crate::settings::AppSettings::load(&path).pet.habitat,
        crate::settings::PetHabitatMode::FreeRoam
    );

    // Disable pet: when busy, status bar falls back to minimal busy indicator.
    app.update(cx, |app, cx| {
        app.set_pet_species(crate::settings::PetSpecies::None, cx);
        let index = app
            .app_tab_index(AppTabId::Repository(1))
            .expect("repository tab index");
        app.activate_app_tab(index, cx);
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.busy = Some("Pulling…".to_owned());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("status-bar-pet-slot").is_none());
    assert!(cx.debug_bounds("pet-roam-hit-box").is_none());
    assert!(
        cx.debug_bounds("status-bar-pet-busy-fallback").is_some(),
        "minimal status-bar busy indicator must show when pet is None and busy"
    );

    fs::remove_file(path).expect("remove desktop pet settings fixture");
}

#[gpui_kit::test]
fn titlebar_nprogress_tracks_repository_loading_stages(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);

    // 1. Opening a repository immediately activates pet busy motion while `tab.loading` is true.
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
    });

    // Once initial load settles, pet returns to non-busy state.
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
    });

    // 2. Head-only bootstrap (working_tree_loading + local/remote refs loading) keeps busy active
    // until all three concurrent scans finish.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.apply_head_only_snapshot(repo.snapshot.clone());
            assert!(tab.shows_titlebar_progress());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert!(app.pet_controller.read(cx).runtime.is_busy);
    });

    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.finish_working_tree_load();
            tab.finish_local_refs_load();
            assert!(
                tab.shows_titlebar_progress(),
                "progress stays active while remote refs are still loading"
            );
            tab.finish_remote_refs_load();
            assert!(!tab.shows_titlebar_progress());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
    });

    // 3. Full-repo file tree scan (`repo_files_loading`) activates pet busy motion.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.set_repo_files_loading(true);
            assert!(tab.shows_titlebar_progress());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert!(app.pet_controller.read(cx).runtime.is_busy);
    });

    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.set_repo_files_loading(false);
            assert!(!tab.shows_titlebar_progress());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
    });
}

#[gpui_kit::test]
fn branch_switch_keeps_titlebar_progress_continuous_without_restarting(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let cli = GitCli::default();
    cli.run(&repo.path, &["branch", "feature/progress-once"])
        .unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.run_until_parked();

    let tab = cx.read(|cx| app.read(cx).active_tab().expect("active tab"));
    let _tab_id = cx.read(|cx| tab.read(cx).id);

    // Ensure progress is idle before switching branches.
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());

    // Start branch switch: `tab.busy` activates progress.
    app.update(cx, |app, cx| {
        app.switch_branch("feature/progress-once".to_owned(), cx);
    });
    assert!(
        cx.read(|cx| tab.read(cx).shows_titlebar_progress()),
        "switch_branch must immediately activate titlebar progress"
    );
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
    });

    // When `refresh_tab` runs right after an operation finishes, it must keep
    // `shows_titlebar_progress()` active (no false gap before history reload).
    app.update(cx, |app, cx| {
        tab.update(cx, |tab, _| {
            tab.busy = None;
        });
        app.refresh_tab(tab.clone(), cx);
    });
    assert!(
        cx.read(|cx| tab.read(cx).shows_titlebar_progress()),
        "post-operation refresh_tab must keep busy state continuous"
    );
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
    });

    cx.run_until_parked();
}

#[gpui_kit::test]
fn auto_refresh_setting_updates_persists_and_restarts_timer(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let settings_path = std::env::temp_dir().join(format!(
        "githunk-auto-refresh-ui-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    app.update(cx, |app, cx| {
        app.settings_form.settings_path = Some(settings_path.clone());
        app.open_settings(cx);
    });
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2200.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let gen_initial = cx.read(|cx| app.read(cx).watcher.auto_refresh_generation);
    cx.update(|window, cx| window.click("settings-auto-refresh-5m", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(
            app_ref.settings_form.settings.auto_refresh_interval_secs,
            Some(300)
        );
        assert!(app_ref.watcher.auto_refresh_generation > gen_initial);
    });
    assert_eq!(
        crate::settings::AppSettings::load(&settings_path).auto_refresh_interval_secs,
        Some(300)
    );

    let gen_after_5m = cx.read(|cx| app.read(cx).watcher.auto_refresh_generation);
    cx.update(|window, cx| window.click("settings-auto-refresh-off", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(
            app_ref.settings_form.settings.auto_refresh_interval_secs,
            None
        );
        assert!(app_ref.watcher.auto_refresh_generation > gen_after_5m);
    });
    assert_eq!(
        crate::settings::AppSettings::load(&settings_path).auto_refresh_interval_secs,
        None
    );

    fs::remove_file(settings_path).expect("remove auto refresh settings fixture");
}

#[gpui_kit::test]
fn auto_refresh_tick_skips_when_disabled_or_busy_and_refreshes_external_changes(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);

    // 1. Disabled => returns false.
    app.update(cx, |app, cx| {
        app.settings_form.settings.auto_refresh_interval_secs = None;
        assert!(!app.trigger_auto_refresh_tick(cx));
    });

    // 2. Busy => returns false.
    app.update(cx, |app, cx| {
        app.settings_form.settings.auto_refresh_interval_secs = Some(60);
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, _| tab.busy = Some("Working…".into()));
        assert!(!app.trigger_auto_refresh_tick(cx));
        tab.update(cx, |tab, _| {
            tab.busy = None;
            tab.notice = Some("keep-notice".into());
        });
    });

    // 3. Enabled & idle => silently picks up external changes without disturbing notice/progress.
    fs::write(repo.path.join("auto_refreshed.txt"), "hello\n").unwrap();
    app.update(cx, |app, cx| {
        assert!(app.trigger_auto_refresh_tick(cx));
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("active tab").read(cx);
        assert!(
            tab.changes()
                .iter()
                .any(|c| c.path == Path::new("auto_refreshed.txt")),
            "auto refresh tick should reload external working tree changes"
        );
        assert_eq!(tab.notice.as_deref(), Some("keep-notice"));
        assert!(!tab.manual_refreshing);
    });
}

#[gpui_kit::test]
fn auto_refresh_tick_is_noop_when_repo_unchanged(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();

    let (tab_entity, sidebar_rev_before, tab_gen_before, history_len_before) = with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("active tab");
        let tab_ref = tab.read(cx);
        (
            tab.clone(),
            tab_ref.sidebar_revision(),
            tab_ref.generation,
            tab_ref.history().map_or(0, |h| h.commits.len()),
        )
    });

    app.update(cx, |app, cx| {
        app.settings_form.settings.auto_refresh_interval_secs = Some(60);
        assert!(app.trigger_auto_refresh_tick(cx));
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let tab_ref = tab_entity.read(cx);
        assert!(!tab_ref.refreshing);
        assert!(!tab_ref.manual_refreshing);
        assert_eq!(tab_ref.sidebar_revision(), sidebar_rev_before);
        assert_eq!(tab_ref.generation, tab_gen_before);
        assert_eq!(
            tab_ref.history().map_or(0, |h| h.commits.len()),
            history_len_before
        );
        assert!(!tab_ref.history_needs_load());
    });
}

#[gpui_kit::test]
fn auto_refresh_tick_detects_external_commit_and_file_change(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();

    let prev_head = with_app(cx, |cx| {
        app.read(cx)
            .active_tab()
            .and_then(|tab| tab.read(cx).snapshot.as_ref().and_then(|s| s.head))
    });

    fs::write(repo.path.join("README.md"), "updated externally\n").unwrap();
    let cli = githunk_git_core::cli_runner::GitCli::default();
    cli.run(&repo.path, &["add", "README.md"]).unwrap();
    cli.run(
        &repo.path,
        &["commit", "-m", "External commit for auto refresh"],
    )
    .unwrap();
    fs::write(repo.path.join("untracked_external.txt"), "dirty\n").unwrap();

    app.update(cx, |app, cx| {
        app.settings_form.settings.auto_refresh_interval_secs = Some(60);
        assert!(app.trigger_auto_refresh_tick(cx));
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let tab_ref = app.read(cx).active_tab().expect("active tab").read(cx);
        let new_head = tab_ref.snapshot.as_ref().and_then(|s| s.head);
        assert_ne!(prev_head, new_head);
        assert!(
            tab_ref
                .changes()
                .iter()
                .any(|c| c.path == Path::new("untracked_external.txt"))
        );
        assert!(tab_ref.history().is_some_and(|h| {
            h.commits
                .iter()
                .any(|c| &*c.subject == "External commit for auto refresh")
        }));
    });
}

#[gpui_kit::test]
fn desktop_pet_supports_feed_treat_trick_cursor_chase_and_zone_petting(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let now = std::time::Instant::now();

    // 1. Feed treat once -> Eating; 3 feeds -> TummyFull.
    assert!(!githunk_pet::tr("pet.action.feed_treat").is_empty());
    assert!(!githunk_pet::tr("pet.action.do_trick").is_empty());
    assert!(!githunk_pet::tr("pet.action.chase_cursor").is_empty());

    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.feed_treat(cx);
        });
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::Eating);
        assert!(ctrl.runtime.active_treat.is_some());
        let expected_msg = ctrl.settings.species.feed_message();
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_msg.as_str())
        );
    });

    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.feed_treat(cx);
            ctrl.feed_treat(cx);
        });
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::TummyFull);
        let expected_full = githunk_pet::tr("pet.feed.full");
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_full.as_str())
        );
    });

    // 2. Double-click triggers species trick.
    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_docked_mouse_down_with_clicks((100.0, 100.0), 2, cx);
        });
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::Trick);
        let expected_trick = ctrl.settings.species.trick_message();
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_trick.as_str())
        );
    });

    // 3. Belly tickle and tail poke zone petting.
    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_zone_click(githunk_pet::PetTouchZone::Belly, cx);
        });
    });
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::BellyTickle);
        let expected_belly = githunk_pet::tr("pet.touch.belly_tickle");
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_belly.as_str())
        );
    });

    let facing_before = cx.read(|cx| app.read(cx).pet_controller.read(cx).runtime.facing);
    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_zone_click(githunk_pet::PetTouchZone::Tail, cx);
        });
    });
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::TailPoke);
        assert_ne!(ctrl.runtime.facing, facing_before);
    });

    // 4. Cursor chase toggles on in FreeRoam, tracks cursor movement directly
    // anywhere in the window without a laser dot, and auto-cancels when command palette opens.
    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.set_habitat(githunk_pet::PetHabitatMode::FreeRoam, cx);
            ctrl.toggle_cursor_chase(cx);
        });
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.read(|cx| app.read(cx).pet_controller.read(cx).runtime.cursor_chase));

    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_window_mouse_move((640.0, 360.0), (1280.0, 800.0), cx);
        });
    });
    assert_eq!(
        cx.read(|cx| app.read(cx).pet_controller.read(cx).cursor_px),
        Some((640.0, 360.0)),
        "cursor chase must track cursor movement directly without a laser dot"
    );

    app.update(cx, |app, cx| {
        app.command_palette_open = true;
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        !cx.read(|cx| app.read(cx).pet_controller.read(cx).runtime.cursor_chase),
        "opening modal must auto-cancel cursor chase"
    );
    app.update(cx, |app, cx| {
        app.command_palette_open = false;
        cx.notify();
    });

    // 5. Git StashSaved and TagCreated events trigger Celebrate + localized bubble.
    app.update(cx, |app, cx| {
        app.pet_git_event(githunk_pet::PetGitEvent::StashSaved, cx);
    });
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::Celebrate);
        let expected_stash = githunk_pet::tr("pet.event.stash");
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_stash.as_str())
        );
    });

    app.update(cx, |app, cx| {
        app.pet_git_event(githunk_pet::PetGitEvent::TagCreated, cx);
    });
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::Celebrate);
        let expected_tag = githunk_pet::tr("pet.event.tag");
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_tag.as_str())
        );
    });
}

#[gpui_kit::test]
fn command_palette_toggle_close_does_not_reentrantly_update_app(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut app_slot = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| crate::platform_host::new_test_desktop_app(window, cx));
        app_slot = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = app_slot.expect("GitHunk mounted inside Root");
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // Open command palette.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_command_palette(window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, _| {
        assert!(app.command_palette_open);
        assert!(app.command_palette_dialog_id.is_some());
    });

    // Toggling while open calls `window.close_dialog_by_id` inside `app.update(...)`;
    // `on_close` must defer its cleanup so GPUI does not panic with re-entrant update.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_command_palette(window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, _| {
        assert!(!app.command_palette_open);
        assert!(app.command_palette_dialog_id.is_none());
    });
}

#[gpui_kit::test]
fn pet_activity_summary_refreshes_without_opening_activity_view(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let cli = GitCli::default();
    let self_email = "githunk-pet-test@example.invalid";
    cli.run(&repo.path, &["config", "user.email", self_email])
        .unwrap();
    cli.run(&repo.path, &["config", "user.name", "Pet Test"])
        .unwrap();
    fs::write(repo.path.join("pet_commit.txt"), "today\n").unwrap();
    cli.run(&repo.path, &["add", "pet_commit.txt"]).unwrap();
    cli.run(&repo.path, &["commit", "-m", "Commit today for pet"])
        .unwrap();

    let (app, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();

    app.update(cx, |app, cx| {
        assert!(
            app.activity_view.is_none(),
            "ActivityView must remain uncreated"
        );
        app.refresh_pet_activity_summary(cx);
    });
    cx.run_until_parked();

    app.read_with(cx, |app, cx| {
        assert!(app.activity_view.is_none());
        assert!(
            app.pet_growth.total_commits >= 1,
            "pet growth should reflect commits without opening ActivityView: {:?}",
            app.pet_growth
        );
        assert!(
            app.pet_growth.today_commits >= 1,
            "pet growth should count today's commit: {:?}",
            app.pet_growth
        );
        assert!(
            app.pet_controller.read(cx).growth.total_commits >= 1,
            "pet controller should receive updated growth snapshot"
        );
    });
}

#[test]
fn pet_activity_header_cache_skips_unchanged_repos_and_rescans_only_modified_repo() {
    let repo_a = test_repo();
    let repo_b = test_repo();
    let cli = githunk_git_core::GitCli::default();
    let backend = githunk_git_core::LocalAsyncActivityBackend::new(cli.clone());
    let prefs = crate::settings::ActivitySettings::default().to_activity_preferences();

    let cache_dir = std::env::temp_dir().join(format!(
        "githunk-pet-hdr-cache-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    let open_paths = vec![repo_a.path.clone(), repo_b.path.clone()];
    let empty_cache = crate::app::pet::PetActivityHeaderCache::default();

    // First scan populates both repositories and writes .hdr disk caches.
    let (summary_1, cache_1, rescanned_1) =
        futures::executor::block_on(crate::app::pet::scan_pet_activity_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &empty_cache,
        ));
    assert_eq!(rescanned_1, 2, "initial scan must scan both repositories");
    assert_eq!(
        githunk_activity::cache::line_stats_cache_summary(&cache_dir).files,
        2,
        "initial scan should persist header cache files for both repositories"
    );

    // Second scan with no ref changes hits cache for both repositories (0 rescans).
    let (summary_2, cache_2, rescanned_2) =
        futures::executor::block_on(crate::app::pet::scan_pet_activity_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &cache_1,
        ));
    assert_eq!(
        rescanned_2, 0,
        "unchanged repositories must reuse cached header scans without running git log"
    );
    assert_eq!(summary_2, summary_1);

    // Commit in repo_a only: only repo_a should be updated incrementally; repo_b stays cached.
    std::fs::write(repo_a.path.join("extra.txt"), "hello\n").unwrap();
    cli.run(&repo_a.path, &["add", "extra.txt"]).unwrap();
    cli.run(&repo_a.path, &["commit", "-m", "New commit in A"])
        .unwrap();

    let (summary_3, _cache_3, rescanned_3) =
        futures::executor::block_on(crate::app::pet::scan_pet_activity_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &cache_2,
        ));
    assert_eq!(
        rescanned_3, 1,
        "only the repository whose refs changed should be rescanned"
    );
    let total =
        |s: &githunk_pet::PetActivitySummary| -> u32 { s.days.iter().map(|day| day.commits).sum() };
    assert_eq!(
        total(&summary_3),
        total(&summary_1) + 1,
        "updated summary must include the new commit from repo_a"
    );

    // Simulated cold start with an empty in-memory cache reuses disk .hdr caches.
    let (summary_cold, _cache_cold, _) =
        futures::executor::block_on(crate::app::pet::scan_pet_activity_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &empty_cache,
        ));
    assert_eq!(summary_cold, summary_3);

    let _ = fs::remove_dir_all(&cache_dir);
}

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
fn floating_pet_controller_ticks_do_not_invalidate_main_window(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{IntoElement, ParentElement, Render, Styled, Window, div};

    struct ShellView {
        renders: std::rc::Rc<std::cell::Cell<usize>>,
        status_bar: Entity<githunk_pet::PetStatusBarView>,
    }

    impl Render for ShellView {
        fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
            self.renders.set(self.renders.get() + 1);
            div().size_full().child(self.status_bar.clone())
        }
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });

    let renders = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let mut parts = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let settings = githunk_pet::PetSettings {
            habitat: githunk_pet::PetHabitatMode::FreeRoam,
            ..Default::default()
        };
        let controller = cx.new(|_| {
            githunk_pet::PetController::new(settings, githunk_pet::PetGrowthSnapshot::default())
        });
        let status_bar = cx.new(|cx| githunk_pet::PetStatusBarView::new(controller.clone(), cx));
        let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
        let menu_host = cx.new(|_| crate::pet_window::PetContextMenuHost::new(controller.clone()));
        let shell = cx.new(|_| ShellView {
            renders: renders.clone(),
            status_bar,
        });
        let root_handle = window
            .window_handle()
            .downcast::<gpui_kit::base::Root>()
            .expect("test window root is gpui_kit::base::Root");
        parts = Some((
            root_handle,
            controller.clone(),
            overlay.clone(),
            menu_host.clone(),
        ));
        let drop_target = cx.new(|_| {
            crate::drag_drop::DropTarget::new_with_pet_overlay(
                shell,
                controller,
                overlay,
                |_, _| {},
            )
            .with_pet_context_menu_host(menu_host)
        });
        gpui_kit::base::Root::new(drop_target, window, cx)
    });
    let (root_handle, controller, overlay, menu_host) =
        parts.expect("floating pet test parts created");

    overlay.update(cx, |overlay, cx| {
        overlay.set_floating_window_active(true, cx);
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let renders_before = renders.get();

    for step in 1..=10 {
        controller.update(cx, |ctrl, cx| {
            ctrl.runtime.pos_norm = (0.2 + step as f32 * 0.05, 0.5);
            ctrl.runtime.anim_tick = ctrl.runtime.anim_tick.wrapping_add(1);
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    assert_eq!(
        renders.get(),
        renders_before,
        "floating pet controller ticks must not re-render the cached main window shell"
    );

    // Installing PetFloatingWindowManager and toggling a Root dialog must not
    // trigger a Root entity double-lease panic.
    let _manager = cx.update(|_, cx| {
        crate::pet_window::PetFloatingWindowManager::install(
            root_handle,
            controller,
            overlay,
            menu_host,
            cx,
        )
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.open_dialog(cx, |dialog, _, _| dialog.title("Test"));
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.close_dialog(cx);
    });
    cx.run_until_parked();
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

fn run_entering_submodule_preserves_top_level_tab_id_and_restores_root_repo(
    cx: &mut gpui_kit::TestAppContext,
) {
    let parent = test_repo();
    let other = test_repo();
    let parent_path = fs::canonicalize(&parent.path).expect("canonical parent");
    let other_path = fs::canonicalize(&other.path).expect("canonical other");
    let sub_path = parent_path.join("vendor").join("sub");
    fs::create_dir_all(&sub_path).expect("create sub dir");

    let record_path = std::env::temp_dir().join(format!(
        "githunk-submodule-session-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));

    let (app, cx) = mount_empty(cx);
    let parent_session_id = app.update(cx, |app, cx| {
        app.tab_state.workspaces_path = Some(record_path.clone());
        app.tab_state.session_restored = true;
        app.open_repository(other_path.clone(), cx);
        app.open_repository(parent_path.clone(), cx);
        let parent_tab = app.active_tab().expect("parent tab");
        parent_tab.read(cx).session_id.clone()
    });
    cx.run_until_parked();

    // Enter a submodule inside the parent tab: begin_context_switch temporarily clears
    // snapshot to None and activate_app_tab runs sync_recent_repositories immediately.
    app.update(cx, |app, cx| {
        let parent_tab_id = app.active_tab().expect("parent tab").read(cx).id;
        app.switch_view(
            parent_tab_id,
            sub_path.clone(),
            vec![parent_path.clone()],
            cx,
        );
    });

    // Immediately after switch_view (even before the submodule snapshot finishes loading),
    // the persisted session must still include the parent repo under its stable tab id
    // and keep active_tab_id pointing to it.
    let saved = crate::workspaces::load(&record_path);
    assert_eq!(saved.active_tab_id(), Some(parent_session_id.as_str()));
    assert!(saved.tabs().contains(&parent_session_id));
    assert_eq!(saved.repo_path(&parent_session_id), Some(&parent_path));

    // Simulate restart in a fresh window: restoring should activate the parent root repo tab
    // (not Hub and not the submodule) and keep the same persisted session_id.
    let (restarted, cx2) = mount_empty(cx);
    restarted.update(cx2, |app, cx| {
        app.tab_state.workspaces_path = Some(record_path.clone());
        app.tab_state.workspaces = crate::workspaces::load(&record_path);
        app.restore_repositories(cx);
    });
    cx2.run_until_parked();

    restarted.read_with(cx2, |app, cx| {
        let active = app.active_tab().expect("active restored repo tab");
        let active_ref = active.read(cx);
        assert_eq!(active_ref.session_id, parent_session_id);
        assert_eq!(active_ref.root_repo_path, parent_path);
        assert_eq!(active_ref.active_worktree, parent_path);
        assert!(active_ref.parent_stack.is_empty());
    });

    let _ = fs::remove_file(record_path);
}

#[test]
fn activity_host_callbacks_do_not_reentrantly_update_githunk() {
    with_test_context(
        "activity_host_callbacks_do_not_reentrantly_update_githunk",
        run_activity_host_callbacks_do_not_reentrantly_update_githunk,
    );
}

fn run_activity_host_callbacks_do_not_reentrantly_update_githunk(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_empty(cx);

    // 1. Switching from Hub to an Activity dimension invokes `select_dimension`
    //    while `&mut GitHunk` is leased (which calls both `persist_preferences`
    //    and `recompute_aggregation`).
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.tab_state.hub_section = crate::HubSection::Activity;
            let view = app.ensure_activity_view(window, cx);
            view.update(cx, |view, cx| {
                view.select_dimension(githunk_activity::ActivityDimension::Author, window, cx);
                view.refresh(false, cx);
            });
            cx.notify();
        });
    });

    // 2. Toggling the Activity sidebar from the status bar invokes
    //    `set_sidebar_collapsed` while `&mut GitHunk` is leased.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let view = app.ensure_activity_view(window, cx);
            view.update(cx, |view, cx| {
                view.set_sidebar_collapsed(true, window, cx);
            });
        });
    });

    // The deferred `on_update_preferences` callback must have flushed once the
    // outer `app.update` completed, syncing the preference back to `GitHunk`.
    app.read_with(cx, |app, _| {
        assert!(app.settings_form.settings.activity.sidebar_collapsed);
    });

    // 3. `open_activity` with a launch target invokes `open_target` ->
    //    `recompute_aggregation` -> `on_pet_activity_summary` while `&mut GitHunk`
    //    is leased.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_activity(
                Some(githunk_activity::ActivityLaunchTarget::AllRepositories),
                window,
                cx,
            );
        });
    });

    // 4. `sync_activity_view_preferences` invokes `update_preferences` ->
    //    `recompute_aggregation` -> `on_pet_activity_summary` while `&mut GitHunk`
    //    is leased.
    app.update(cx, |app, cx| {
        app.settings_form.settings.activity.sidebar_collapsed = false;
        app.sync_activity_view_preferences(cx);
    });
    cx.run_until_parked();

    // 5. Switching to `MonthlyReport` via `select_dimension` and `open_activity`
    //    while `&mut GitHunk` is leased must never re-entrantly read `GitHunk`,
    //    and `activity_host_state` must remain readable synchronously inside `&mut GitHunk`.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let view = app.ensure_activity_view(window, cx);
            let _ = app.activity_host_state.read(cx).repo_sources();
            view.update(cx, |view, cx| {
                view.select_dimension(
                    githunk_activity::ActivityDimension::MonthlyReport,
                    window,
                    cx,
                );
            });
            app.open_activity(
                Some(githunk_activity::ActivityLaunchTarget::MonthlyReport {
                    year: 2026,
                    month: 12,
                }),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();

    app.read_with(cx, |app, cx| {
        let view = app.activity_view.as_ref().expect("activity view mounted");
        assert!(!view.read(cx).is_sidebar_collapsed());
    });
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

    let baseline_errors = githunk_logger::app_log::entries()
        .into_iter()
        .filter(|e| e.level == githunk_logger::app_log::AppLogLevel::Error)
        .count();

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

    let after_errors = githunk_logger::app_log::entries()
        .into_iter()
        .filter(|e| e.level == githunk_logger::app_log::AppLogLevel::Error)
        .count();
    assert_eq!(
        after_errors, baseline_errors,
        "rapid tab switching and parking must not emit Error app logs"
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

#[gpui_kit::test]
fn multi_worktree_load_on_local_panel_populates_other_worktree_graph_badges(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let worktree_dir = std::env::temp_dir().join(format!(
        "githunk-badge-wt-{}-{}",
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
            "feat/other-wt",
        ],
    )
    .expect("create linked worktree");
    repo.extra_paths.push(worktree_dir.clone());

    // Dirty both the current (main) worktree and the linked worktree.
    // Other worktrees report tracked/staged changes (matching the sidebar count).
    fs::write(repo.path.join("main_dirty.txt"), "main change\n").expect("dirty main worktree");
    fs::write(worktree_dir.join("notes.txt"), "modified tracked file\n")
        .expect("modify tracked file in linked wt");
    fs::write(worktree_dir.join("wt_staged.txt"), "staged change\n")
        .expect("write staged file in linked wt");
    cli.run(&worktree_dir, &["add", "wt_staged.txt"])
        .expect("stage file in linked wt");

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        assert_eq!(
            app.active_sidebar_panel,
            crate::settings::SidebarPanel::Local,
            "default sidebar panel should be Local"
        );
        app.open_repository(repo.path.clone(), cx);
    });
    // Wait for both the initial refs load and the background working-tree scan.
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(
            app_ref.active_sidebar_panel,
            crate::settings::SidebarPanel::Local
        );
        let tab = app_ref.active_tab().expect("active tab").read(cx);
        let snapshot = tab.snapshot.as_ref().expect("loaded snapshot");
        let main_wt = snapshot
            .worktrees
            .iter()
            .find(|wt| wt.is_current)
            .expect("current main worktree");
        let linked_wt = snapshot
            .worktrees
            .iter()
            .find(|wt| wt.branch.as_deref() == Some("feat/other-wt"))
            .expect("linked worktree");
        assert!(
            main_wt.uncommitted_changes >= 1,
            "current worktree has uncommitted changes"
        );
        assert_eq!(
            linked_wt.uncommitted_changes, 2,
            "other worktree uncommitted count must be scanned even on the Local sidebar panel"
        );

        let meta = crate::ui::commit_graph::RefSlotMetadata::from_snapshot(Some(snapshot));
        let head_badges =
            crate::ui::commit_graph::build_ref_slot_badges(&["HEAD -> main".into()], &meta);
        assert_eq!(head_badges.len(), 1);
        assert_eq!(
            head_badges[0].leading_icon,
            Some(gpui_kit::assets::IconName::Check)
        );
        assert_eq!(
            head_badges[0].uncommitted_changes, 0,
            "current worktree branch badge must not duplicate WIP uncommitted count"
        );

        let other_badges =
            crate::ui::commit_graph::build_ref_slot_badges(&["feat/other-wt".into()], &meta);
        assert_eq!(other_badges.len(), 1);
        assert_eq!(
            other_badges[0].leading_icon,
            Some(gpui_kit::assets::IconName::FolderGit2)
        );
        assert_eq!(
            other_badges[0].uncommitted_changes, 2,
            "other worktree branch badge must show uncommitted count matching sidebar"
        );
    });
}

#[gpui_kit::test]
fn removing_dirty_worktree_prompts_for_force_without_error_and_force_removes(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;

    let mut repo = test_repo();
    let cli = GitCli::default();
    let worktree_dir = std::env::temp_dir().join(format!(
        "githunk-force-rm-wt-{}-{}",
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
            "feat/dirty-rm",
        ],
    )
    .expect("create linked worktree");
    repo.extra_paths.push(worktree_dir.clone());
    fs::write(worktree_dir.join("untracked.txt"), "dirty\n").expect("write dirty file in worktree");
    reload_test_repo(&mut repo);

    let (app, cx) = mount_repo_with_root(cx, &repo);
    let tab_entity = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));

    // Step 1: normal remove on a dirty worktree should NOT set tab.error or open Console,
    // and should open the force-remove confirmation dialog while keeping the worktree on disk.
    app.update(cx, |app, cx| {
        app.run_remove_worktree(tab_entity.clone(), worktree_dir.clone(), false, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let tab = tab_entity.read(cx);
        assert!(
            tab.error.is_none(),
            "dirty worktree blocker must not populate tab.error: {:?}",
            tab.error
        );
        assert!(
            !app_ref.bottom_panel.log_panel_open,
            "dirty worktree blocker must not auto-open the bottom console"
        );
        assert!(
            worktree_dir.exists(),
            "worktree must remain on disk until user confirms force removal"
        );
    });
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "force-remove confirmation dialog must be opened for dirty worktree"
    );

    // Step 2: close dialog and confirm force remove -> succeeds and removes the worktree.
    cx.update(|window, cx| window.close_dialog(cx));
    app.update(cx, |app, cx| {
        app.run_remove_worktree(tab_entity.clone(), worktree_dir.clone(), true, cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    with_app(cx, |cx| {
        let tab = tab_entity.read(cx);
        assert!(
            tab.error.is_none(),
            "force removal must succeed without error: {:?}",
            tab.error
        );
        assert!(!worktree_dir.exists(), "worktree directory must be removed");
        let snapshot = tab.snapshot.as_ref().expect("refreshed snapshot");
        assert!(
            !snapshot
                .worktrees
                .iter()
                .any(|wt| wt.branch.as_deref() == Some("feat/dirty-rm")),
            "removed worktree must disappear from refreshed snapshot"
        );
    });
}

#[gpui_kit::test]
fn switching_to_linked_worktree_keeps_titlebar_tab_label_and_identity_unchanged(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let worktree_dir = std::env::temp_dir().join(format!(
        "githunk-linked-tab-stable-{}-{}",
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
            "feat/stable-tab",
        ],
    )
    .expect("create linked worktree");
    repo.extra_paths.push(worktree_dir.clone());
    reload_test_repo(&mut repo);

    let canonical_main = fs::canonicalize(&repo.path).expect("canonical main worktree");
    let canonical_wt = fs::canonicalize(&worktree_dir).expect("canonical linked worktree");
    let expected_repo_name = canonical_main
        .file_name()
        .expect("main repo name")
        .to_string_lossy()
        .into_owned();
    let expected_parent = canonical_main
        .parent()
        .and_then(Path::file_name)
        .expect("main repo parent")
        .to_string_lossy()
        .into_owned();

    let (app, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    let label_before =
        cx.update(|window, _| window.find(("repo-tab", tab_id)).label().map(str::to_owned));
    let duplicates = HashSet::from([expected_repo_name.clone()]);

    // Enter the linked worktree (whose directory name differs from the main repository).
    app.update(cx, |app, cx| {
        app.switch_worktree(tab_id, worktree_dir.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(app_ref.repository_tabs().count(), 1);
        let tab = app_ref.active_tab().expect("active tab").read(cx);
        assert_eq!(tab.active_worktree, canonical_wt);
        assert_eq!(
            tab.repo_name(),
            expected_repo_name,
            "repo_name must stay anchored to the root repository when inside a linked worktree"
        );
        assert_eq!(
            repository_tab_label(tab, &duplicates),
            format!("{expected_repo_name} ({expected_parent})"),
            "duplicate-name parent disambiguation must stay anchored to root_repo_path"
        );
    });

    let label_in_worktree =
        cx.update(|window, _| window.find(("repo-tab", tab_id)).label().map(str::to_owned));
    assert_eq!(
        label_in_worktree, label_before,
        "titlebar tab label must not change when entering a linked worktree"
    );

    // Renaming the repository updates the cached titlebar immediately and
    // stays stable across further worktree switches via session_id lookup.
    app.update(cx, |app, cx| {
        app.sync_recent_repositories(cx);
        app.set_repository_display_name(&canonical_main, Some("Custom Repo Name".to_owned()), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let renamed_label =
        cx.update(|window, _| window.find(("repo-tab", tab_id)).label().map(str::to_owned));
    assert_eq!(
        renamed_label.as_deref(),
        Some(format!("Custom Repo Name: {}", canonical_main.display()).as_str()),
        "renaming repository must immediately update titlebar tab label"
    );

    // Switching back to the main worktree preserves the custom display name.
    app.update(cx, |app, cx| {
        app.switch_worktree(tab_id, canonical_main.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let label_back_in_main =
        cx.update(|window, _| window.find(("repo-tab", tab_id)).label().map(str::to_owned));
    assert_eq!(
        label_back_in_main, renamed_label,
        "custom display name must persist when switching back to the main worktree"
    );
}

#[gpui_kit::test]
fn auto_refresh_background_fetches_parked_tabs_and_avoids_double_interval_skip(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo_a = test_repo();
    let repo_b = test_repo();
    let cli = GitCli::default();

    let suffix = format!(
        "{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    );
    let remote_a = std::env::temp_dir().join(format!("githunk-auto-fetch-remote-{suffix}.git"));
    let pusher_a = std::env::temp_dir().join(format!("githunk-auto-fetch-pusher-{suffix}"));
    fs::create_dir_all(&remote_a).expect("create bare remote dir");

    cli.run(&remote_a, &["init", "--bare"])
        .expect("init bare remote");
    cli.run(
        &repo_a.path,
        &[
            "remote",
            "add",
            "origin",
            remote_a.to_str().expect("utf8 remote path"),
        ],
    )
    .expect("add origin remote");
    cli.run(&repo_a.path, &["push", "-u", "origin", "main"])
        .expect("push initial main to bare remote");
    cli.run(
        std::env::temp_dir().as_path(),
        &[
            "clone",
            remote_a.to_str().expect("utf8 remote path"),
            pusher_a.to_str().expect("utf8 pusher path"),
        ],
    )
    .expect("clone pusher repo");

    let push_new_commit = |filename: &str, content: &str, message: &str| -> String {
        fs::write(pusher_a.join(filename), content).expect("write commit file");
        cli.run(&pusher_a, &["add", filename]).expect("stage file");
        cli.output(
            &pusher_a,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                message,
            ],
            None,
        )
        .expect("commit in pusher");
        cli.run(&pusher_a, &["push", "origin", "main"])
            .expect("push to remote");
        let out = cli
            .output(&pusher_a, &["rev-parse", "HEAD"], None)
            .expect("rev-parse pusher HEAD");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };

    let origin_main_oid = || -> String {
        let out = cli
            .output(&repo_a.path, &["rev-parse", "origin/main"], None)
            .expect("rev-parse repo_a origin/main");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };

    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        app.open_repository(repo_a.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    // Opening repo_b parks repo_a under default WARM_INACTIVE_REPO_BUDGET = 0.
    app.update(cx, |app, cx| {
        app.open_repository(repo_b.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    let (repo_a_tab_id, repo_a_id) = with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let tab1 = app_ref.repository_tab(1, cx).expect("repo_a tab");
        let tab1_ref = tab1.read(cx);
        assert!(
            tab1_ref.is_parked(),
            "repo_a should be parked after switching to repo_b"
        );
        assert!(
            app_ref.tab_state.restored_tabs.contains(&1),
            "parked repo_a tab should be tracked in restored_tabs"
        );
        let repo_id = app_ref
            .tab_state
            .workspaces
            .repo_id_for_path(&tab1_ref.root_repo_path)
            .expect("repo_a registered in WorkspaceStore")
            .to_owned();
        (tab1_ref.id, repo_id)
    });

    // 1. First auto-refresh tick must fetch parked repo_a without waking it up.
    let commit1 = push_new_commit("remote1.txt", "one\n", "Remote commit 1");
    app.update(cx, |app, cx| {
        app.settings_form.settings.auto_refresh_interval_secs = Some(60);
        assert!(app.trigger_auto_refresh_tick(cx));
    });
    cx.run_until_parked();
    cx.run_until_parked();

    assert_eq!(
        origin_main_oid(),
        commit1,
        "auto-refresh tick must background-fetch parked open repository tabs"
    );
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let tab1 = app_ref.repository_tab(repo_a_tab_id, cx).unwrap().read(cx);
        assert!(
            tab1.is_parked(),
            "background auto-fetch must keep parked tabs parked in memory"
        );
        assert!(
            app_ref
                .tab_state
                .workspaces
                .last_fetched_at(&repo_a_id)
                .is_some(),
            "successful auto-fetch must record last_fetched_at"
        );
    });

    // 2. Simulate 1s timer jitter (elapsed = 59s on a 60s interval): must NOT skip this tick.
    let commit2 = push_new_commit("remote2.txt", "two\n", "Remote commit 2");
    app.update(cx, |app, cx| {
        let now = crate::app::sync_registry::now_unix_secs();
        app.tab_state
            .workspaces
            .record_fetch_timestamp(&repo_a_id, now - 59);
        assert!(app.trigger_auto_refresh_tick(cx));
    });
    cx.run_until_parked();
    cx.run_until_parked();

    assert_eq!(
        origin_main_oid(),
        commit2,
        "1s timer jitter must not cause a double-interval skip on the next 60s tick"
    );

    // 3. Recently fetched repo (elapsed = 30s on a 60s interval) must NOT be fetched early.
    let commit3 = push_new_commit("remote3.txt", "three\n", "Remote commit 3");
    app.update(cx, |app, cx| {
        let now = crate::app::sync_registry::now_unix_secs();
        app.tab_state
            .workspaces
            .record_fetch_timestamp(&repo_a_id, now - 30);
        app.trigger_auto_refresh_tick(cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    assert_eq!(
        origin_main_oid(),
        commit2,
        "repository fetched 30s ago on a 60s interval must not be fetched redundantly"
    );
    assert_ne!(commit3, commit2);

    let _ = fs::remove_dir_all(&pusher_a);
    let _ = fs::remove_dir_all(&remote_a);
}

#[gpui_kit::test]
fn open_repository_and_lazy_validate_before_opening_tab_or_recording_workspace(
    cx: &mut gpui_kit::TestAppContext,
) {
    let unique = format!(
        "githunk-invalid-repo-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let non_git_dir = std::env::temp_dir().join(&unique);
    let missing_path = std::env::temp_dir().join(format!("{unique}-missing"));
    fs::create_dir_all(&non_git_dir).expect("create non-git temp dir");

    let (app, cx) = mount_empty(cx);

    // Interactive open on a non-git directory must fail validation before opening a tab or saving workspace state.
    app.update(cx, |app, cx| {
        app.open_repository(non_git_dir.clone(), cx);
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            app_ref.repository_tabs().next().is_none(),
            "non-git directory must not create a repository tab"
        );
        assert!(
            app_ref
                .tab_state
                .workspaces
                .repo_id_for_path(&non_git_dir)
                .is_none(),
            "non-git directory must not be recorded in WorkspaceStore"
        );
        assert!(
            app_ref.tab_state.open_error.is_some(),
            "non-git directory should set open_error"
        );
    });

    // Interactive open on a missing path must also fail validation cleanly.
    app.update(cx, |app, cx| {
        app.tab_state.open_error = None;
        app.open_repository(missing_path.clone(), cx);
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            app_ref.repository_tabs().next().is_none(),
            "missing path must not create a repository tab"
        );
        assert!(
            app_ref
                .tab_state
                .workspaces
                .repo_id_for_path(&missing_path)
                .is_none(),
            "missing path must not be recorded in WorkspaceStore"
        );
        assert!(
            app_ref.tab_state.open_error.is_some(),
            "missing path should set open_error"
        );
    });

    // Lazy session restore on invalid paths must silently skip them without creating tabs or WorkspaceStore entries.
    app.update(cx, |app, cx| {
        app.tab_state.open_error = None;
        app.open_repository_lazy(non_git_dir.clone(), cx);
        app.open_repository_lazy(missing_path.clone(), cx);
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            app_ref.repository_tabs().next().is_none(),
            "open_repository_lazy must skip invalid paths without creating tabs"
        );
        assert!(
            app_ref
                .tab_state
                .workspaces
                .repo_id_for_path(&non_git_dir)
                .is_none()
                && app_ref
                    .tab_state
                    .workspaces
                    .repo_id_for_path(&missing_path)
                    .is_none(),
            "open_repository_lazy must not record invalid paths in WorkspaceStore"
        );
        assert!(
            app_ref.tab_state.open_error.is_none(),
            "open_repository_lazy should not surface interactive open_error"
        );
    });

    let _ = fs::remove_dir_all(&non_git_dir);
}

#[gpui_kit::test]
fn remove_repository_from_hub_closes_active_and_parked_tabs(cx: &mut gpui_kit::TestAppContext) {
    let repo_a = test_repo();
    let repo_b = test_repo();

    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        app.open_repository(repo_a.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    // Opening repo_b parks repo_a while keeping repo_b active.
    app.update(cx, |app, cx| {
        app.open_repository(repo_b.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    let (repo_a_root, repo_b_root) = with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(app_ref.tab_state.tabs.len(), 2);
        let tab1 = app_ref.repository_tab(1, cx).expect("repo_a tab");
        let tab2 = app_ref.repository_tab(2, cx).expect("repo_b tab");
        assert!(tab1.read(cx).is_parked(), "repo_a should be parked");
        assert!(!tab2.read(cx).is_parked(), "repo_b should be active");
        assert!(app_ref.tab_state.restored_tabs.contains(&1));
        (
            tab1.read(cx).root_repo_path.clone(),
            tab2.read(cx).root_repo_path.clone(),
        )
    });

    // Removing parked repo_a from Hub must close its tab and remove it from WorkspaceStore.
    app.update(cx, |app, cx| {
        app.remove_repository_from_hub(&repo_a_root, cx);
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(
            app_ref.tab_state.tabs.len(),
            1,
            "removing parked repo_a from Hub should close its tab"
        );
        assert!(app_ref.repository_tab(1, cx).is_none());
        assert!(!app_ref.tab_state.restored_tabs.contains(&1));
        assert!(
            app_ref
                .tab_state
                .workspaces
                .repo_id_for_path(&repo_a_root)
                .is_none(),
            "repo_a should be removed from WorkspaceStore"
        );
        assert!(app_ref.repository_tab(2, cx).is_some());
        assert_eq!(app_ref.tab_state.active_tab, Some(0));
    });

    // Removing active repo_b from Hub must also close its tab and remove it from WorkspaceStore.
    app.update(cx, |app, cx| {
        app.remove_repository_from_hub(&repo_b_root, cx);
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            app_ref.repository_tabs().next().is_none(),
            "removing active repo_b from Hub should close its tab"
        );
        assert!(app_ref.repository_tab(2, cx).is_none());
        assert!(
            app_ref
                .tab_state
                .workspaces
                .repo_id_for_path(&repo_b_root)
                .is_none(),
            "repo_b should be removed from WorkspaceStore"
        );
    });
}

#[gpui_kit::test]
fn mixed_local_and_remote_ssh_tabs_coexist_with_same_path_and_independent_routing(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use githunk_backend::{AsyncDeliveryRunner, BackendRouter, GitBackendCapabilities};
    use githunk_git_core::{GitCli, LocalAsyncGitService};
    use githunk_git_types::RepoOrigin;
    use githunk_remote_client::proto::messages::{
        WireCommitSummary, WireFileDiffData, WireRefInfo, WireRefKind, WireWorktreeInfo,
    };
    use githunk_remote_client::proto::{
        MAX_FRAME_SIZE, MAX_IN_FLIGHT, PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope,
        RpcRequest, RpcResponse, WireChangeKind, WireFileChange, WireRepoContext,
    };
    use githunk_remote_client::{
        RemoteAsyncGitService, RemoteClient, RpcTransport, ServerCapabilities,
    };
    use githunk_ui::ui::status_bar::{RemoteConnectionBadge, RemoteStatusKind};

    struct MockSshRpcTransport {
        stage_calls: Arc<AtomicUsize>,
        commit_calls: Arc<AtomicUsize>,
        staged: Arc<AtomicBool>,
    }

    impl RpcTransport for MockSshRpcTransport {
        fn call(
            &self,
            envelope: RequestEnvelope,
        ) -> Result<ResponseEnvelope, githunk_backend::BackendError> {
            let head_oid = "1111111111111111111111111111111111111111".to_owned();
            let result = match envelope.request {
                RpcRequest::OpenRepo { path } => RpcResponse::RepoOpened(WireRepoContext {
                    git_dir: format!("{path}/.git"),
                    common_dir: format!("{path}/.git"),
                    work_dir: path,
                    parent_stack: Vec::new(),
                }),
                RpcRequest::HeadHex { .. } => RpcResponse::HeadHex(Some(head_oid)),
                RpcRequest::ListRefs { .. } => RpcResponse::Refs(vec![WireRefInfo {
                    name: "ssh-main".to_owned(),
                    full_name: "refs/heads/ssh-main".to_owned(),
                    kind: WireRefKind::LocalBranch,
                    target_oid: head_oid,
                    is_head: true,
                    upstream: None,
                    ahead: 0,
                    behind: 0,
                }]),
                RpcRequest::ListStashes { .. } => RpcResponse::Stashes(Vec::new()),
                RpcRequest::ListWorktrees { repo_path } => {
                    RpcResponse::Worktrees(vec![WireWorktreeInfo {
                        path: repo_path,
                        branch: Some("ssh-main".to_owned()),
                        head_oid: Some(head_oid),
                        is_main: true,
                    }])
                }
                RpcRequest::ListSubmodules { .. } => RpcResponse::Submodules(Vec::new()),
                RpcRequest::ListChanges { .. } => {
                    let is_staged = self.staged.load(Ordering::SeqCst);
                    RpcResponse::Changes(vec![WireFileChange {
                        path: "remote.txt".to_owned(),
                        old_path: None,
                        staged: is_staged.then_some(WireChangeKind::Modified),
                        unstaged: (!is_staged).then_some(WireChangeKind::Modified),
                    }])
                }
                RpcRequest::ListCommits { .. } => RpcResponse::Commits(vec![WireCommitSummary {
                    oid: head_oid,
                    parents: Vec::new(),
                    author_name: "Remote Dev".to_owned(),
                    author_email: "remote@example.com".to_owned(),
                    timestamp: 1_700_000_000,
                    subject: "ssh initial commit".to_owned(),
                    body: String::new(),
                }]),
                RpcRequest::FileDiff { relative_path, .. } => {
                    RpcResponse::FileDiff(WireFileDiffData {
                        path: relative_path,
                        old_content: Some("old\n".to_owned()),
                        new_content: Some("new\n".to_owned()),
                        is_binary: false,
                    })
                }
                RpcRequest::StageFile { .. } => {
                    self.stage_calls.fetch_add(1, Ordering::SeqCst);
                    self.staged.store(true, Ordering::SeqCst);
                    RpcResponse::Unit
                }
                RpcRequest::Commit { .. } => {
                    self.commit_calls.fetch_add(1, Ordering::SeqCst);
                    RpcResponse::Unit
                }
                _ => RpcResponse::Unit,
            };
            Ok(ResponseEnvelope {
                id: envelope.id,
                result: Ok(result),
            })
        }
    }

    let local_repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let local_canonical =
        fs::canonicalize(&local_repo.path).unwrap_or_else(|_| local_repo.path.clone());
    let rev_count = |dir: &Path| {
        let out = std::process::Command::new("git")
            .args(["-C", &dir.to_string_lossy(), "rev-list", "--count", "HEAD"])
            .output()
            .expect("git rev-list");
        assert!(out.status.success());
        String::from_utf8(out.stdout)
            .expect("rev-list utf8")
            .trim()
            .parse::<usize>()
            .expect("rev-list count")
    };
    let local_initial_rev_count = rev_count(&local_repo.path);

    let stage_calls = Arc::new(AtomicUsize::new(0));
    let commit_calls = Arc::new(AtomicUsize::new(0));
    let staged = Arc::new(AtomicBool::new(false));

    let ssh_origin = RepoOrigin::RemoteSsh {
        destination: "dev@buildbox".to_owned(),
        port: None,
        remote_binary: None,
        remote_socket: None,
        identity_file: None,
    };

    let build_services = |bg: gpui_kit::BackgroundExecutor,
                          stage_calls: Arc<AtomicUsize>,
                          commit_calls: Arc<AtomicUsize>,
                          staged: Arc<AtomicBool>| {
        let runner: AsyncDeliveryRunner = Arc::new(move |deliver| {
            bg.spawn(async move {
                deliver();
            })
            .detach();
        });
        let local_service = Rc::new(LocalAsyncGitService::with_runner(
            GitCli::default(),
            Arc::clone(&runner),
        ));
        let connector: crate::backend_router::SshConnectorFn = Rc::new({
            let runner = Arc::clone(&runner);
            let stage_calls = Arc::clone(&stage_calls);
            let commit_calls = Arc::clone(&commit_calls);
            let staged = Arc::clone(&staged);
            move |origin| {
                let origin = origin.clone();
                let runner = Arc::clone(&runner);
                let stage_calls = Arc::clone(&stage_calls);
                let commit_calls = Arc::clone(&commit_calls);
                let staged = Arc::clone(&staged);
                Box::pin(async move {
                    let transport = MockSshRpcTransport {
                        stage_calls,
                        commit_calls,
                        staged,
                    };
                    let client = RemoteClient::new(Arc::new(transport));
                    let bundle = Rc::new(RemoteAsyncGitService::with_runner(
                        origin,
                        client,
                        GitBackendCapabilities::remote_basic(false),
                        runner,
                    ))
                    .into_bundle();
                    let caps = ServerCapabilities {
                        protocol_version: PROTOCOL_VERSION,
                        server_version: "0.0.1-ssh-test".to_owned(),
                        read_only: false,
                        compression_zstd: false,
                        max_frame_size: MAX_FRAME_SIZE as u32,
                        max_in_flight: MAX_IN_FLIGHT as u32,
                    };
                    Ok((bundle, caps))
                })
            }
        });
        let router: Rc<dyn BackendRouter> = Rc::new(
            crate::backend_router::DesktopBackendRouter::with_ssh_connector(
                local_service,
                connector,
            ),
        );
        let temp_base =
            std::env::temp_dir().join(format!("githunk-mixed-origin-test-{}", std::process::id()));
        let paths = crate::app::AppBootstrapPaths {
            activity_cache_dir: temp_base.join("activity"),
            reviews_dir: temp_base.join("reviews"),
            settings_path: None,
            keymap_path: None,
            workspaces_path: None,
        };
        let review_store = Rc::new(
            githunk_backend::local_stores::LocalAsyncReviewStore::with_runner(
                githunk_review_ledger::LocalReviewStore::new(paths.reviews_dir.clone()),
                Arc::clone(&runner),
            ),
        );
        let persistence = Rc::new(
            githunk_backend::local_stores::LocalFileAsyncPersistenceStore::with_runner(
                temp_base.join("settings.json"),
                temp_base.join("keymap.json"),
                temp_base.join("workspaces.json"),
                runner,
            ),
        );
        let services = githunk_backend::AppServices {
            router,
            review_store,
            persistence,
            activity: None,
            terminal: None,
        };
        (paths, services)
    };

    let (app, cx) = cx.add_window_view(|window, cx| {
        let (paths, services) = build_services(
            cx.background_executor().clone(),
            Arc::clone(&stage_calls),
            Arc::clone(&commit_calls),
            Arc::clone(&staged),
        );
        let host: Arc<dyn githunk_platform::AppHost> =
            Arc::new(crate::platform_host::DesktopAppHost);
        crate::GitHunk::new_with_services(
            crate::platform_host::load_startup_config(),
            paths,
            services,
            host,
            githunk_ui::ShellPlatformCallbacks::default(),
            window,
            cx,
        )
    });

    // Open both Local and Remote SSH tabs pointing at the exact same filesystem PathBuf.
    app.update(cx, |app, cx| {
        app.tab_state.warm_inactive_repo_budget = 4;
        app.open_repository_for_origin(RepoOrigin::Local, local_canonical.clone(), true, cx);
        app.open_repository_for_origin(ssh_origin.clone(), local_canonical.clone(), true, cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    let (local_idx, ssh_idx, saved_workspaces) = with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let repo_tabs: Vec<_> = app_ref.repository_tabs().collect();
        assert_eq!(
            repo_tabs.len(),
            2,
            "local and SSH tabs sharing the same path must not deduplicate each other"
        );
        let local_tab = repo_tabs
            .iter()
            .find(|t| t.read(cx).origin == RepoOrigin::Local)
            .expect("local tab");
        let ssh_tab = repo_tabs
            .iter()
            .find(|t| t.read(cx).origin == ssh_origin)
            .expect("ssh tab");
        assert_eq!(local_tab.read(cx).root_repo_path, local_canonical);
        assert_eq!(ssh_tab.read(cx).root_repo_path, local_canonical);
        let ssh_snap = ssh_tab
            .read(cx)
            .snapshot
            .as_ref()
            .expect("ssh snapshot loaded");
        assert_eq!(ssh_snap.branch, "ssh-main");
        assert_eq!(
            app_ref.remote_connection_badge,
            Some(RemoteConnectionBadge {
                kind: RemoteStatusKind::Connected,
                label: "SSH · dev@buildbox".into(),
                detail: Some("0.0.1-ssh-test".into()),
            })
        );
        assert_eq!(app_ref.tab_state.workspaces.repositories().len(), 2);

        let local_idx = app_ref
            .app_tab_index(AppTabId::Repository(local_tab.read(cx).id))
            .expect("local tab index");
        let ssh_idx = app_ref
            .app_tab_index(AppTabId::Repository(ssh_tab.read(cx).id))
            .expect("ssh tab index");
        (local_idx, ssh_idx, app_ref.tab_state.workspaces.clone())
    });

    // Switching between Local and SSH tabs updates StatusBar connection badge.
    app.update(cx, |app, cx| app.activate_app_tab(local_idx, cx));
    with_app(cx, |cx| {
        assert_eq!(app.read(cx).remote_connection_badge, None);
    });
    app.update(cx, |app, cx| app.activate_app_tab(ssh_idx, cx));
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).remote_connection_badge,
            Some(RemoteConnectionBadge {
                kind: RemoteStatusKind::Connected,
                label: "SSH · dev@buildbox".into(),
                detail: Some("0.0.1-ssh-test".into()),
            })
        );
    });

    // Stage and commit on the SSH tab routes strictly to SSH RPC transport.
    app.update(cx, |app, cx| {
        app.stage_path(PathBuf::from("remote.txt"), false, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.apply_commit_inputs(
                "remote ssh commit".to_owned(),
                String::new(),
                false,
                window,
                cx,
            );
        });
    });
    app.update(cx, |app, cx| app.commit_active(cx));
    cx.run_until_parked();

    assert!(
        stage_calls.load(Ordering::SeqCst) >= 1,
        "staging on SSH tab should route through MockSshRpcTransport"
    );
    assert_eq!(
        commit_calls.load(Ordering::SeqCst),
        1,
        "committing on SSH tab should route through MockSshRpcTransport"
    );
    let local_after_rev_count = rev_count(&local_repo.path);
    assert_eq!(
        local_after_rev_count, local_initial_rev_count,
        "SSH commit must not touch the local repository at the same path"
    );

    // Session restore preserves remote SSH entries even when their path does not exist locally.
    let mut restore_store = saved_workspaces;
    let nonexistent_remote = PathBuf::from("/srv/nonexistent-remote-repo");
    let remote_only_id = restore_store.record_repository_with_origin(
        ssh_origin.clone(),
        &nonexistent_remote,
        None,
        |p| p.to_path_buf(),
    );
    let mut restored_tab_ids = restore_store.tabs().to_vec();
    restored_tab_ids.push(remote_only_id);
    restore_store.set_session_tabs(restored_tab_ids.clone(), Some(restored_tab_ids[0].clone()));

    let (restored_app, restore_cx) = cx.add_window_view(|window, cx| {
        let (paths, services) = build_services(
            cx.background_executor().clone(),
            Arc::clone(&stage_calls),
            Arc::clone(&commit_calls),
            Arc::clone(&staged),
        );
        let mut startup = crate::platform_host::load_startup_config();
        startup.workspaces = restore_store;
        let host: Arc<dyn githunk_platform::AppHost> =
            Arc::new(crate::platform_host::DesktopAppHost);
        crate::GitHunk::new_with_services(
            startup,
            paths,
            services,
            host,
            githunk_ui::ShellPlatformCallbacks::default(),
            window,
            cx,
        )
    });
    restored_app.update(restore_cx, |app, cx| {
        app.restore_repositories(cx);
    });
    restore_cx.run_until_parked();
    restore_cx.run_until_parked();
    with_app(restore_cx, |cx| {
        let restored_remote_only = restored_app.read(cx).repository_tabs().any(|tab| {
            let t = tab.read(cx);
            t.origin == ssh_origin && t.root_repo_path == nonexistent_remote
        });
        assert!(
            restored_remote_only,
            "restore_repositories must preserve non-local remote SSH paths without local exists() pruning"
        );
    });
    let _ = fs::remove_dir_all(
        std::env::temp_dir().join(format!("githunk-mixed-origin-test-{}", std::process::id())),
    );
}
