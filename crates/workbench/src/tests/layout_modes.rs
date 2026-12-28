use std::time::Duration;

use githunk_ui::{SidebarPlacement, StandaloneTabBarSide, TabBarPlacement};
use gpui_kit::Modifiers;

use super::*;

fn pump_frames(cx: &mut gpui_kit::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn pump_motion(cx: &mut gpui_kit::VisualTestContext, total_ms: u64) {
    let step = 16;
    let mut elapsed = 0;
    while elapsed < total_ms {
        let delta = (total_ms - elapsed).min(step);
        cx.executor().advance_clock(Duration::from_millis(delta));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        elapsed += delta;
    }
}

#[gpui_kit::test]
fn swap_sidebars_moves_inspector_left_and_mirrors_activity_bar_and_status_bar(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);

    let nav_left_x = cx
        .debug_bounds("workspace-sidebar")
        .expect("nav sidebar bounds")
        .left();
    let inspector_left_x = cx
        .debug_bounds("workspace-inspector")
        .expect("inspector bounds")
        .left();
    let activity_left_x = cx
        .debug_bounds("workspace-activity-bar")
        .expect("activity bar bounds")
        .left();
    assert!(activity_left_x < nav_left_x);
    assert!(nav_left_x < inspector_left_x);

    let sb_nav_before = cx
        .debug_bounds("status-bar-sidebar-toggle")
        .expect("status bar nav toggle")
        .left();
    let sb_insp_before = cx
        .debug_bounds("status-bar-inspector-toggle")
        .expect("status bar inspector toggle")
        .left();
    assert!(sb_nav_before < sb_insp_before);

    // Swap sidebars -> Inspector moves left, Nav + Activity Bar move right (Activity Bar outer edge).
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_sidebar_placement(SidebarPlacement::NavRight, window, cx);
        });
    });
    pump_frames(cx);

    let inspector_after = cx
        .debug_bounds("workspace-inspector")
        .expect("inspector bounds after swap");
    let center_after = cx
        .debug_bounds("workspace-center")
        .expect("center bounds after swap");
    let nav_after = cx
        .debug_bounds("workspace-sidebar")
        .expect("nav bounds after swap");
    let activity_after = cx
        .debug_bounds("workspace-activity-bar")
        .expect("activity bar bounds after swap");

    assert!(
        inspector_after.left() < center_after.left(),
        "inspector must move left of center"
    );
    assert!(
        center_after.right() <= nav_after.left() + gpui_kit::px(2.0),
        "nav sidebar must sit right of center"
    );
    assert!(
        nav_after.right() <= activity_after.left() + gpui_kit::px(2.0),
        "activity bar must stay on outer right edge"
    );

    let sb_nav_after = cx
        .debug_bounds("status-bar-sidebar-toggle")
        .expect("status bar nav toggle after swap")
        .left();
    let sb_insp_after = cx
        .debug_bounds("status-bar-inspector-toggle")
        .expect("status bar inspector toggle after swap")
        .left();
    assert!(
        sb_insp_after < sb_nav_after,
        "status bar toggles must mirror with sidebar swap"
    );

    // Swap back -> original order restored cleanly.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_sidebar_placement(SidebarPlacement::NavLeft, window, cx);
        });
    });
    pump_frames(cx);
    assert!(
        cx.debug_bounds("workspace-activity-bar").unwrap().left()
            < cx.debug_bounds("workspace-inspector").unwrap().left()
    );
}

