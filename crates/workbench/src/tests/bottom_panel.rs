use super::*;

fn run_status_bar_log_toggle_opens_filters_copies_and_clears_log_panel(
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

#[test]
fn status_bar_log_toggle_opens_filters_copies_and_clears_log_panel() {
    with_test_context(
        "status_bar_log_toggle_opens_filters_copies_and_clears_log_panel",
        run_status_bar_log_toggle_opens_filters_copies_and_clears_log_panel,
    );
}

fn run_dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing(
    cx: &mut gpui_kit::TestAppContext,
) {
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

#[test]
fn dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing() {
    with_test_context(
        "dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing",
        run_dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing,
    );
}

fn run_status_bar_panel_toggles(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn status_bar_panel_toggles_collapse_and_expand_both_panels() {
    with_test_context(
        "status_bar_panel_toggles_collapse_and_expand_both_panels",
        run_status_bar_panel_toggles,
    );
}

fn run_bottom_panel_switches_between_terminal_repo_log_and_app_log(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::{BottomPanelTab, app_log};
    use std::time::Instant;

    rust_i18n::set_locale("en");
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };

    // 1. On Welcome tab (no open repository), Console and its status-bar toggle are hidden.
    let (app, cx) = mount_empty(cx);
    draw_frames(cx);
    assert_eq!(
        cx.debug_bounds("status-bar-log-toggle"),
        None,
        "status bar log toggle should be hidden on Welcome tab"
    );
    assert_eq!(cx.debug_bounds("log-panel"), None);

    // 2. Open two repositories, open Console, verify Welcome/Settings hide it,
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

    // Switching to Settings or Welcome hides Console even while it remains open for repo tabs.
    app.update(cx, |app, cx| app.open_settings(cx));
    draw_frames(cx);
    assert_eq!(cx.debug_bounds("log-panel"), None);
    assert_eq!(cx.debug_bounds("status-bar-log-toggle"), None);

    app.update(cx, |app, cx| app.open_hub(cx));
    draw_frames(cx);
    assert_eq!(cx.debug_bounds("log-panel"), None);
    assert_eq!(cx.debug_bounds("status-bar-log-toggle"), None);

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
        app.read(cx)
            .bottom_panel
            .terminal_sessions
            .get(&(tab_b_id, repo_b_dir.clone()))
            .and_then(|group| group.active_view())
            .expect("terminal session for repo_b")
    });

    // Adding a second terminal in the same repository creates a distinct terminal instance.
    let new_term_btn = cx
        .debug_bounds("terminal-panel-new")
        .expect("new terminal button");
    cx.simulate_click(new_term_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    let term_b_second = with_app(cx, |cx| {
        let group = app
            .read(cx)
            .bottom_panel
            .terminal_sessions
            .get(&(tab_b_id, repo_b_dir.clone()))
            .expect("terminal group for repo_b");
        assert_eq!(group.instances.len(), 2);
        assert_eq!(group.active_index, 1);
        group.active_view().expect("second terminal view")
    });
    assert_ne!(term_b.entity_id(), term_b_second.entity_id());

    app.update(cx, |app, cx| app.activate_app_tab(tab_a_index, cx));
    draw_frames(cx);
    let term_a = with_app(cx, |cx| {
        app.read(cx)
            .bottom_panel
            .terminal_sessions
            .get(&(tab_a_id, repo_a_dir.clone()))
            .and_then(|group| group.active_view())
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
        let app = app.read(cx);
        assert!(
            app.bottom_panel
                .terminal_sessions
                .contains_key(&(tab_a_id, repo_a_dir.clone()))
        );
        assert!(
            !app.bottom_panel
                .terminal_sessions
                .contains_key(&(tab_b_id, repo_b_dir.clone()))
        );
    });
}

#[test]
fn bottom_panel_switches_between_terminal_repo_log_and_app_log_with_isolated_sessions() {
    with_test_context(
        "bottom_panel_switches_between_terminal_repo_log_and_app_log_with_isolated_sessions",
        run_bottom_panel_switches_between_terminal_repo_log_and_app_log,
    );
}

fn run_log_panel_height_is_unrestricted_and_persists_dock_settings(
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

#[test]
fn log_panel_height_is_unrestricted_and_persists_dock_settings() {
    with_test_context(
        "log_panel_height_is_unrestricted_and_persists_dock_settings",
        run_log_panel_height_is_unrestricted_and_persists_dock_settings,
    );
}

fn run_log_panel_minimize_preserves_terminals_and_close_confirms_running_tasks(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::BottomPanelTab;
    use gpui_kit::component::WindowExt as _;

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
        app.bottom_panel
            .terminal_sessions
            .get(&(tab.id, tab.active_worktree.clone()))
            .and_then(|group| group.active_view())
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
        assert!(
            !app.bottom_panel.terminal_sessions.is_empty(),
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
        app.bottom_panel
            .terminal_sessions
            .get(&(tab.id, tab.active_worktree.clone()))
            .and_then(|group| group.active_view())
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
        assert!(!app.bottom_panel.terminal_sessions.is_empty());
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
        assert!(
            app.bottom_panel.terminal_sessions.is_empty(),
            "closing log panel must close all terminal sessions"
        );
    });
    assert_eq!(cx.debug_bounds("log-panel"), None);
}

#[test]
fn log_panel_minimize_preserves_terminals_and_close_confirms_running_tasks() {
    with_test_context(
        "log_panel_minimize_preserves_terminals_and_close_confirms_running_tasks",
        run_log_panel_minimize_preserves_terminals_and_close_confirms_running_tasks,
    );
}

fn run_status_bar_zoom_controls_and_actions_scale_ui_and_reset(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn status_bar_zoom_controls_and_actions_scale_ui_and_reset() {
    with_test_context(
        "status_bar_zoom_controls_and_actions_scale_ui_and_reset",
        run_status_bar_zoom_controls_and_actions_scale_ui_and_reset,
    );
}

#[test]
fn conflict_error_messages_are_recognized_without_false_positives() {
    use crate::app::is_conflict_error_message;

    for conflict_msg in [
        "merge conflicts require a dedicated conflict view",
        "CONFLICT (content): Merge conflict in src/lib.rs",
        "CONFLICT (submodule): Merge conflict in vendor/lib",
        "Automatic merge failed; fix conflicts and then commit the result.",
        "error: Committing is not possible because you have unmerged files.",
        "U\tvendor/lib\nvendor/lib: needs merge",
        "Failed to merge submodule vendor/lib",
        "hint: Please manually handle the merging of each conflicted submodule.\nhint: Disable this message with \"git config set advice.submoduleMergeConflict false\"",
        "error: could not apply 1234567... feature commit",
        "Resolve all conflicts manually, mark them as resolved",
        "无法加载差异：合并冲突",
    ] {
        assert!(
            is_conflict_error_message(conflict_msg),
            "expected conflict error to be detected: {conflict_msg:?}"
        );
    }

    for non_conflict_msg in [
        "fatal: not a git repository (or any of the parent directories): .git",
        "! [rejected] main -> main (fetch first)",
        "error: Your local changes to the following files would be overwritten by merge",
        "error: patch failed: src/lib.rs:10",
        "Permission denied (publickey).",
    ] {
        assert!(
            !is_conflict_error_message(non_conflict_msg),
            "expected non-conflict error not to match: {non_conflict_msg:?}"
        );
    }
}

fn run_sync_repo_error_to_console_ignores_conflict_errors_and_opens_on_non_conflict_errors(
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

#[test]
fn sync_repo_error_to_console_ignores_conflict_errors_and_opens_on_non_conflict_errors() {
    with_test_context(
        "sync_repo_error_to_console_ignores_conflict_errors_and_opens_on_non_conflict_errors",
        run_sync_repo_error_to_console_ignores_conflict_errors_and_opens_on_non_conflict_errors,
    );
}

fn run_sync_repo_error_to_console_ignores_error_when_git_dir_has_merge_head(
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

#[test]
fn sync_repo_error_to_console_ignores_error_when_git_dir_has_merge_head() {
    with_test_context(
        "sync_repo_error_to_console_ignores_error_when_git_dir_has_merge_head",
        run_sync_repo_error_to_console_ignores_error_when_git_dir_has_merge_head,
    );
}

fn run_conflicted_submodule_loads_submodule_diff_without_error_or_opening_log_panel(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = submodule_repo();
    let cli = GitCli::default();
    let sub_work = repo.path.join("vendor/lib");
    let commit_in_sub = |content: &str, msg: &str| -> String {
        fs::write(sub_work.join("module.txt"), content).expect("write submodule file");
        cli.run(&sub_work, &["add", "module.txt"])
            .expect("stage submodule file");
        cli.output(
            &sub_work,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                msg,
            ],
            None,
        )
        .expect("commit in submodule");
        let out = cli
            .output(&sub_work, &["rev-parse", "HEAD"], None)
            .expect("read submodule HEAD");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };

    cli.run(&repo.path, &["checkout", "-b", "side"])
        .expect("create side branch");
    let theirs_oid = commit_in_sub("theirs\n", "Theirs submodule commit");
    cli.run(&repo.path, &["add", "vendor/lib"])
        .expect("stage side submodule");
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
            "-m",
            "Advance submodule on side",
        ],
        None,
    )
    .expect("commit side submodule");

    cli.run(&repo.path, &["checkout", "main"])
        .expect("checkout main");
    cli.run(&repo.path, &["submodule", "update", "--force"])
        .expect("reset submodule to main");
    let ours_oid = commit_in_sub("ours\n", "Ours submodule commit");
    cli.run(&repo.path, &["add", "vendor/lib"])
        .expect("stage main submodule");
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
            "-m",
            "Advance submodule on main",
        ],
        None,
    )
    .expect("commit main submodule");

    let merge_res = cli.run(&repo.path, &["merge", "side"]);
    assert!(
        merge_res.is_err(),
        "merging diverging submodule pointers should conflict"
    );

    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload conflicted repo snapshot");
    let (app, cx) = mount_repo(cx, &repo);
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };

    app.update(cx, |app, cx| {
        app.select_path(PathBuf::from("vendor/lib"), false, cx);
    });
    draw_frames(cx);

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            !app_ref.bottom_panel.log_panel_open,
            "submodule conflict must not open the log panel"
        );
        let tab = app_ref.active_tab().expect("active tab").read(cx);
        assert_eq!(
            tab.error, None,
            "selecting conflicted submodule must not fail to load diff"
        );
        let diff = tab
            .diff()
            .expect("submodule conflict diff should be loaded");
        let sub = diff
            .submodule
            .as_ref()
            .expect("submodule metadata should be populated");
        assert_eq!(sub.before_oid.as_deref(), Some(ours_oid.as_str()));
        assert_eq!(sub.after_oid.as_deref(), Some(theirs_oid.as_str()));
    });

    assert!(
        cx.debug_bounds("diff-submodule-view").is_some(),
        "conflicted submodule should render diff-submodule-view"
    );
    assert!(
        cx.debug_bounds("diff-submodule-conflict-bar").is_some(),
        "conflicted submodule should render resolution bar"
    );
    assert!(
        cx.debug_bounds("submodule-conflict-accept-current")
            .is_some()
    );
    let incoming_btn = cx
        .debug_bounds("submodule-conflict-accept-incoming")
        .expect("incoming resolution button should be visible");
    assert!(cx.debug_bounds("submodule-conflict-use-worktree").is_some());
    assert_eq!(
        cx.debug_bounds("diff-error"),
        None,
        "conflicted submodule must not render diff-error"
    );
    assert_eq!(
        cx.debug_bounds("conflict-workspace-2plus1"),
        None,
        "conflicted submodule must not render 3-way text conflict workspace"
    );
    assert_eq!(cx.debug_bounds("log-panel"), None);

    // Clicking "Accept Incoming" stages the incoming submodule OID, updates the
    // submodule checkout to `theirs_oid`, and leaves no conflict or log panel open.
    cx.simulate_click(incoming_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            !app_ref.bottom_panel.log_panel_open,
            "resolving submodule conflict must not open the log panel"
        );
        let tab = app_ref.active_tab().expect("active tab").read(cx);
        assert_eq!(tab.error, None);
        assert!(
            !tab.changes()
                .iter()
                .any(|c| c.path == *"vendor/lib" && c.is_conflict()),
            "submodule conflict should be resolved after accepting incoming"
        );
    });
    assert_eq!(cx.debug_bounds("diff-submodule-conflict-bar"), None);
    let sub_head_out = cli
        .output(&sub_work, &["rev-parse", "HEAD"], None)
        .expect("read submodule HEAD after resolve");
    assert_eq!(
        String::from_utf8_lossy(&sub_head_out.stdout).trim(),
        theirs_oid
    );
}

