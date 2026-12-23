use super::super::*;

pub(super) fn run_status_bar_log_toggle_opens_filters_copies_and_clears_log_panel(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let cli = GitCli::default();
    githunk_git_core::oplog::repo_action(&repo.path, "ui-test", "repo opened");
    let _ = cli.output(
        &repo.path,
        &["rev-parse", "--verify", "refs/heads/no-such-branch-for-log"],
        None,
    );

    let (app, cx) = mount_repo(cx, &repo);
    assert_eq!(cx.debug_bounds("log-panel"), None);

    let toggle_bounds = cx
        .debug_bounds("status-bar-log-toggle")
        .expect("status bar log toggle button");
    cx.simulate_click(toggle_bounds.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(cx.debug_bounds("log-panel").is_some());
    with_app(cx, |cx| assert!(app.read(cx).bottom_panel.log_panel_open));

    let errors_btn = cx
        .debug_bounds("log-panel-filter-errors")
        .expect("errors filter button");
    cx.simulate_click(errors_btn.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        assert!(app.read(cx).bottom_panel.log_panel_errors_only)
    });

    let copy_btn = cx
        .debug_bounds("log-panel-copy-all")
        .expect("copy all button");
    cx.simulate_click(copy_btn.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    with_app(cx, |cx| {
        let copied = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        assert!(
            copied.contains("no-such-branch-for-log"),
            "expected copied failed command in {copied:?}"
        );
        assert!(!copied.contains("[action] ui-test"));
    });

    let clear_btn = cx.debug_bounds("log-panel-clear").expect("clear button");
    cx.simulate_click(clear_btn.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        githunk_git_core::oplog::entries_for_directories(std::slice::from_ref(&repo.path))
            .is_empty()
    );

    let close_btn = cx.debug_bounds("log-panel-close").expect("close button");
    cx.simulate_click(close_btn.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(cx.debug_bounds("log-panel"), None);
}

pub(super) fn run_dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _locale_guard = crate::lock_locale_for_test();
    rust_i18n::set_locale("en");
    let repo = test_repo();
    let (_, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(
        cx.update(|window, _| window.try_find("dock-area").is_some()),
        "workspace uses gpui-kit DockArea"
    );
    assert!(width(cx, "workspace-sidebar") > 0.0);
    assert!(width(cx, "workspace-center") > 0.0);
    assert!(width(cx, "workspace-inspector") > 0.0);

    let log_toggle = cx
        .debug_bounds("status-bar-log-toggle")
        .expect("status bar log toggle");
    assert!(
        log_toggle.size.width <= log_toggle.size.height + gpui_kit::px(8.),
        "status bar log toggle should be icon-only, got {:?}",
        log_toggle.size
    );

    let add_repo = cx.update(|window, _| window.find("titlebar-add-repository").bounds());
    let settings = cx.update(|window, _| window.find("titlebar-settings").bounds());
    assert!(
        settings.left() - add_repo.right() >= gpui_kit::px(12.),
        "titlebar settings icon should have clear gap after add button: add={add_repo:?}, settings={settings:?}"
    );
}

pub(super) fn run_status_bar_panel_toggles(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(element_exists(cx, "status-bar-sidebar-toggle".into()));
    assert!(element_exists(cx, "status-bar-inspector-toggle".into()));
    assert!(width(cx, "workspace-inspector") > 0.0);

    let center_before = width(cx, "workspace-center");
    cx.update(|window, cx| window.click("status-bar-inspector-toggle", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(cx.debug_bounds("workspace-inspector").is_none());
    assert!(cx.debug_bounds("workspace-inspector-rail").is_none());
    assert!(width(cx, "workspace-center") > center_before);
    with_app(cx, |cx| assert!(app.read(cx).inspector_collapsed));

    cx.update(|window, cx| window.click("status-bar-inspector-toggle", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(cx.debug_bounds("workspace-inspector").is_some());
    assert_eq!(width(cx, "workspace-center"), center_before);
    with_app(cx, |cx| assert!(!app.read(cx).inspector_collapsed));
}

pub(super) fn run_bottom_panel_switches_between_terminal_repo_log_and_app_log(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::{BottomPanelTab, app_log};
    use std::time::Instant;

    let _locale_guard = crate::lock_locale_for_test();
    rust_i18n::set_locale("en");
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };

    // 1. On Welcome tab (no open repository), status-bar Console toggle is available and Console is initially closed.
    let (app, cx) = mount_empty(cx);
    draw_frames(cx);
    assert!(
        cx.debug_bounds("status-bar-log-toggle").is_some(),
        "status bar log toggle should be visible on Welcome tab"
    );
    assert_eq!(cx.debug_bounds("log-panel"), None);
    assert_eq!(cx.debug_bounds("non-repo-bottom-log-panel"), None);

    // 2. Open two repositories, open Console, verify Welcome/Settings switch to the non-repo console panel,
    // switch bottom panel tabs, verify App Log timings/filters,
    // and confirm Terminal sessions are isolated per repository tab and cleaned on close.
    let repo_a = test_repo();
    let repo_b = test_repo();
    let repo_a_dir = repo_a.snapshot.context.work_dir.clone();
    let repo_b_dir = repo_b.snapshot.context.work_dir.clone();
    let marker = "bottom-panel-app-log-marker";
    let started = Instant::now();
    app_log::timed("repo", "load-snapshot", format!("{marker} ok"), started);
    app_log::warn("git", "fetch", format!("{marker} warn"));
    app_log::error("git", "fetch", format!("{marker} failed"));

    app.update(cx, |app, cx| app.open_repository(repo_a.path.clone(), cx));
    draw_frames(cx);
    app.update(cx, |app, cx| app.open_repository(repo_b.path.clone(), cx));
    draw_frames(cx);

    let toggle = cx
        .debug_bounds("status-bar-log-toggle")
        .expect("status bar log toggle should be visible on repository tab");
    cx.simulate_click(toggle.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert!(cx.debug_bounds("log-panel").is_some());

    // Switching to Settings or Hub automatically hides the repository Dock console
    // (non-repo pages keep an isolated open state, closed by default) while preserving
    // the repository console open state for when the user switches back.
    app.update(cx, |app, cx| app.open_settings(cx));
    draw_frames(cx);
    assert!(cx.debug_bounds("status-bar-log-toggle").is_some());
    assert_eq!(cx.debug_bounds("non-repo-bottom-log-panel"), None);
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(app_ref.bottom_panel.log_panel_open);
        assert!(!app_ref.bottom_panel.non_repo_log_panel_open);
        assert!(!app_ref.is_active_log_panel_open());
    });

    // Explicitly toggling Console on Settings opens the non-repo console panel
    // and hides repository-only tabs (Repo Log and Reflog).
    let settings_toggle = cx
        .debug_bounds("status-bar-log-toggle")
        .expect("status bar log toggle on settings");
    cx.simulate_click(settings_toggle.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert!(cx.debug_bounds("non-repo-bottom-log-panel").is_some());
    assert!(cx.debug_bounds("bottom-panel-tab-terminal").is_some());
    assert!(cx.debug_bounds("bottom-panel-tab-app").is_some());
    assert_eq!(cx.debug_bounds("bottom-panel-tab-repo"), None);
    assert_eq!(cx.debug_bounds("bottom-panel-tab-reflog"), None);

    app.update(cx, |app, cx| app.open_hub(cx));
    draw_frames(cx);
    assert!(cx.debug_bounds("status-bar-log-toggle").is_some());
    assert!(cx.debug_bounds("non-repo-bottom-log-panel").is_some());
    assert!(cx.debug_bounds("bottom-panel-tab-terminal").is_some());
    assert!(cx.debug_bounds("bottom-panel-tab-app").is_some());
    assert_eq!(cx.debug_bounds("bottom-panel-tab-repo"), None);
    assert_eq!(cx.debug_bounds("bottom-panel-tab-reflog"), None);

    // Closing the non-repo console panel must NOT close the repository dock state.
    let hub_toggle = cx
        .debug_bounds("status-bar-log-toggle")
        .expect("status bar log toggle on hub");
    cx.simulate_click(hub_toggle.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert_eq!(cx.debug_bounds("non-repo-bottom-log-panel"), None);
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(app_ref.bottom_panel.log_panel_open);
        assert!(!app_ref.bottom_panel.non_repo_log_panel_open);
    });

    // Switching back to a repository tab automatically restores the repository console dock.
    let tab_b_index_initial = with_app(cx, |cx| {
        app.read(cx)
            .tab_state
            .tabs
            .iter()
            .position(|tab| {
                tab.repository
                    .as_ref()
                    .is_some_and(|repo| repo.read(cx).active_worktree == repo_b_dir)
            })
            .expect("repo_b tab")
    });
    app.update(cx, |app, cx| app.activate_app_tab(tab_b_index_initial, cx));
    draw_frames(cx);
    assert!(cx.debug_bounds("log-panel").is_some());
    assert!(cx.debug_bounds("bottom-panel-tab-repo").is_some());
    assert!(cx.debug_bounds("bottom-panel-tab-reflog").is_some());

    let tab_b_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    let tab_a_index = with_app(cx, |cx| {
        app.read(cx)
            .tab_state
            .tabs
            .iter()
            .position(|tab| {
                tab.repository
                    .as_ref()
                    .is_some_and(|repo| repo.read(cx).active_worktree == repo_a_dir)
            })
            .expect("repo_a tab")
    });
    let tab_a_id = with_app(cx, |cx| {
        app.read(cx).tab_state.tabs[tab_a_index]
            .repository
            .as_ref()
            .unwrap()
            .read(cx)
            .id
    });

    // Switch to Repo Log tab on active repository.
    let repo_tab_btn = cx
        .debug_bounds("bottom-panel-tab-repo")
        .expect("repo log tab");
    cx.simulate_click(repo_tab_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).bottom_panel.bottom_panel_tab,
            BottomPanelTab::RepoLog
        );
    });

    // Switch to App Log tab, filter errors, copy all, clear.
    let app_tab_btn = cx
        .debug_bounds("bottom-panel-tab-app")
        .expect("app log tab");
    cx.simulate_click(app_tab_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).bottom_panel.bottom_panel_tab,
            BottomPanelTab::AppLog
        );
    });
    let warnings_btn = cx
        .debug_bounds("app-log-filter-warnings")
        .expect("app log warnings filter");
    cx.simulate_click(warnings_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).bottom_panel.app_log_filter,
            crate::ui::AppLogFilter::Warnings
        );
    });
    let copy_btn = cx
        .debug_bounds("app-log-copy-all")
        .expect("app log copy all");
    cx.simulate_click(copy_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        let copied = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        assert!(
            copied.contains(&format!("{marker} warn")),
            "expected warn marker in copied app log: {copied:?}"
        );
        assert!(!copied.contains(&format!("{marker} failed")));
        assert!(!copied.contains(&format!("{marker} ok")));
    });

    let errors_btn = cx
        .debug_bounds("app-log-filter-errors")
        .expect("app log errors filter");
    cx.simulate_click(errors_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).bottom_panel.app_log_filter,
            crate::ui::AppLogFilter::Errors
        );
    });
    cx.simulate_click(copy_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        let copied = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        assert!(
            copied.contains(&format!("{marker} failed")),
            "expected error marker in copied app log: {copied:?}"
        );
        assert!(!copied.contains(&format!("{marker} warn")));
        assert!(!copied.contains(&format!("{marker} ok")));
    });

    // Disable filter to verify timed entry copies cleanly, then clear.
    let all_btn = cx
        .debug_bounds("app-log-filter-all")
        .expect("app log all filter");
    cx.simulate_click(all_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    cx.simulate_click(copy_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        let copied = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        assert!(
            copied.contains(&format!("{marker} ok")) && copied.contains("ms)"),
            "expected timed entry with ms duration in {copied:?}"
        );
    });

    let clear_btn = cx.debug_bounds("app-log-clear").expect("app log clear");
    cx.simulate_click(clear_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert!(
        !app_log::entries()
            .iter()
            .any(|entry| entry.detail.contains(marker)),
        "expected app log entries to be cleared"
    );

    // Switch to Terminal tab and verify isolated sessions per tab + cleanup on close.
    let term_tab_btn = cx
        .debug_bounds("bottom-panel-tab-terminal")
        .expect("terminal tab");
    cx.simulate_click(term_tab_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert!(cx.debug_bounds("terminal-view").is_some());
    let term_b = with_app(cx, |cx| {
        let svc = app
            .read(cx)
            .plugins
            .services()
            .get::<githunk_terminal::TerminalTestServiceKey>()
            .expect("terminal test service");
        svc.view_for_scope(Some(&(tab_b_id, repo_b_dir.clone())))
            .expect("terminal session for repo_b")
    });

    // Adding a second terminal in the same repository creates a distinct terminal instance.
    let new_term_btn = cx
        .debug_bounds("terminal-panel-new")
        .expect("new terminal button");
    cx.simulate_click(new_term_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    let term_b_second = with_app(cx, |cx| {
        let services = app.read(cx).plugins.services();
        let rt = services
            .get::<githunk_plugin_api::TerminalRuntimeServiceKey>()
            .expect("terminal runtime");
        let scope = (tab_b_id, repo_b_dir.clone());
        assert_eq!(rt.session_count(Some(&scope)), 2);
        assert_eq!(rt.active_index(Some(&scope)), 1);
        services
            .get::<githunk_terminal::TerminalTestServiceKey>()
            .expect("terminal test service")
            .view_for_scope(Some(&scope))
            .expect("second terminal view")
    });
    assert_ne!(term_b.entity_id(), term_b_second.entity_id());

    app.update(cx, |app, cx| app.activate_app_tab(tab_a_index, cx));
    draw_frames(cx);
    let term_a = with_app(cx, |cx| {
        app.read(cx)
            .plugins
            .services()
            .get::<githunk_terminal::TerminalTestServiceKey>()
            .expect("terminal test service")
            .view_for_scope(Some(&(tab_a_id, repo_a_dir.clone())))
            .expect("terminal session for repo_a")
    });
    assert_ne!(term_a.entity_id(), term_b.entity_id());
    with_app(cx, |cx| {
        assert_eq!(term_a.read(cx).working_dir(), repo_a_dir.as_path());
        assert_eq!(term_b.read(cx).working_dir(), repo_b_dir.as_path());
    });

    let tab_b_index = with_app(cx, |cx| {
        app.read(cx)
            .tab_state
            .tabs
            .iter()
            .position(|tab| {
                tab.repository
                    .as_ref()
                    .is_some_and(|repo| repo.read(cx).id == tab_b_id)
            })
            .expect("repo_b tab")
    });
    app.update(cx, |app, cx| app.close_tab(tab_b_index, cx));
    draw_frames(cx);
    with_app(cx, |cx| {
        let rt = app
            .read(cx)
            .plugins
            .services()
            .get::<githunk_plugin_api::TerminalRuntimeServiceKey>()
            .expect("terminal runtime");
        assert!(rt.session_count(Some(&(tab_a_id, repo_a_dir.clone()))) > 0);
        assert_eq!(rt.session_count(Some(&(tab_b_id, repo_b_dir.clone()))), 0);
    });
}

pub(super) fn run_log_panel_height_is_unrestricted_and_persists_dock_settings(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::BottomPanelTab;
    use gpui_kit::component::dock::DockPlacement;

    let repo = test_repo();
    let settings_path = repo.path.join(".githunk-dock-settings-test.json");
    let (app, cx) = mount_repo(cx, &repo);
    app.update(cx, |app, _| {
        app.settings_form.settings_path = Some(settings_path.clone());
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    // Open log panel, switch to Terminal tab, collapse inspector, and set a
    // bottom height well above the previous 28rem (448px) cap.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_log_panel_open(true, window, cx);
            app.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
            app.set_inspector_collapsed(true, window, cx);
            app.workspace_dock
                .set_bottom_height_for_test(gpui_kit::px(640.0), window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    let bottom_size = with_app(cx, |cx| {
        app.read(cx)
            .workspace_dock
            .dock_size(DockPlacement::Bottom, cx)
    });
    assert_eq!(
        bottom_size,
        Some(gpui_kit::px(640.0)),
        "bottom log panel height should not be capped"
    );

    let raw_json: serde_json::Value =
        serde_json::from_slice(&fs::read(&settings_path).expect("read saved dock settings json"))
            .expect("parse saved dock settings json");
    assert!(
        raw_json["dock"].get("bottom_open").is_none(),
        "bottom panel open state must not be persisted across restarts"
    );
    let saved = crate::settings::AppSettings::load(&settings_path);
    assert_eq!(saved.dock.bottom_tab, BottomPanelTab::Terminal);
    assert_eq!(saved.dock.bottom_height, Some(640.0));
    assert!(saved.dock.right_collapsed);
}

pub(super) fn run_log_panel_minimize_preserves_terminals_and_close_confirms_running_tasks(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::BottomPanelTab;
    use gpui_kit::component::WindowExt as _;

    let _locale_guard = crate::lock_locale_for_test();
    rust_i18n::set_locale("en");
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };

    let repo = test_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);
    draw_frames(cx);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_log_panel_open(true, window, cx);
            app.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
        });
    });
    draw_frames(cx);

    assert!(cx.debug_bounds("log-panel-header").is_some());
    assert!(cx.debug_bounds("log-panel-body").is_some());
    let term_before = with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = app.active_tab().unwrap().read(cx);
        app.plugins
            .services()
            .get::<githunk_terminal::TerminalTestServiceKey>()
            .expect("terminal test service")
            .view_for_scope(Some(&(tab.id, tab.active_worktree.clone())))
            .expect("terminal session created")
    });

    let min_btn = cx
        .debug_bounds("log-panel-minimize")
        .expect("minimize button");
    cx.simulate_click(min_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(app.bottom_panel.log_panel_open);
        assert!(app.bottom_panel.log_panel_minimized);
        let total = app
            .plugins
            .services()
            .get::<githunk_terminal::TerminalTestServiceKey>()
            .map_or(0, |s| s.total_sessions());
        assert!(
            total > 0,
            "minimizing must preserve running terminal sessions"
        );
    });
    assert!(cx.debug_bounds("log-panel-header").is_some());
    assert_eq!(cx.debug_bounds("log-panel-body"), None);

    let restore_btn = cx
        .debug_bounds("log-panel-minimize")
        .expect("restore button");
    cx.simulate_click(restore_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert!(cx.debug_bounds("log-panel-body").is_some());
    let term_after = with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(!app.bottom_panel.log_panel_minimized);
        let tab = app.active_tab().unwrap().read(cx);
        app.plugins
            .services()
            .get::<githunk_terminal::TerminalTestServiceKey>()
            .expect("terminal test service")
            .view_for_scope(Some(&(tab.id, tab.active_worktree.clone())))
            .expect("terminal session preserved")
    });
    assert_eq!(term_before.entity_id(), term_after.entity_id());

    cx.update(|_, cx| {
        term_after.update(cx, |view, _| {
            view.set_test_running_commands(Some(vec!["cargo".to_owned()]));
        });
    });
    let close_btn = cx.debug_bounds("log-panel-close").expect("close button");
    cx.simulate_click(close_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(
            app.bottom_panel.log_panel_open,
            "panel must stay open awaiting user confirmation while terminal task is running"
        );
        let total = app
            .plugins
            .services()
            .get::<githunk_terminal::TerminalTestServiceKey>()
            .map_or(0, |s| s.total_sessions());
        assert!(total > 0);
    });
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

    cx.update(|window, cx| {
        window.close_dialog(cx);
        app.update(cx, |app, cx| app.force_close_log_panel(window, cx));
    });
    draw_frames(cx);
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(!app.bottom_panel.log_panel_open);
        assert!(!app.bottom_panel.log_panel_minimized);
        let total = app
            .plugins
            .services()
            .get::<githunk_terminal::TerminalTestServiceKey>()
            .map_or(0, |s| s.total_sessions());
        assert_eq!(
            total, 0,
            "closing log panel must close all terminal sessions"
        );
    });
    assert_eq!(cx.debug_bounds("log-panel"), None);
}