#[gpui_kit::test]
fn collapsed_nav_sidebar_auto_opens_as_popover_without_pin_controls(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let center_docked = width(cx, "workspace-center");
    let nav_docked = width(cx, "workspace-sidebar");
    assert!(nav_docked > 0.0);
    assert!(cx.debug_bounds("activity-bar-pin-toggle").is_none());

    // Collapsing the nav sidebar reclaims center width; clicking an activity bar icon opens Popover automatically.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_sidebar_collapsed(true, window, cx);
        });
    });
    pump_frames(cx);
    let center_collapsed = width(cx, "workspace-center");
    assert!(
        (center_collapsed - center_docked - nav_docked).abs() < 2.0,
        "collapsing nav sidebar should reclaim docked nav width"
    );
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);

    // Clicking an activity bar icon opens the floating popover WITHOUT shrinking center or showing Pin.
    cx.update(|window, cx| window.click("activity-bar-local", cx));
    pump_frames(cx);
    assert!(width(cx, "workspace-sidebar") > 0.0);
    assert!(cx.debug_bounds("activity-bar-pin-toggle").is_none());
    assert!(cx.debug_bounds("nav-sidebar-pin-toggle").is_none());
    assert!(cx.debug_bounds("nav-sidebar-popover-close").is_some());
    assert!(
        (width(cx, "workspace-center") - center_collapsed).abs() < 1.0,
        "open popover must float over center without squeezing it"
    );

    // Clicking the integrated close button dismisses the floating popover sidebar.
    let close_bounds = cx
        .debug_bounds("nav-sidebar-popover-close")
        .expect("popover close button bounds");
    cx.simulate_click(close_bounds.center(), Modifiers::default());
    pump_frames(cx);
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);

    // Reopen and press Escape to dismiss the floating popover sidebar.
    cx.update(|window, cx| window.click("activity-bar-local", cx));
    pump_frames(cx);
    assert!(width(cx, "workspace-sidebar") > 0.0);
    cx.simulate_keystrokes("escape");
    pump_frames(cx);
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);

    // Open FileTree popover and open a file -> auto-dismisses popover while staying collapsed.
    cx.update(|window, cx| window.click("activity-bar-file-tree", cx));
    pump_frames(cx);
    assert!(width(cx, "workspace-sidebar") > 0.0);
    assert!(cx.debug_bounds("nav-sidebar-popover-close").is_some());
    cx.update(|_window, cx| {
        app.update(cx, |app, cx| {
            app.open_repo_file(std::path::PathBuf::from("README.md"), cx);
        });
    });
    pump_frames(cx);
    assert_eq!(
        width(cx, "workspace-sidebar"),
        0.0,
        "opening a file from FileTree should auto-dismiss popover"
    );

    // Clicking the status bar sidebar toggle docks the sidebar open again.
    cx.update(|window, cx| window.click("status-bar-sidebar-toggle", cx));
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(
            !app.read(cx)
                .active_tab()
                .unwrap()
                .read(cx)
                .is_sidebar_collapsed()
        );
        assert!(!app.read(cx).nav_popover.open);
    });
    assert!(width(cx, "workspace-sidebar") > 0.0);
    assert!((width(cx, "workspace-center") - center_docked).abs() < 2.0);
}