#[test]
fn conflicted_submodule_loads_submodule_diff_without_error_or_opening_log_panel() {
    with_test_context(
        "conflicted_submodule_loads_submodule_diff_without_error_or_opening_log_panel",
        run_conflicted_submodule_loads_submodule_diff_without_error_or_opening_log_panel,
    );
}

fn run_conflicted_submodule_sidebar_menu_resolves_conflict(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let mut repo = submodule_repo();
    let cli = GitCli::default();
    let sub_work = repo.path.join("vendor/lib");
    let commit_in_sub = |content: &str, msg: &str| {
        fs::write(sub_work.join("module.txt"), content).expect("write submodule file");
        cli.run(&sub_work, &["add", "module.txt"])
            .expect("stage submodule file");
        cli.output(
            &sub_work,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                msg,
            ],
            None,
        )
        .expect("commit in submodule");
    };

    cli.run(&repo.path, &["checkout", "-b", "side"])
        .expect("create side branch");
    commit_in_sub("theirs\n", "Theirs submodule commit");
    cli.run(&repo.path, &["add", "vendor/lib"])
        .expect("stage side submodule");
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
            "-m",
            "Advance submodule on side",
        ],
        None,
    )
    .expect("commit side submodule");

    cli.run(&repo.path, &["checkout", "main"])
        .expect("checkout main");
    cli.run(&repo.path, &["submodule", "update", "--force"])
        .expect("reset submodule to main");
    commit_in_sub("ours\n", "Ours submodule commit");
    cli.run(&repo.path, &["add", "vendor/lib"])
        .expect("stage main submodule");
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
            "-m",
            "Advance submodule on main",
        ],
        None,
    )
    .expect("commit main submodule");

    let merge_res = cli.run(&repo.path, &["merge", "side"]);
    assert!(
        merge_res.is_err(),
        "merging diverging submodule pointers should conflict"
    );

    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload conflicted repo snapshot");
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };
    draw_frames(cx);

    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    cx.update(|window, cx| window.click("activity-bar-submodules", cx));
    draw_frames(cx);

    right_click_element(cx, sidebar_entry(tab_id, "Submodules", "vendor/lib"));
    let accept_incoming = crate::t!("conflict.accept_incoming").to_string();
    assert!(
        menu_has_label(cx, &accept_incoming),
        "conflicted submodule sidebar context menu should include Accept Incoming"
    );
    click_label(cx, &accept_incoming);
    draw_frames(cx);

    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(tab.error, None);
        assert!(
            !tab.changes()
                .iter()
                .any(|c| c.path == *"vendor/lib" && c.is_conflict()),
            "submodule conflict should be resolved from sidebar context menu"
        );
    });
}