pub(super) fn run_status_bar_zoom_controls_and_actions_scale_ui_and_reset(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::ActiveTheme as _;

    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };
    draw_frames(cx);

    let zoom_control = cx
        .debug_bounds("status-bar-zoom-control")
        .expect("bottom-right zoom control");
    let log_toggle = cx
        .debug_bounds("status-bar-log-toggle")
        .expect("status bar console toggle");
    let status_bar = cx.debug_bounds("app-status-bar").expect("app status bar");
    assert!(
        zoom_control.center().x > status_bar.center().x,
        "zoom control should sit on the right side of the status bar: zoom={zoom_control:?} bar={status_bar:?}"
    );
    assert!(
        zoom_control.right() <= log_toggle.left(),
        "zoom control should sit to the left of the console icon: zoom={zoom_control:?} console={log_toggle:?}"
    );

    let initial_rem = cx.update(|window, _| window.rem_size());
    let initial_sidebar = with_app(cx, |cx| app.read(cx).sidebar_expanded_width);
    assert_eq!(initial_rem, gpui_kit::px(16.0));

    let zoom_in_btn = cx
        .debug_bounds("status-bar-zoom-in")
        .expect("zoom in button");
    cx.simulate_click(zoom_in_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);

    let (
        zoom_after_in,
        rem_after_in,
        font_after_in,
        mono_after_in,
        code_font_after_in,
        sidebar_after_in,
    ) = cx.update(|window, cx| {
        let app = app.read(cx);
        (
            app.ui_zoom(),
            window.rem_size(),
            cx.theme().font_size,
            cx.theme().mono_font_size,
            githunk_ui::current_code_diff_font_size_f32(cx),
            app.sidebar_expanded_width,
        )
    });
    assert!((zoom_after_in - 1.1).abs() < 0.001);
    assert!((f32::from(rem_after_in) - 17.6).abs() < 0.05);
    assert!((f32::from(font_after_in) - 15.4).abs() < 0.05);
    assert!((f32::from(mono_after_in) - 14.0).abs() < 0.05);
    let effective_diff_font_after_in = f32::from(rem_after_in) * (f32::from(mono_after_in) / 16.0);
    assert!(
        (effective_diff_font_after_in - 15.4).abs() < 0.05,
        "effective diff/blame font size scales with UI zoom (got {effective_diff_font_after_in})"
    );
    assert!(
        (code_font_after_in - 15.4).abs() < 0.05,
        "code/preview/conflict font size scales with UI zoom (got {code_font_after_in})"
    );
    assert!(sidebar_after_in > initial_sidebar);

    let zoom_reset_btn = cx
        .debug_bounds("status-bar-zoom-reset")
        .expect("zoom reset button");
    cx.simulate_click(zoom_reset_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);

    let (zoom_after_reset, rem_after_reset) =
        cx.update(|window, cx| (app.read(cx).ui_zoom(), window.rem_size()));
    assert!((zoom_after_reset - 1.0).abs() < 0.001);
    assert!((f32::from(rem_after_reset) - 16.0).abs() < 0.05);

    let zoom_out_btn = cx
        .debug_bounds("status-bar-zoom-out")
        .expect("zoom out button");
    cx.simulate_click(zoom_out_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);

    let (zoom_after_out, rem_after_out) =
        cx.update(|window, cx| (app.read(cx).ui_zoom(), window.rem_size()));
    assert!((zoom_after_out - 0.9).abs() < 0.001);
    assert!((f32::from(rem_after_out) - 14.4).abs() < 0.05);
}