#[gpui_kit::test]
fn popover_hover_open_debounces_and_respects_focus_safety_lock(cx: &mut gpui_kit::TestAppContext) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_sidebar_collapsed(true, window, cx);
            app.set_nav_sidebar_hover_open(true, cx);
        });
    });
    pump_frames(cx);
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);

    // Hover enters item BEFORE parent bar (exact real GPUI dispatch order) ->
    // parent bar hover(true) must NOT cancel the item's open timer.
    for panel in [
        githunk_ui::settings::SidebarPanel::Tags,
        githunk_ui::settings::SidebarPanel::Stashes,
        githunk_ui::settings::SidebarPanel::FileTree,
    ] {
        let target = githunk_ui::ui::ActivityBarTarget::Builtin(panel);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.handle_activity_item_hover(target.clone(), true, window, cx);
                app.handle_activity_bar_hover(true, window, cx);
            });
        });
        cx.executor().advance_clock(Duration::from_millis(340));
        pump_frames(cx);
        assert!(
            width(cx, "workspace-sidebar") > 0.0,
            "hovering {panel:?} directly in child-first order must open popover"
        );
        with_app(cx, |cx| {
            assert_eq!(app.read(cx).active_sidebar_panel, panel);
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.dismiss_nav_popover_sidebar(window, cx);
                app.handle_activity_bar_hover(false, window, cx);
            });
        });
        pump_frames(cx);
        assert_eq!(width(cx, "workspace-sidebar"), 0.0);
    }

    // Leaving before debounce expires must cancel opening.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_activity_item_hover(
                githunk_ui::ui::ActivityBarTarget::Builtin(
                    githunk_ui::settings::SidebarPanel::Tags,
                ),
                true,
                window,
                cx,
            );
            app.handle_activity_bar_hover(true, window, cx);
            app.handle_activity_bar_hover(false, window, cx);
        });
    });
    cx.executor().advance_clock(Duration::from_millis(160));
    pump_frames(cx);
    assert_eq!(
        width(cx, "workspace-sidebar"),
        0.0,
        "leaving before open debounce must cancel popover"
    );

    // Reopen Tags in normal order and verify moving to Stashes switches in place.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_activity_bar_hover(true, window, cx);
            app.handle_activity_item_hover(
                githunk_ui::ui::ActivityBarTarget::Builtin(
                    githunk_ui::settings::SidebarPanel::Tags,
                ),
                true,
                window,
                cx,
            );
        });
    });
    cx.executor().advance_clock(Duration::from_millis(340));
    pump_frames(cx);
    assert!(
        width(cx, "workspace-sidebar") > 0.0,
        "hover peek should open popover after debounce"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_activity_item_hover(
                githunk_ui::ui::ActivityBarTarget::Builtin(
                    githunk_ui::settings::SidebarPanel::Stashes,
                ),
                true,
                window,
                cx,
            );
        });
    });
    pump_frames(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).active_sidebar_panel,
            githunk_ui::settings::SidebarPanel::Stashes
        );
    });

    // Focus safety lock: while sidebar search input is focused, leaving must NOT close popover.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let focus = app
                .search_inputs
                .sidebar_search_input
                .read(cx)
                .focus_handle(cx);
            focus.focus(window, cx);
            app.handle_activity_bar_hover(false, window, cx);
            app.handle_sidebar_surface_hover(false, window, cx);
        });
    });
    cx.executor().advance_clock(Duration::from_millis(350));
    pump_frames(cx);
    assert!(
        width(cx, "workspace-sidebar") > 0.0,
        "focused search input must prevent auto-closing popover"
    );

    // Blurring focus and leaving closes the popover after debounce.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.focus_handle.focus(window, cx);
            app.handle_sidebar_surface_hover(false, window, cx);
        });
    });
    cx.executor().advance_clock(Duration::from_millis(350));
    pump_frames(cx);
    assert_eq!(
        width(cx, "workspace-sidebar"),
        0.0,
        "popover should auto-close after leaving with no safety lock"
    );
}