#[test]
fn conflicted_submodule_sidebar_menu_resolves_conflict() {
    with_test_context(
        "conflicted_submodule_sidebar_menu_resolves_conflict",
        run_conflicted_submodule_sidebar_menu_resolves_conflict,
    );
}

fn run_non_conflict_submodule_diff_hides_conflict_resolution_bar(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = submodule_repo();
    let cli = GitCli::default();
    let sub_work = repo.path.join("vendor/lib");
    fs::write(sub_work.join("dirty.txt"), "dirty\n").expect("write dirty submodule file");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload repo snapshot");

    let (app, cx) = mount_repo(cx, &repo);
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };

    app.update(cx, |app, cx| {
        app.select_path(PathBuf::from("vendor/lib"), false, cx);
    });
    draw_frames(cx);

    assert!(cx.debug_bounds("diff-submodule-view").is_some());
    assert_eq!(
        cx.debug_bounds("diff-submodule-conflict-bar"),
        None,
        "non-conflict dirty submodule must not show conflict resolution bar"
    );
}

#[test]
fn non_conflict_submodule_diff_hides_conflict_resolution_bar() {
    with_test_context(
        "non_conflict_submodule_diff_hides_conflict_resolution_bar",
        run_non_conflict_submodule_diff_hides_conflict_resolution_bar,
    );
}

