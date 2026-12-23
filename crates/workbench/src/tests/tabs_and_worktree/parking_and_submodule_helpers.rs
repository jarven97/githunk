use super::super::*;
use super::*;

pub(super) fn run_repository_tabs_scroll_and_reorder(cx: &mut gpui_kit::TestAppContext) {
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

pub(super) fn run_submodule_entry_requires_double_click(cx: &mut gpui_kit::TestAppContext) {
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

pub(super) fn run_open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error(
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

pub(super) fn run_tab_context_menu_batch_close_and_side_aware_reorder(
    cx: &mut gpui_kit::TestAppContext,
) {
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

pub(super) fn run_mru_inactive_repository_parking_and_transparent_wakeup(
    cx: &mut gpui_kit::TestAppContext,
) {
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

pub(super) fn run_entering_submodule_preserves_top_level_tab_id_and_restores_root_repo(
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

pub(super) fn run_activity_host_callbacks_do_not_reentrantly_update_githunk(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_empty(cx);

    // 1. Switching from Hub to an Activity dimension invokes `select_dimension`
    //    while `&mut GitHunk` is leased (which calls both `persist_preferences`
    //    and `recompute_aggregation`).
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.tab_state.hub_section = crate::HubSection::Activity;
            let svc = app
                .ensure_activity_configured(cx)
                .expect("activity runtime service");
            svc.select_dimension(githunk_plugin_api::ActivityDimension::Author, window, cx);
            cx.notify();
        });
    });

    // 2. Toggling the Activity sidebar from the status bar invokes
    //    `set_sidebar_collapsed` while `&mut GitHunk` is leased.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let svc = app
                .ensure_activity_configured(cx)
                .expect("activity runtime service");
            svc.set_sidebar_collapsed(true, window, cx);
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
                Some(githunk_plugin_api::ActivityLaunchTarget::AllRepositories),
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
            let svc = app
                .ensure_activity_configured(cx)
                .expect("activity runtime service");
            let _ = app.activity_host_state.read(cx).repo_sources();
            svc.select_dimension(
                githunk_plugin_api::ActivityDimension::MonthlyReport,
                window,
                cx,
            );
            app.open_activity(
                Some(githunk_plugin_api::ActivityLaunchTarget::MonthlyReport {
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
        let svc = app
            .plugins
            .services()
            .get::<githunk_plugin_api::ActivityRuntimeServiceKey>()
            .expect("activity runtime service mounted");
        assert!(svc.has_mounted_view(), "activity view mounted");
        assert_eq!(svc.is_sidebar_collapsed(cx), Some(false));
    });
}

pub(super) fn new_test_web_app(
    endpoint: &str,
    persistence: std::rc::Rc<githunk_backend::MemoryAsyncPersistenceStore>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<crate::AppShell>,
) -> (crate::AppShell, githunk_core::RepoOrigin) {
    let web_origin = githunk_core::RepoOrigin::RemoteWeb {
        endpoint: endpoint.to_owned(),
    };
    let bundle = std::rc::Rc::new(githunk_backend::RepoServiceBundle {
        origin: web_origin.clone(),
        read: std::rc::Rc::new(githunk_backend::NoopRepoReadService),
        write: std::rc::Rc::new(githunk_backend::NoopRepoWriteService),
        advanced: std::rc::Rc::new(githunk_backend::UnsupportedAdvancedService),
        watch: std::rc::Rc::new(githunk_backend::NoopRepoWatchService),
        capabilities: githunk_backend::GitBackendCapabilities::remote_basic(false),
    });
    let router = std::rc::Rc::new(githunk_backend::StaticBackendRouter::new(
        bundle,
        githunk_backend::OriginConnectionState::Connected {
            server_version: "test".to_owned(),
            read_only: false,
        },
    ));
    let services = githunk_backend::AppServices {
        router,
        persistence,
        activity: None,
        terminal: None,
    };
    let test_dir = std::env::temp_dir().join(format!(
        "githunk-web-test-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let paths = crate::shell::AppBootstrapPaths {
        activity_cache_dir: test_dir.join("activity"),
        reviews_dir: test_dir.join("reviews"),
        settings_path: None,
        keymap_path: None,
        workspaces_path: None,
    };
    let callbacks = githunk_ui::ShellPlatformCallbacks::default();
    let host: std::sync::Arc<dyn githunk_platform::AppHost> = std::sync::Arc::new(TestWebHost);
    let app = crate::AppShell::new_with_services(
        crate::platform_host::load_startup_config(),
        paths,
        services,
        host,
        callbacks,
        window,
        cx,
    );
    (app, web_origin)
}