#[gpui_kit::test]
fn vertical_tab_bar_standalone_supports_left_right_inline_controls_hover_expand_and_toggles(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    assert!(
        cx.debug_bounds("titlebar-layout-menu").is_some(),
        "layout customize button should render in Top mode"
    );

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_tab_bar_placement(TabBarPlacement::SidebarStandalone, window, cx);
        });
    });
    pump_frames(cx);

    // Standalone rests as a compact Chrome-like rail with no collapse/expand toggle mode.
    assert!(cx.debug_bounds("vertical-tab-bar-collapse").is_none());
    assert!(cx.debug_bounds("vertical-tab-bar-expand").is_none());
    assert!(cx.debug_bounds("vertical-tab-bar-expand-header").is_none());
    assert!(cx.debug_bounds("titlebar-settings").is_none());
    assert!(cx.debug_bounds("app-command-toolbar").is_some());
    assert!(cx.debug_bounds("titlebar-layout-menu").is_some());

    let rail_w = width(cx, "vertical-tab-bar");
    let center_at_rest = width(cx, "workspace-center");
    assert!(
        rail_w > 0.0 && rail_w < 80.0,
        "expected rail width, got {rail_w}"
    );

    // Hovering smoothly animates width open via GPUI spring without reflowing main body.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_vertical_tab_hover(true, window, cx);
        });
    });
    pump_motion(cx, 300 + 48);
    let mid_w = width(cx, "vertical-tab-bar");
    assert!(
        mid_w > rail_w && mid_w < 210.0,
        "standalone rail must animate through intermediate width, got {mid_w} (rail={rail_w})"
    );
    assert!(
        (width(cx, "workspace-center") - center_at_rest).abs() < 1.0,
        "expanding standalone rail must not shift workspace center"
    );

    // Mid-flight interrupt: leave, retract partway, then re-enter immediately.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_vertical_tab_hover(false, window, cx);
        });
    });
    pump_motion(cx, 120 + 48);
    let retract_w = width(cx, "vertical-tab-bar");
    assert!(
        retract_w > rail_w,
        "retracting rail should still be animating smoothly, got {retract_w}"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_vertical_tab_hover(true, window, cx);
        });
    });
    pump_motion(cx, 400);
    let expanded_w = width(cx, "vertical-tab-bar");
    assert!(
        expanded_w > mid_w,
        "re-entering mid-retraction should finish expanded: expanded={expanded_w}, mid={mid_w}"
    );
    assert!(
        (width(cx, "workspace-center") - center_at_rest).abs() < 1.0,
        "expanded standalone rail must float without squeezing center"
    );

    // Inline controls share one header band when expanded.
    let hub = cx
        .debug_bounds("vertical-tab-hub")
        .expect("inline hub button");
    let settings = cx
        .debug_bounds("vertical-tab-settings")
        .expect("inline settings button");
    assert!((hub.center().y - settings.center().y).abs() < gpui_kit::px(2.0));

    // Toggling Settings opens Settings without creating a tab row; clicking again returns to repo.
    cx.simulate_click(settings.center(), Modifiers::default());
    pump_frames(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).active_app_tab().unwrap().id,
            AppTabId::Settings
        );
    });
    assert!(
        !element_exists(
            cx,
            gpui_kit::SharedString::from(format!("vtab-item-{}", AppTabId::Settings.key())).into(),
        ),
        "Settings must not appear as a tab row in vertical mode"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_vertical_tab_hover(true, window, cx);
        });
    });
    pump_motion(cx, 300 + 400);
    let settings_active = cx
        .debug_bounds("vertical-tab-settings")
        .expect("settings icon stays reachable on Settings page");
    cx.simulate_click(settings_active.center(), Modifiers::default());
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(app.read(cx).active_tab().is_some());
        assert!(app.read(cx).app_tab_index(AppTabId::Settings).is_none());
    });

    // Toggling Hub opens Hub without creating a tab row; clicking again returns to repo.
    let hub_btn = cx
        .debug_bounds("vertical-tab-hub")
        .expect("hub icon visible");
    cx.simulate_click(hub_btn.center(), Modifiers::default());
    pump_frames(cx);
    with_app(cx, |cx| {
        assert_eq!(app.read(cx).active_app_tab().unwrap().id, AppTabId::Hub);
    });
    assert!(
        !element_exists(
            cx,
            gpui_kit::SharedString::from(format!("vtab-item-{}", AppTabId::Hub.key())).into(),
        ),
        "Hub must not appear as a tab row in vertical mode"
    );
    let hub_active = cx
        .debug_bounds("vertical-tab-hub")
        .expect("hub icon stays reachable on Hub page");
    cx.simulate_click(hub_active.center(), Modifiers::default());
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(app.read(cx).active_tab().is_some());
        assert!(app.read(cx).app_tab_index(AppTabId::Hub).is_none());
    });

    // Escape dismisses the expanded standalone rail immediately via motion_epoch reset.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_vertical_tab_hover(true, window, cx);
        });
    });
    pump_motion(cx, 300 + 400);
    assert!(width(cx, "vertical-tab-bar") > rail_w + 100.0);
    cx.simulate_keystrokes("escape");
    pump_frames(cx);
    assert!(
        (width(cx, "vertical-tab-bar") - rail_w).abs() < 1.5,
        "Escape should dismiss expanded standalone rail immediately"
    );

    // Standalone column stays pinned far left when Nav <-> Inspector swap.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_sidebar_placement(SidebarPlacement::NavRight, window, cx);
        });
    });
    pump_frames(cx);
    let vtabs = cx
        .debug_bounds("vertical-tab-bar")
        .expect("standalone vertical tab bar");
    let inspector = cx
        .debug_bounds("workspace-inspector")
        .expect("inspector after swap");
    let activity = cx
        .debug_bounds("workspace-activity-bar")
        .expect("activity bar after swap");
    assert!(vtabs.right() <= inspector.left() + gpui_kit::px(2.0));
    assert!(inspector.left() < activity.left());

    // Moving standalone column to Right pins it past the activity bar / right edge.
    cx.update(|_window, cx| {
        app.update(cx, |app, cx| {
            app.set_standalone_tab_bar_side(StandaloneTabBarSide::Right, cx);
        });
    });
    pump_frames(cx);
    let vtabs_right = cx
        .debug_bounds("vertical-tab-bar")
        .expect("standalone vertical tab bar on right");
    let activity_now = cx
        .debug_bounds("workspace-activity-bar")
        .expect("activity bar with standalone right");
    assert!(
        vtabs_right.left() >= activity_now.right() - gpui_kit::px(2.0),
        "standalone right tab bar must sit at the far right edge"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_vertical_tab_hover(true, window, cx);
        });
    });
    pump_motion(cx, 300 + 400);
    assert!(
        width(cx, "vertical-tab-bar") > rail_w,
        "right-side standalone rail must also expand smoothly on hover"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_vertical_tab_hover(false, window, cx);
        });
    });
    pump_motion(cx, 120 + 400);
    assert!(
        (width(cx, "vertical-tab-bar") - rail_w).abs() < 1.5,
        "leaving standalone rail must smoothly retract to rail width"
    );
}