fn run_push_rejected_dialog_suppresses_log_panel_and_pull_button_triggers_pull(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;

    rust_i18n::set_locale("en");
    let mut repo = test_repo();
    let cli = GitCli::default();
    let base_dir = repo.path.parent().expect("repo parent dir").to_path_buf();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let remote_dir = base_dir.join(format!("githunk-push-rej-remote-{nonce}.git"));
    let peer_dir = base_dir.join(format!("githunk-push-rej-peer-{nonce}"));

    cli.run(&base_dir, &["init", "--bare", remote_dir.to_str().unwrap()])
        .expect("init bare remote");
    cli.run(
        &repo.path,
        &["remote", "add", "origin", remote_dir.to_str().unwrap()],
    )
    .expect("add origin");
    cli.run(&repo.path, &["push", "-u", "origin", "main"])
        .expect("initial push");

    // Advance origin/main from a peer clone so local push is rejected (fetch first).
    cli.run(
        &base_dir,
        &[
            "clone",
            "-b",
            "main",
            remote_dir.to_str().unwrap(),
            peer_dir.to_str().unwrap(),
        ],
    )
    .expect("clone peer");
    fs::write(peer_dir.join("remote-only.txt"), "from remote\n").expect("write peer file");
    cli.run(&peer_dir, &["add", "remote-only.txt"])
        .expect("stage peer file");
    cli.output(
        &peer_dir,
        &[
            "-c",
            "user.name=Peer",
            "-c",
            "user.email=peer@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Remote commit",
        ],
        None,
    )
    .expect("commit peer");
    cli.run(&peer_dir, &["push", "origin", "main"])
        .expect("push peer");

    // Create a diverging local commit.
    fs::write(repo.path.join("local-only.txt"), "from local\n").expect("write local file");
    cli.run(&repo.path, &["add", "local-only.txt"])
        .expect("stage local file");
    cli.output(
        &repo.path,
        &[
            "-c",
            "user.name=Local",
            "-c",
            "user.email=local@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Local commit",
        ],
        None,
    )
    .expect("commit local");
    cli.run(&repo.path, &["config", "pull.rebase", "false"])
        .expect("configure merge pull");

    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");
    let (app, cx) = mount_repo_with_root(cx, &repo);
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };
    draw_frames(cx);

    app.update(cx, |app, cx| app.run_push_action(cx));
    for _ in 0..8 {
        draw_frames(cx);
        if cx.debug_bounds("push-rejected-dialog").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    assert!(
        cx.debug_bounds("push-rejected-dialog").is_some(),
        "non-fast-forward push should open the push-rejected dialog"
    );
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "push-rejected dialog should be active"
    );
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            !app_ref.bottom_panel.log_panel_open,
            "push-rejected dialog must NOT auto-open the bottom log panel"
        );
        let tab = app_ref.active_tab().expect("active tab").read(cx);
        assert_eq!(tab.error, None);
    });
    assert_eq!(cx.debug_bounds("log-panel"), None);

    // Click the Pull button in the dialog: it must be enabled/clickable, close the dialog,
    // and pull the remote commit into the local worktree.
    let pull_btn = cx
        .debug_bounds("push-rejected-pull")
        .expect("push-rejected pull button");
    cx.simulate_click(pull_btn.center(), gpui_kit::Modifiers::default());
    for _ in 0..10 {
        draw_frames(cx);
        if repo.path.join("remote-only.txt").exists()
            && !cx.update(|window, cx| window.has_active_dialog(cx))
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "clicking Pull should close the push-rejected dialog"
    );
    assert!(
        repo.path.join("remote-only.txt").exists(),
        "clicking Pull in push-rejected dialog should actually run git pull"
    );

    let _ = fs::remove_dir_all(&remote_dir);
    let _ = fs::remove_dir_all(&peer_dir);
}