pub(super) fn run_sync_repo_error_to_console_ignores_conflict_errors_and_opens_on_non_conflict_errors(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };
    draw_frames(cx);
    assert_eq!(cx.debug_bounds("log-panel"), None);

    // Conflict error on a tab without conflict UI state yet must NOT open the log panel.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.error = Some(
                "CONFLICT (submodule): Merge conflict in vendor/lib\nAutomatic merge failed; fix conflicts and then commit the result."
                    .to_owned(),
            );
            cx.notify();
        });
    });
    draw_frames(cx);
    with_app(cx, |cx| {
        assert!(
            !app.read(cx).bottom_panel.log_panel_open,
            "conflict error must not auto-open the log panel"
        );
    });
    assert_eq!(cx.debug_bounds("log-panel"), None);

    // A non-conflict error must still auto-open the log panel.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.error =
                Some("fatal: repository 'https://example.invalid/repo.git' not found".to_owned());
            cx.notify();
        });
    });
    draw_frames(cx);
    with_app(cx, |cx| {
        assert!(
            app.read(cx).bottom_panel.log_panel_open,
            "non-conflict error should auto-open the log panel"
        );
    });
    assert!(cx.debug_bounds("log-panel").is_some());
}

pub(super) fn run_sync_repo_error_to_console_ignores_error_when_git_dir_has_merge_head(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };
    draw_frames(cx);

    let git_dir = app.read_with(cx, |app, cx| {
        app.active_tab()
            .and_then(|tab| {
                tab.read(cx)
                    .snapshot
                    .as_ref()
                    .map(|s| s.context.git_dir.clone())
            })
            .expect("git_dir")
    });
    let head_hex = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&repo.path)
        .output()
        .expect("rev-parse HEAD");
    std::fs::write(git_dir.join("MERGE_HEAD"), &head_hex.stdout).expect("write MERGE_HEAD");

    // Even with an unfamiliar error message before the snapshot reloads MERGE_HEAD,
    // checking `git_dir/MERGE_HEAD` suppresses auto-opening the log panel.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.error = Some("git merge exited with exit status: 1".to_owned());
            cx.notify();
        });
    });
    draw_frames(cx);
    with_app(cx, |cx| {
        assert!(
            !app.read(cx).bottom_panel.log_panel_open,
            "MERGE_HEAD on disk must prevent auto-opening the log panel before snapshot refresh"
        );
    });
    assert_eq!(cx.debug_bounds("log-panel"), None);

    std::fs::remove_file(git_dir.join("MERGE_HEAD")).expect("remove MERGE_HEAD");
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.error =
                Some("fatal: repository 'https://example.invalid/repo.git' not found".to_owned());
            cx.notify();
        });
    });
    draw_frames(cx);
    with_app(cx, |cx| {
        assert!(
            app.read(cx).bottom_panel.log_panel_open,
            "non-conflict error without MERGE_HEAD should open the log panel"
        );
    });
}