#[gpui_kit::test]
fn vertical_tab_bar_embedded_lives_in_left_sidebar_for_both_nav_sides_and_non_repo_pages(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    assert!(cx.debug_bounds("activity-bar-tabs").is_none());

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_tab_bar_placement(TabBarPlacement::SidebarEmbedded, window, cx);
        });
    });
    pump_frames(cx);
    assert!(cx.debug_bounds("vertical-tab-bar").is_none());
    assert!(cx.debug_bounds("titlebar-layout-menu").is_some());
    assert!(cx.debug_bounds("activity-bar-tabs").is_some());
    let embedded = cx
        .debug_bounds("vertical-tab-bar-embedded")
        .expect("embedded vertical tabs panel inside nav sidebar");
    let nav = cx.debug_bounds("workspace-sidebar").expect("nav bounds");
    assert!((embedded.left() - nav.left()).abs() < gpui_kit::px(2.0));
    assert!((embedded.size.height - nav.size.height).abs() < gpui_kit::px(2.0));
    let hub = cx
        .debug_bounds("vertical-tab-hub")
        .expect("embedded inline hub button");
    let settings = cx
        .debug_bounds("vertical-tab-settings")
        .expect("embedded inline settings button");
    assert!((hub.center().y - settings.center().y).abs() < gpui_kit::px(2.0));

    // Clicking Local switches away from Tabs to Branches; clicking Tabs returns.
    cx.update(|window, cx| window.click("activity-bar-local", cx));
    pump_frames(cx);
    assert!(cx.debug_bounds("vertical-tab-bar-embedded").is_none());
    assert!(cx.debug_bounds("sidebar-header-local").is_some());
    cx.update(|window, cx| window.click("activity-bar-tabs", cx));
    pump_frames(cx);
    assert!(cx.debug_bounds("vertical-tab-bar-embedded").is_some());

    // Collapsing the nav sidebar automatically makes Tabs open as a floating popover without squeezing center.
    let docked_center = width(cx, "workspace-center");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_sidebar_collapsed(true, window, cx);
        });
    });
    pump_frames(cx);
    let collapsed_center = width(cx, "workspace-center");
    assert!(collapsed_center > docked_center);
    cx.update(|window, cx| window.click("activity-bar-tabs", cx));
    pump_frames(cx);
    assert!(cx.debug_bounds("vertical-tab-bar-embedded").is_some());
    assert!(cx.debug_bounds("nav-sidebar-pin-toggle").is_none());
    let tabs_close = cx
        .debug_bounds("nav-sidebar-popover-close")
        .expect("embedded tabs popover close button");
    assert!((width(cx, "workspace-center") - collapsed_center).abs() < 1.0);
    cx.simulate_click(tabs_close.center(), Modifiers::default());
    pump_frames(cx);
    assert!(cx.debug_bounds("vertical-tab-bar-embedded").is_none());

    // On non-repo pages (Hub), open repo tabs remain reachable on the nav sidebar's side.
    cx.update(|_window, cx| {
        app.update(cx, |app, cx| {
            app.open_hub(cx);
        });
    });
    pump_frames(cx);
    let hub_vtabs_left = cx
        .debug_bounds("vertical-tab-bar")
        .expect("non-repo page in embedded mode should still show vertical tab bar");
    assert!(hub_vtabs_left.left() < gpui_kit::px(2.0));

    // When NavRight is active, opening Hub must keep the vertical tab bar on the right side.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.activate_app_tab(0, cx);
            app.set_sidebar_collapsed(false, window, cx);
            app.set_sidebar_placement(SidebarPlacement::NavRight, window, cx);
        });
    });
    pump_frames(cx);
    let tabs_icon = cx
        .debug_bounds("activity-bar-tabs")
        .expect("tabs icon on right activity bar");
    let center = cx
        .debug_bounds("workspace-center")
        .expect("workspace center after swap");
    assert!(
        tabs_icon.left() > center.right() - gpui_kit::px(2.0),
        "activity bar tabs icon should sit on the right side"
    );
    cx.update(|_window, cx| {
        app.update(cx, |app, cx| {
            app.open_hub(cx);
        });
    });
    pump_frames(cx);
    let hub_vtabs_right = cx
        .debug_bounds("vertical-tab-bar")
        .expect("non-repo page in embedded NavRight mode should keep vertical tab bar");
    assert!(
        hub_vtabs_right.left() > gpui_kit::px(200.0)
            && hub_vtabs_right.right() > hub_vtabs_right.size.width,
        "vertical tab bar must stay on the right side on Hub when NavRight is active, got {:?}",
        hub_vtabs_right
    );

    // Switching back to Top hides the Activity Bar Tabs icon and falls back to Local.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.activate_app_tab(0, cx);
            app.set_sidebar_placement(SidebarPlacement::NavLeft, window, cx);
            app.set_tab_bar_placement(TabBarPlacement::Top, window, cx);
        });
    });
    pump_frames(cx);
    assert!(cx.debug_bounds("activity-bar-tabs").is_none());
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).active_sidebar_panel,
            githunk_ui::settings::SidebarPanel::Local
        );
    });
}