#[test]
fn push_rejected_dialog_suppresses_log_panel_and_pull_button_triggers_pull() {
    with_test_context(
        "push_rejected_dialog_suppresses_log_panel_and_pull_button_triggers_pull",
        run_push_rejected_dialog_suppresses_log_panel_and_pull_button_triggers_pull,
    );
}

fn run_sync_repo_error_to_console_ignores_error_when_dialog_is_active(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::ParentElement as _;
    use gpui_kit::component::WindowExt as _;

    let repo = test_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };
    draw_frames(cx);

    cx.update(|window, cx| {
        window.open_dialog(cx, |dialog, _, _| {
            dialog.title("Test Modal").child("Modal body")
        });
    });
    draw_frames(cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.error = Some("validation failed inside dialog".to_owned());
            cx.notify();
        });
    });
    draw_frames(cx);

    with_app(cx, |cx| {
        assert!(
            !app.read(cx).bottom_panel.log_panel_open,
            "errors raised while a modal dialog is active must not auto-open the log panel"
        );
    });
    assert_eq!(cx.debug_bounds("log-panel"), None);
}

#[test]
fn sync_repo_error_to_console_ignores_error_when_dialog_is_active() {
    with_test_context(
        "sync_repo_error_to_console_ignores_error_when_dialog_is_active",
        run_sync_repo_error_to_console_ignores_error_when_dialog_is_active,
    );
}

