use super::super::*;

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
            app.set_bottom_panel_tab(BottomPanelTab::plugin("terminal"), window, cx);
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
    assert_eq!(saved.dock.bottom_tab, BottomPanelTab::plugin("terminal"));
    assert_eq!(saved.dock.bottom_height, Some(640.0));
    assert!(saved.dock.right_collapsed);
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