#[gpui_kit::test]
fn popover_sidebar_scroll_does_not_scroll_underlying_commit_graph(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (repo, _older_oid) = super::commit_graph::paginated_history_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(360.)));
    pump_frames(cx);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_sidebar_collapsed(true, window, cx);
        });
    });
    pump_frames(cx);
    cx.update(|window, cx| window.click("activity-bar-local", cx));
    pump_frames(cx);

    let sidebar_bounds = cx
        .debug_bounds("workspace-sidebar")
        .expect("floating popover sidebar bounds");
    let graph_bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("commit graph scroll bounds");
    let overlap_left = sidebar_bounds.left().max(graph_bounds.left());
    let overlap_right = sidebar_bounds.right().min(graph_bounds.right());
    assert!(
        overlap_left < overlap_right,
        "popover sidebar should overlap commit graph: sidebar={sidebar_bounds:?}, graph={graph_bounds:?}"
    );
    let inside_popover = gpui_kit::point(
        (overlap_left + overlap_right) * 0.5,
        graph_bounds.center().y,
    );
    let before_y = app.read_with(cx, |app, _| app.graph_ui.commit_graph_scroll.offset().y);

    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: inside_popover,
                delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -4.0)),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    pump_frames(cx);
    let after_inside_y = app.read_with(cx, |app, _| app.graph_ui.commit_graph_scroll.offset().y);
    assert_eq!(
        after_inside_y, before_y,
        "scrolling inside floating popover must not scroll underlying commit graph"
    );

    let outside_popover = gpui_kit::point(
        sidebar_bounds.right() + gpui_kit::px(40.0),
        graph_bounds.center().y,
    );
    assert!(
        outside_popover.x < graph_bounds.right(),
        "outside scroll probe must land inside commit graph: probe={outside_popover:?}, graph={graph_bounds:?}"
    );
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: outside_popover,
                delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -4.0)),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    pump_frames(cx);
    let after_outside_y = app.read_with(cx, |app, _| app.graph_ui.commit_graph_scroll.offset().y);
    assert!(
        after_outside_y < before_y,
        "commit graph should still scroll when wheel events happen outside popover: before={before_y:?}, after={after_outside_y:?}"
    );
}