fn prepare_updated_submodule_repo() -> (TestRepo, String, String) {
    let mut repo = submodule_repo();
    let cli = GitCli::default();
    let sub_work = repo.path.join("vendor/lib");
    let before_out = cli
        .output(&sub_work, &["rev-parse", "HEAD"], None)
        .expect("read initial submodule HEAD");
    let before_oid = String::from_utf8_lossy(&before_out.stdout)
        .trim()
        .to_owned();

    fs::write(sub_work.join("next.txt"), "updated\n").expect("write updated submodule file");
    cli.run(&sub_work, &["add", "next.txt"])
        .expect("stage updated submodule file");
    cli.output(
        &sub_work,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Advance submodule HEAD",
        ],
        None,
    )
    .expect("commit submodule update");
    let after_out = cli
        .output(&sub_work, &["rev-parse", "HEAD"], None)
        .expect("read updated submodule HEAD");
    let after_oid = String::from_utf8_lossy(&after_out.stdout).trim().to_owned();
    assert_ne!(before_oid, after_oid);
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload repo snapshot");
    (repo, before_oid, after_oid)
}

#[test]
fn submodule_diff_and_preview_hashes_support_selection_and_copy() {
    with_test_context(
        "submodule_diff_and_preview_hashes_support_selection_and_copy",
        |cx| {
            let (repo, before_oid, after_oid) = prepare_updated_submodule_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });
            };

            app.update(cx, |app, cx| {
                app.select_path(PathBuf::from("vendor/lib"), false, cx);
            });
            draw_frames(cx);

            let before_copy_btn = cx
                .debug_bounds("diff-submodule-before-copy")
                .expect("diff-submodule-before-copy button should exist");
            assert!(cx.debug_bounds("diff-submodule-after-copy").is_some());
            cx.simulate_click(before_copy_btn.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some(before_oid.clone())
            );

            // Drag-select the `after_oid` text in `diff-submodule-after-oid` and copy with Cmd/Ctrl+C.
            let after_oid_bounds = cx
                .debug_bounds("diff-submodule-after-oid")
                .expect("diff-submodule-after-oid text should exist");
            cx.update(|_, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("stale".to_owned()));
            });
            let start = gpui_kit::point(
                after_oid_bounds.left() + gpui_kit::px(1.0),
                after_oid_bounds.center().y,
            );
            let end = gpui_kit::point(
                after_oid_bounds.right() - gpui_kit::px(1.0),
                after_oid_bounds.center().y,
            );
            cx.simulate_mouse_down(
                start,
                gpui_kit::MouseButton::Left,
                gpui_kit::Modifiers::default(),
            );
            cx.simulate_mouse_move(
                end,
                Some(gpui_kit::MouseButton::Left),
                gpui_kit::Modifiers::default(),
            );
            cx.simulate_mouse_up(
                end,
                gpui_kit::MouseButton::Left,
                gpui_kit::Modifiers::default(),
            );
            draw_frames(cx);
            #[cfg(target_os = "macos")]
            cx.simulate_keystrokes("cmd-c");
            #[cfg(not(target_os = "macos"))]
            cx.simulate_keystrokes("ctrl-c");
            cx.run_until_parked();
            let copied_from_diff = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .expect("drag-selected diff submodule hash should copy");
            assert!(
                !copied_from_diff.is_empty() && after_oid.contains(&copied_from_diff),
                "expected selected diff submodule hash substring of `{after_oid}`, got `{copied_from_diff}`"
            );

            // Switch to submodule FilePreview and verify both Clipboard copy and drag-selection copy.
            app.update(cx, |app, cx| {
                app.open_repo_file(PathBuf::from("vendor/lib"), cx);
            });
            draw_frames(cx);
            assert!(cx.debug_bounds("file-preview-submodule").is_some());

            let preview_copy_btn = cx
                .debug_bounds("file-preview-submodule-copy")
                .expect("file-preview-submodule-copy button should exist");
            cx.simulate_click(preview_copy_btn.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some(after_oid.clone())
            );

            let preview_oid_bounds = cx
                .debug_bounds("file-preview-submodule-oid")
                .expect("file-preview-submodule-oid text should exist");
            cx.update(|_, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("stale".to_owned()));
            });
            let start = gpui_kit::point(
                preview_oid_bounds.left() + gpui_kit::px(1.0),
                preview_oid_bounds.center().y,
            );
            let end = gpui_kit::point(
                preview_oid_bounds.right() - gpui_kit::px(1.0),
                preview_oid_bounds.center().y,
            );
            cx.simulate_mouse_down(
                start,
                gpui_kit::MouseButton::Left,
                gpui_kit::Modifiers::default(),
            );
            cx.simulate_mouse_move(
                end,
                Some(gpui_kit::MouseButton::Left),
                gpui_kit::Modifiers::default(),
            );
            cx.simulate_mouse_up(
                end,
                gpui_kit::MouseButton::Left,
                gpui_kit::Modifiers::default(),
            );
            draw_frames(cx);
            #[cfg(target_os = "macos")]
            cx.simulate_keystrokes("cmd-c");
            #[cfg(not(target_os = "macos"))]
            cx.simulate_keystrokes("ctrl-c");
            cx.run_until_parked();
            let copied_from_preview = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .expect("drag-selected preview submodule hash should copy");
            assert!(
                !copied_from_preview.is_empty() && after_oid.contains(&copied_from_preview),
                "expected selected preview submodule hash substring of `{after_oid}`, got `{copied_from_preview}`"
            );
        },
    );
}

