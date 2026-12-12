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
    let (app, cx) = cx.add_window_view(GitHunk::new);
    let record_path = std::env::temp_dir().join(format!(
        "githunk-startup-recent-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    app.update(cx, |app, cx| {
        app.tab_state.recent_repositories_path = Some(record_path.clone());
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
    let saved = RecentRepositories::load(&record_path);
    assert!(saved.paths().contains(&repo_path));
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
    let mut record = RecentRepositories::default();
    record.record(&first_path);
    record.record(&second_path);
    record.record(&missing);
    record.set_active(&first_path);
    crate::recent_repositories::save(&record_path, &record)
        .expect("save recent repository fixture");

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(GitHunk::new);
    app.update(cx, |app, cx| {
        app.tab_state.recent_repositories_path = Some(record_path.clone());
        app.tab_state.recent_repositories = RecentRepositories::load(&record_path);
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
    let saved = RecentRepositories::load(&record_path);
    assert!(!saved.paths().contains(&missing));
    assert!(saved.paths().contains(&first_path));
    assert!(saved.paths().contains(&second_path));
    assert_eq!(saved.paths().last(), Some(&first_path));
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
        assert!(app.tab_state.recent_repositories.paths().contains(&path));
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
    let mut record = RecentRepositories::default();
    record.record(&repo.path);
    let record_path = std::env::temp_dir().join(format!(
        "githunk-restore-focus-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    crate::recent_repositories::save(&record_path, &record).expect("save restore focus fixture");
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        app.tab_state.recent_repositories_path = Some(record_path.clone());
        app.tab_state.recent_repositories = RecentRepositories::load(&record_path);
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
    let mut record = RecentRepositories::default();
    record.set_active(&missing);
    let record_path = std::env::temp_dir().join(format!(
        "githunk-failed-restore-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    crate::recent_repositories::save(&record_path, &record).expect("save failed restore fixture");
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        app.tab_state.recent_repositories_path = Some(record_path.clone());
        app.tab_state.recent_repositories = RecentRepositories::load(&record_path);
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
    let saved = crate::recent_repositories::RecentRepositories::load(&record_path);
    assert!(saved.is_empty());
    assert!(saved.active_path().is_none());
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
    let mut record = RecentRepositories::default();
    record.set_active(&existing);
    let record_path = std::env::temp_dir().join(format!(
        "githunk-existing-restore-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    crate::recent_repositories::save(&record_path, &record).expect("save existing restore fixture");
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        app.tab_state.recent_repositories_path = Some(record_path.clone());
        app.tab_state.recent_repositories = RecentRepositories::load(&record_path);
        app.restore_repositories(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Hub);
        assert!(app.repository_tabs().next().is_none());
        assert_eq!(
            app.tab_state.recent_repositories.paths(),
            vec![existing.clone()]
        );
        assert_eq!(
            app.tab_state.recent_repositories.active_path(),
            Some(existing.clone())
        );
        assert_eq!(app.tab_state.last_active_repository, Some(existing.clone()));
    });
    let saved = crate::recent_repositories::RecentRepositories::load(&record_path);
    assert_eq!(saved.paths(), vec![existing.clone()]);
    assert_eq!(saved.active_path(), Some(existing.clone()));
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
        app.tab_state.recent_repositories.record(&restored_path);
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
                .recent_repositories
                .paths()
                .contains(&restored_path)
        );
    });
}

fn run_restore_keeps_repository_closed_while_loading(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let restored_path = repo.snapshot.context.work_dir.clone();
    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        app.tab_state.recent_repositories.record(&restored_path);
        app.tab_state.recent_repositories.set_active(&restored_path);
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
            app.tab_state.recent_repositories.paths(),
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
    app.update(cx, |app, cx| {
        app.tab_state.recent_repositories.record(&first_path);
        app.tab_state.recent_repositories.record(&second_path);
        app.tab_state
            .recent_repositories
            .set_tab_order(&[first_path.clone(), second_path.clone()]);
        app.tab_state.recent_repositories.set_active(&first_path);
        app.restore_repositories(cx);
        // The user picks the other restored tab while the recorded one is
        // still loading.
        let index = app
            .app_tab_index(AppTabId::Repository(2))
            .expect("second restored repository tab");
        app.activate_app_tab(index, cx);
    });
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(2));
        assert_eq!(
            app.tab_state.recent_repositories.active_path(),
            Some(second_path)
        );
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
        app.tab_state.recent_repositories.record(&restored_path);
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
        app.tab_state.recent_repositories.record(&first_path);
        app.tab_state.recent_repositories.record(&second_path);
        app.tab_state.recent_repositories.record(&third_path);
        app.tab_state.recent_repositories.set_active(&second_path);
        app.tab_state.recent_repositories.set_tab_order(&[
            first_path.clone(),
            second_path.clone(),
            third_path.clone(),
        ]);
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
        assert!(app.tab_state.pending_repositories.contains(&second_path));
        assert!(!app.tab_state.pending_repositories.contains(&first_path));
        assert!(!app.tab_state.pending_repositories.contains(&third_path));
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
        assert_eq!(
            app.watcher.watched_worktree.as_deref(),
            Some(second_path.as_path())
        );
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
        assert_eq!(
            app.watcher.watched_worktree.as_deref(),
            Some(third_path.as_path())
        );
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
    let (app, cx) = cx.add_window_view(GitHunk::new);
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
            app.tab_state.tabs.push(AppTab::repository(id, repository));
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
        assert_eq!(
            app.tab_state.recent_repositories.tab_paths(),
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
    let (app, cx) = cx.add_window_view(GitHunk::new);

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
            app.tab_state.tabs.push(AppTab::repository(id, tab));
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
        branches: vec!["main".to_owned()],
        remote_branches: Vec::new(),
        tags: Vec::new(),
        remotes: Vec::new(),
        remote_url: None,
        branch_tips: vec![("main".to_owned(), [0u8; 20])],
        branch_upstreams: Vec::new(),
        tag_tips: Vec::new(),
        merge_head: None,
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
    };
    tab.apply_snapshot(sub_snapshot);
    assert_eq!(GitHunk::persisted_tab_path_fast(&tab), parent);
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
    let (app, cx) = cx.add_window_view(GitHunk::new);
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

    assert!(cx.debug_bounds("toolbar-busy-indicator").is_none());
    assert!(
        cx.debug_bounds("titlebar-nprogress-bar").is_none(),
        "titlebar progress bar should be hidden while idle"
    );
    assert!(
        cx.debug_bounds("titlebar-nprogress-pet").is_none(),
        "titlebar pet should be hidden while idle"
    );
    assert!(cx.debug_bounds("titlebar-nprogress-spinner").is_none());
    let settings_before = cx.update(|window, _| window.find("titlebar-settings").bounds());

    // 1. Branch switch (tab.busy) triggers bottom progress bar + pet follower, keeping settings static.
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
    assert!(
        cx.debug_bounds("titlebar-nprogress-spinner").is_none(),
        "settings icon must no longer spin during nprogress"
    );
    let titlebar = cx
        .debug_bounds("app-titlebar")
        .expect("app titlebar bounds");
    let bar = cx
        .debug_bounds("titlebar-nprogress-bar")
        .expect("nprogress bar must render at bottom of titlebar");
    let pet = cx
        .debug_bounds("titlebar-nprogress-pet")
        .expect("nprogress pet must render along the progress bar");
    let settings_during = cx.update(|window, _| window.find("titlebar-settings").bounds());
    assert_eq!(
        settings_during, settings_before,
        "settings button bounds must not shift when progress activates"
    );
    assert!(
        (f32::from(bar.bottom()) - (f32::from(titlebar.bottom()) - 1.0)).abs() <= 0.5,
        "nprogress bar should align to y=37..39px (1px above titlebar bottom): bar={bar:?}, titlebar={titlebar:?}"
    );
    assert!(
        pet.bottom() <= bar.top() + gpui_kit::px(0.5),
        "nprogress pet should sit above the progress bar: pet={pet:?}, bar={bar:?}"
    );

    // 2. Completing operation hides the nprogress bar & spinner after finish hold.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active repository tab");
        tab.update(cx, |tab, cx| {
            tab.busy = None;
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    assert!(cx.debug_bounds("titlebar-nprogress-pet").is_none());

    // 3. Background/automatic refreshing alone does NOT trigger titlebar progress.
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
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    assert!(cx.debug_bounds("titlebar-nprogress-pet").is_none());
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active repository tab");
        tab.update(cx, |tab, cx| {
            tab.refreshing = false;
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // 4. Manual refreshing, Pull, and Push activate the same titlebar nprogress UI.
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
        assert!(cx.debug_bounds("titlebar-nprogress-bar").is_some());
        assert!(cx.debug_bounds("titlebar-nprogress-pet").is_some());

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
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
        assert!(cx.debug_bounds("titlebar-nprogress-pet").is_none());
    }
}

#[gpui_kit::test]
fn settings_page_opens_cleanly_without_group_box_outlines(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(GitHunk::new);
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
    let (app, cx) = cx.add_window_view(GitHunk::new);
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
        app.settings_form.settings.tab_bar_display_mode =
            crate::settings::TabBarDisplayMode::WorkspaceGroups;
        app.tab_state.workspaces.create_workspace(
            "Group A".to_owned(),
            crate::workspaces::WorkspaceColor::Blue,
            None,
            vec![repo.path.clone()],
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
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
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

    let titlebar = cx
        .debug_bounds("app-titlebar")
        .expect("app titlebar bounds");
    let bar = cx
        .debug_bounds("titlebar-nprogress-bar")
        .expect("nprogress bar must render when busy");
    assert_eq!(bar.size.height, gpui_kit::px(2.0));
    assert!((f32::from(bar.bottom()) - (f32::from(titlebar.bottom()) - 1.0)).abs() <= 0.5);
    let underline = cx
        .debug_bounds("tabbar-ws-group-underline")
        .expect("workspace group underline should stay visible while progress bar is active");
    assert!(
        (f32::from(bar.bottom()) - f32::from(underline.bottom())).abs() <= 0.5,
        "nprogress bar and workspace group underline must align vertically: bar={bar:?}, underline={underline:?}"
    );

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
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    assert!(
        cx.debug_bounds("tabbar-ws-group-underline").is_some(),
        "workspace group underline should return once progress bar finishes"
    );
}

#[gpui_kit::test]
fn watcher_scoped_refresh_does_not_trigger_titlebar_progress(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(GitHunk::new);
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
    assert!(cx.debug_bounds("titlebar-nprogress-spinner").is_none());

    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    assert!(cx.debug_bounds("titlebar-nprogress-spinner").is_none());
}

#[gpui_kit::test]
fn titlebar_nprogress_is_isolated_per_tab_across_tab_switches(cx: &mut gpui_kit::TestAppContext) {
    let repo1 = test_repo();
    let repo2 = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(GitHunk::new);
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

    app.update(cx, |app, cx| {
        let tab1 = app.repository_tab(tab1_id, cx).expect("tab1");
        tab1.update(cx, |tab, cx| {
            tab.busy = Some("Pulling…".to_owned());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(320));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let progress_before_switch = app.read_with(cx, |app, _| {
        let state = app
            .titlebar_progress
            .get(&tab1_id)
            .expect("tab1 progress state");
        assert!(state.active && !state.finishing);
        assert!(state.progress > 0.15 && state.progress < 0.95);
        state.progress
    });
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_some());

    // Switching to an idle tab hides the bar without completing tab1's progress.
    app.update(cx, |app, cx| app.activate_app_tab(tab2_index, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    assert!(cx.debug_bounds("titlebar-nprogress-spinner").is_none());
    app.read_with(cx, |app, _| {
        let state = app
            .titlebar_progress
            .get(&tab1_id)
            .expect("tab1 progress preserved while inactive");
        assert!(state.active);
        assert!(!state.finishing);
        assert!(state.progress >= progress_before_switch && state.progress < 1.0);
    });

    // Switching back resumes tab1's progress cleanly rather than restarting from 0.08.
    app.update(cx, |app, cx| app.activate_app_tab(tab1_index, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_some());
    assert!(cx.debug_bounds("titlebar-nprogress-pet").is_some());
    app.read_with(cx, |app, _| {
        let state = app
            .titlebar_progress
            .get(&tab1_id)
            .expect("tab1 progress active on return");
        assert!(state.active && !state.finishing);
        assert!(state.progress >= progress_before_switch);
    });
}

#[gpui_kit::test]
fn titlebar_nprogress_fades_in_glides_and_fades_out_smoothly(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(GitHunk::new);
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

    // Start operation: fades in from partial opacity and low initial progress.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.busy = Some("Pulling…".to_owned());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let initial_progress = app.read_with(cx, |app, _| {
        let state = app.titlebar_progress.get(&tab_id).expect("initial state");
        assert!(state.active && !state.finishing);
        assert!(state.opacity >= 0.35 && state.opacity < 1.0);
        assert!(state.progress <= 0.1);
        state.progress
    });

    // After 80ms (five 16ms frames), opacity reaches 1.0 and progress advances smoothly.
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(80));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, _| {
        let state = app.titlebar_progress.get(&tab_id).expect("active state");
        assert!((state.opacity - 1.0).abs() < 0.001);
        assert!(state.progress > initial_progress);
    });

    // Completing operation glides progress toward 1.0, then fades opacity out before removal.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.busy = None;
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(96));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, _| {
        let state = app
            .titlebar_progress
            .get(&tab_id)
            .expect("still fading out");
        assert!(state.finishing);
        assert!((state.progress - 1.0).abs() < 0.001);
        assert!(state.opacity < 1.0 && state.opacity > 0.0);
    });
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_some());

    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(100));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, _| {
        assert!(app.titlebar_progress.get(&tab_id).is_none());
    });
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
}

#[gpui_kit::test]
fn settings_progress_pet_persists_and_toggles_pet_on_nprogress_bar(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(GitHunk::new);
    let path = std::env::temp_dir().join(format!(
        "githunk-progress-pet-{}-{}.json",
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

    cx.update(|window, cx| window.click("settings-progress-pet-rocket", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(
            app.settings_form.settings.progress_pet,
            crate::settings::ProgressPet::Rocket
        );
        assert!(app.titlebar_progress_preview.active);
    });
    assert!(
        cx.debug_bounds("titlebar-nprogress-bar").is_some(),
        "selecting a pet in settings should preview the titlebar progress bar"
    );
    assert!(
        cx.debug_bounds("titlebar-nprogress-pet").is_some(),
        "selecting rocket in settings should preview the pet along the bar"
    );
    assert_eq!(
        crate::settings::AppSettings::load(&path).progress_pet,
        crate::settings::ProgressPet::Rocket
    );

    // Mid-preview (~600ms): bar and pet remain visible and progress advances.
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_some());
    assert!(cx.debug_bounds("titlebar-nprogress-pet").is_some());

    // After ~1.8s total: top titlebar preview auto-hides, while the inline
    // persistent preview stage below the buttons remains visible.
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(1200));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("titlebar-nprogress-bar").is_none(),
        "settings titlebar progress preview should auto-hide after ~1.6s"
    );
    assert!(
        cx.debug_bounds("settings-progress-pet-preview").is_some(),
        "inline persistent preview stage should stay visible in settings"
    );
    assert!(
        cx.debug_bounds("settings-progress-pet-preview-pet").is_some(),
        "inline persistent preview pet should stay visible when rocket is selected"
    );

    cx.update(|window, cx| window.click("settings-progress-pet-none", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_some());
    assert!(cx.debug_bounds("titlebar-nprogress-pet").is_none());
    assert!(cx.debug_bounds("settings-progress-pet-preview").is_some());
    assert!(cx.debug_bounds("settings-progress-pet-preview-pet").is_none());
    app.update(cx, |app, cx| {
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
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_some());
    assert!(
        cx.debug_bounds("titlebar-nprogress-pet").is_none(),
        "pet must be hidden when ProgressPet::None is selected"
    );

    app.update(cx, |app, cx| {
        app.set_progress_pet(crate::settings::ProgressPet::Dog, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let bar = cx
        .debug_bounds("titlebar-nprogress-bar")
        .expect("nprogress bar bounds");
    let dog = cx
        .debug_bounds("titlebar-nprogress-pet")
        .expect("dog pet bounds");
    assert!(
        dog.bottom() <= bar.top() + gpui_kit::px(0.5),
        "dog pet should sit on top of the progress bar: dog={dog:?}, bar={bar:?}"
    );

    app.update(cx, |app, cx| {
        app.set_progress_pet(crate::settings::ProgressPet::Rocket, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let rocket = cx
        .debug_bounds("titlebar-nprogress-pet")
        .expect("rocket pet bounds");
    assert!(
        f32::from(rocket.size.width) >= 24.0 && f32::from(rocket.size.height) >= 16.0,
        "rocket pet should be larger than default icon size: rocket={rocket:?}"
    );
    let bar_center_y = (f32::from(bar.top()) + f32::from(bar.bottom())) * 0.5;
    let rocket_center_y = (f32::from(rocket.top()) + f32::from(rocket.bottom())) * 0.5;
    assert!(
        (rocket_center_y - bar_center_y).abs() <= 1.0,
        "rocket pet should vertically align with progress bar centerline: rocket={rocket:?}, bar={bar:?}"
    );

    fs::remove_file(path).expect("remove progress pet settings fixture");
}

#[gpui_kit::test]
fn titlebar_nprogress_tracks_repository_loading_stages(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(GitHunk::new);

    // 1. Opening a repository immediately activates titlebar progress while `tab.loading` is true.
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("titlebar-nprogress-bar").is_some(),
        "titlebar progress must appear while initial repository load is in flight"
    );

    // Once initial load settles and finish fade completes, progress hides.
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());

    // 2. Head-only bootstrap (working_tree_loading + local/remote refs loading) keeps progress active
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
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_some());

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
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());

    // 3. Full-repo file tree scan (`repo_files_loading`) activates titlebar progress.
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
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_some());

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
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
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
    let (app, cx) = cx.add_window_view(GitHunk::new);
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.run_until_parked();

    let tab = cx.read(|cx| app.read(cx).active_tab().expect("active tab"));
    let tab_id = cx.read(|cx| tab.read(cx).id);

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
    let initial_gen = cx.read(|cx| {
        app.read(cx)
            .titlebar_progress
            .get(&tab_id)
            .map(|state| state.generation)
    });
    assert!(
        initial_gen.is_some(),
        "titlebar progress state must be created for branch switch"
    );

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
        "post-operation refresh_tab must keep titlebar progress continuous"
    );
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let during_refresh = cx.read(|cx| {
        app.read(cx)
            .titlebar_progress
            .get(&tab_id)
            .map(|state| (state.active, state.finishing, state.generation))
    });
    assert_eq!(
        during_refresh,
        Some((true, false, initial_gen.unwrap())),
        "titlebar progress must not enter finishing or restart with a new generation"
    );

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