#[gpui_kit::test]
fn vertical_tab_bar_renders_workspace_group_line_and_selected_repo_indicator(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let (ws_id, _repo_key) = cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let active = app.active_app_tab().expect("active repo tab");
            let repo_key = active.id.key();
            let tab = app.active_tab().expect("repo tab entity");
            let session_id = tab.read(cx).session_id.clone();
            let repo_path = app.persisted_tab_path_for(tab.read(cx));
            let ws_id = app.tab_state.workspaces.create_workspace(
                "Core".to_owned(),
                githunk_ui::types::WorkspaceColor::Blue,
                None,
                Vec::new(),
            );
            let _other_ws = app.tab_state.workspaces.create_workspace(
                "Other".to_owned(),
                githunk_ui::types::WorkspaceColor::Green,
                None,
                Vec::new(),
            );
            app.assign_repo_to_workspace(&repo_path, Some(&ws_id), cx);
            assert!(app.tab_state.workspaces.should_group());
            assert_eq!(
                app.tab_state
                    .workspaces
                    .workspace_for_repo_id(&session_id)
                    .map(|ws| ws.id.as_str()),
                Some(ws_id.as_str())
            );
            app.settings_form.settings.tab_bar_display_mode =
                githunk_ui::settings::TabBarDisplayMode::WorkspaceGroups;
            app.set_tab_bar_placement(TabBarPlacement::SidebarStandalone, window, cx);
            (ws_id, repo_key)
        })
    });
    pump_frames(cx);

    // Resting rail state: both workspace group accent line and active repo indicator are visible.
    let rail_line = cx
        .debug_bounds("vtab-ws-group-line")
        .expect("workspace group line must render in standalone rail");
    let rail_active = cx
        .debug_bounds("vtab-active-indicator")
        .expect("active repo indicator must render in standalone rail");
    assert!(rail_line.size.width > gpui_kit::px(0.0) && rail_line.size.height > gpui_kit::px(0.0));
    assert!(
        rail_active.size.width > gpui_kit::px(0.0) && rail_active.size.height > gpui_kit::px(0.0)
    );

    // Expanded standalone state: group line, pill header, and active indicator all stay visible.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_vertical_tab_hover(true, window, cx);
        });
    });
    pump_motion(cx, 300 + 400);
    let expanded_line = cx
        .debug_bounds("vtab-ws-group-line")
        .expect("workspace group line must render in expanded standalone bar");
    let expanded_active = cx
        .debug_bounds("vtab-active-indicator")
        .expect("active repo indicator must render in expanded standalone bar");
    assert!(
        expanded_line.size.width > gpui_kit::px(0.0)
            && expanded_line.size.height > gpui_kit::px(0.0)
    );
    assert!(
        expanded_active.size.width > gpui_kit::px(0.0)
            && expanded_active.size.height > gpui_kit::px(0.0)
    );

    // Collapsing workspace group animates disclosure closed and hides group accent line.
    cx.update(|_window, cx| {
        app.update(cx, |app, cx| {
            app.tab_state.workspaces.set_tabbar_collapsed(&ws_id, true);
            cx.notify();
        });
    });
    pump_motion(cx, 200);
    assert!(
        cx.debug_bounds("vtab-ws-group-line").is_none(),
        "collapsing workspace group must hide group line after disclosure transition"
    );

    // Re-expanding brings the group line back smoothly.
    cx.update(|_window, cx| {
        app.update(cx, |app, cx| {
            app.tab_state.workspaces.set_tabbar_collapsed(&ws_id, false);
            cx.notify();
        });
    });
    pump_motion(cx, 200);
    assert!(
        cx.debug_bounds("vtab-ws-group-line").is_some(),
        "re-expanding workspace group must restore group line"
    );

    // Embedded panel state: group line and active indicator are also visible.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_tab_bar_placement(TabBarPlacement::SidebarEmbedded, window, cx);
        });
    });
    pump_frames(cx);
    assert!(cx.debug_bounds("vertical-tab-bar-embedded").is_some());
    let embedded_line = cx
        .debug_bounds("vtab-ws-group-line")
        .expect("workspace group line must render in embedded panel");
    let embedded_active = cx
        .debug_bounds("vtab-active-indicator")
        .expect("active repo indicator must render in embedded panel");
    assert!(
        embedded_line.size.width > gpui_kit::px(0.0)
            && embedded_line.size.height > gpui_kit::px(0.0)
    );
    assert!(
        embedded_active.size.width > gpui_kit::px(0.0)
            && embedded_active.size.height > gpui_kit::px(0.0)
    );
}