#[test]
fn diff_open_submodule_button_enters_canonical_submodule_without_error() {
    with_test_context(
        "diff_open_submodule_button_enters_canonical_submodule_without_error",
        |cx| {
            let (repo, _, _) = prepare_updated_submodule_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });
            };

            app.update(cx, |app, cx| {
                app.select_path(PathBuf::from("vendor/lib"), false, cx);
            });
            draw_frames(cx);

            let open_btn = cx
                .debug_bounds("diff-open-submodule")
                .expect("diff-open-submodule button should be rendered");
            cx.simulate_click(open_btn.center(), gpui_kit::Modifiers::default());
            draw_frames(cx);

            let expected_sub_work =
                fs::canonicalize(repo.path.join("vendor/lib")).expect("canonical submodule path");
            let expected_root = fs::canonicalize(&repo.path).unwrap_or_else(|_| repo.path.clone());
            let repo_str = repo.path.display().to_string();
            let root_str = expected_root.display().to_string();
            let sub_str = expected_sub_work.display().to_string();
            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                assert!(!app_ref.bottom_panel.log_panel_open);
                let tab = app_ref.active_tab().expect("active tab").read(cx);
                assert_eq!(tab.active_worktree, expected_sub_work);
                assert_eq!(tab.parent_stack, vec![expected_root]);
                assert_eq!(tab.error, None);
            });

            let repo_errors: Vec<_> = githunk_logger::app_log::entries()
                .into_iter()
                .filter(|entry| {
                    entry.level == githunk_logger::app_log::AppLogLevel::Error
                        && (entry.detail.contains(&repo_str)
                            || entry.detail.contains(&root_str)
                            || entry.detail.contains(&sub_str))
                })
                .collect();
            assert!(
                repo_errors.is_empty(),
                "entering submodule from diff view must not log app errors for this repo: {repo_errors:?}"
            );
        },
    );
}