#[gpui_kit::test]
fn nav_popover_animates_presence_enter_and_exit(cx: &mut gpui_kit::TestAppContext) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_sidebar_collapsed(true, window, cx);
        });
    });
    pump_frames(cx);
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);
    assert!(
        cx.debug_bounds("workspace-sidebar-popover-exiting")
            .is_none()
    );

    // Open popover -> enters cleanly.
    cx.update(|window, cx| window.click("activity-bar-local", cx));
    pump_motion(cx, 450);
    assert!(width(cx, "workspace-sidebar") > 0.0);
    assert!(
        cx.debug_bounds("workspace-sidebar-popover-exiting")
            .is_none()
    );

    // Dismiss via close button -> layout slot collapses immediately while exiting ghost animates out.
    let close_bounds = cx
        .debug_bounds("nav-sidebar-popover-close")
        .expect("popover close button bounds");
    cx.simulate_click(close_bounds.center(), Modifiers::default());
    pump_motion(cx, 40);
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);
    assert!(
        cx.debug_bounds("workspace-sidebar-popover-exiting")
            .is_some(),
        "dismissed popover should animate out via Presence exiting phase"
    );

    // Finish exit transition -> ghost unmounts completely.
    pump_motion(cx, 450);
    assert!(
        cx.debug_bounds("workspace-sidebar-popover-exiting")
            .is_none(),
        "exiting popover ghost must unmount after Presence reaches Absent"
    );
}

#[gpui_kit::test]
#[should_panic(expected = "not implemented")]
fn unified_titlebar_empty_area_drag_starts_window_move(cx: &mut gpui_kit::TestAppContext) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1400.), gpui_kit::px(800.)));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_tab_bar_placement(TabBarPlacement::SidebarStandalone, window, cx);
        });
    });
    pump_frames(cx);

    let center_pills = cx
        .debug_bounds("toolbar-center-pills")
        .expect("center pills bounds");
    let header = cx
        .debug_bounds("app-command-toolbar")
        .expect("unified titlebar bounds");
    let drag_start = gpui_kit::point(center_pills.right() + gpui_kit::px(24.0), header.center().y);
    assert!(
        drag_start.x < header.right(),
        "drag start {drag_start:?} must stay inside header {header:?}"
    );
    let drag_end = gpui_kit::point(drag_start.x + gpui_kit::px(12.0), drag_start.y);
    cx.simulate_mouse_down(
        drag_start,
        gpui_kit::MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(drag_end, gpui_kit::MouseButton::Left, Modifiers::default());
}
