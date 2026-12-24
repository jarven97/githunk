use super::super::*;

pub(super) fn run_sidebar_collapse_and_expand(cx: &mut gpui_kit::TestAppContext) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let sidebar_before = width(cx, "workspace-sidebar");
    let activity_bar_before = width(cx, "workspace-activity-bar");

    let center_before = width(cx, "workspace-center");
    for id in [
        "activity-bar-local",
        "activity-bar-stashes",
        "activity-bar-tags",
        "activity-bar-worktrees",
        "activity-bar-submodules",
        "activity-bar-file-tree",
    ] {
        assert!(element_exists(cx, id.into()), "missing {id}");
    }

    cx.update(|window, cx| {
        window.click("status-bar-sidebar-toggle", cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert_eq!(width(cx, "workspace-activity-bar"), activity_bar_before);
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);
    assert!((width(cx, "workspace-center") - center_before - sidebar_before).abs() < 1.0);
    assert!(cx.debug_bounds("sidebar-header-local").is_none());
    with_app(cx, |cx| {
        assert!(
            app.read(cx)
                .active_tab()
                .expect("sidebar tab")
                .read(cx)
                .is_sidebar_collapsed()
        );
    });

    cx.update(|window, cx| window.click("status-bar-sidebar-toggle", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(width(cx, "workspace-sidebar"), sidebar_before);
    assert_eq!(width(cx, "workspace-center"), center_before);
    assert!(cx.debug_bounds("sidebar-header-local").is_some());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
        assert!(!tab.is_sidebar_collapsed());
        for group in [
            SidebarGroup::Local,
            SidebarGroup::Remote,
            SidebarGroup::Stashes,
            SidebarGroup::Tags,
            SidebarGroup::Worktrees,
            SidebarGroup::Submodules,
        ] {
            assert_eq!(
                tab.is_sidebar_group_collapsed(group),
                group.collapsed_by_default(),
            );
        }
    });
}

pub(super) fn run_activity_bar_switches_panels_and_collapses_on_reclick(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let sidebar_before = width(cx, "workspace-sidebar");
    assert!(cx.debug_bounds("workspace-activity-bar").is_some());
    assert!(cx.debug_bounds("workspace-sidebar").is_some());
    assert!(cx.debug_bounds("repo-file-tree-panel").is_none());

    // Clicking the active Local icon collapses the side panel.
    cx.update(|window, cx| window.click("activity-bar-local", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(app.active_tab().unwrap().read(cx).is_sidebar_collapsed());
    });

    // Clicking the FileTree icon while collapsed auto-opens it as a floating popover.
    cx.update(|window, cx| window.click("activity-bar-file-tree", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("repo-file-tree-panel").is_some());
    assert_eq!(width(cx, "workspace-sidebar"), sidebar_before);
    assert!((width(cx, "repo-file-tree-panel") - (sidebar_before - 2.0)).abs() < 1.0);
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(
            app.active_sidebar_panel,
            crate::settings::SidebarPanel::FileTree
        );
        assert!(app.active_tab().unwrap().read(cx).is_sidebar_collapsed());
        assert!(app.nav_popover.open);
    });

    // Clicking Tags switches to the Tags panel.
    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("repo-file-tree-panel").is_none());
    assert!(cx.debug_bounds("sidebar-header-tags").is_some());
    assert!((width(cx, "workspace-sidebar") - sidebar_before).abs() < 1.0);
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(
            app.active_sidebar_panel,
            crate::settings::SidebarPanel::Tags
        );
    });

    // Clicking Branches switches back to the unified Branches panel showing both Local and Remote collapsible sections.
    cx.update(|window, cx| window.click("activity-bar-local", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("sidebar-header-local").is_some());
    assert!(cx.debug_bounds("sidebar-header-remote").is_some());
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(
            app.active_sidebar_panel,
            crate::settings::SidebarPanel::Local
        );
    });
}

pub(super) fn run_sidebar_drag_collapses_to_the_rail(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let rem_size = cx.update(|window, _| window.rem_size());
    let dragged_width =
        f32::from(rems(crate::SIDEBAR_COLLAPSE_THRESHOLD - 0.25).to_pixels(rem_size));
    let sidebar = cx
        .debug_bounds("workspace-sidebar")
        .expect("sidebar laid out");

    let seam = gpui_kit::point(sidebar.right() - gpui_kit::px(1.), sidebar.center().y);
    drag(
        cx,
        seam,
        gpui_kit::px(dragged_width) - seam.x + sidebar.left(),
    );
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert_eq!(width(cx, "workspace-sidebar"), 0.0);
    assert!(cx.debug_bounds("workspace-activity-bar").is_some());
    assert!(element_exists(cx, "status-bar-sidebar-toggle".into()));
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
        assert!(tab.is_sidebar_collapsed());
    });
}

pub(super) fn run_sidebar_drag_expands_from_the_rail(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let rem_size = cx.update(|window, _| window.rem_size());
    cx.update(|window, cx| {
        window.click("status-bar-sidebar-toggle", cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);
    let slot = cx
        .debug_bounds("workspace-sidebar")
        .expect("collapsed sidebar slot laid out");
    let handle = cx.update(|window, _| window.find("workspace-sidebar-rail-handle").bounds());

    let expanded_width =
        f32::from(rems(crate::SIDEBAR_COLLAPSE_THRESHOLD + 2.0).to_pixels(rem_size));
    let rail_seam = gpui_kit::point(handle.center().x, handle.center().y);
    drag(
        cx,
        rail_seam,
        gpui_kit::px(expanded_width) + slot.left() - rail_seam.x,
    );
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    // Dragging out from the collapsed edge expands smoothly to the dragged width
    // and remembers it on collapse/expand.
    assert!((width(cx, "workspace-sidebar") - expanded_width).abs() < 2.0);
    assert!(element_exists(cx, "status-bar-sidebar-toggle".into()));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!((f32::from(app.sidebar_expanded_width) - expanded_width).abs() < 2.0);
        let tab = app.active_tab().expect("sidebar tab").read(cx);
        assert!(!tab.is_sidebar_collapsed());
    });

    cx.update(|window, cx| {
        window.click("status-bar-sidebar-toggle", cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);
    cx.update(|window, cx| window.click("status-bar-sidebar-toggle", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!((width(cx, "workspace-sidebar") - expanded_width).abs() < 2.0);
}

pub(super) fn run_sidebar_rail_appears_while_dragging(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let rem_size = cx.update(|window, _| window.rem_size());
    let dragged_width = f32::from(rems(2.5).to_pixels(rem_size));
    let sidebar = cx
        .debug_bounds("workspace-sidebar")
        .expect("sidebar laid out");
    let origin = gpui_kit::point(sidebar.right() - gpui_kit::px(1.), sidebar.center().y);
    let released = gpui_kit::point(sidebar.left() + gpui_kit::px(dragged_width), origin.y);
    cx.update(|window, cx| {
        let modifiers = window.modifiers();
        window.render_frame(cx);
        window.dispatch_event(
            gpui_kit::MouseMoveEvent {
                position: origin,
                pressed_button: None,
                modifiers,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.dispatch_event(
            gpui_kit::MouseDownEvent {
                position: origin,
                modifiers,
                button: gpui_kit::MouseButton::Left,
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        // The move that starts the drag is consumed by drag initiation, so
        // a second move reaches the resize listener while the button is held.
        for _ in 0..2 {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: released,
                    pressed_button: Some(gpui_kit::MouseButton::Left),
                    modifiers,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        }
    });
    // The drag is live: the collapsed slot replaces the sidebar before release,
    // while the tab still reports the committed expanded state.
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
        assert!(!tab.is_sidebar_collapsed());
    });

    cx.simulate_mouse_up(
        released,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
        assert!(tab.is_sidebar_collapsed());
    });
}

pub(super) fn run_sidebar_intermediate_drag_stays_expanded(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let rem_size = cx.update(|window, _| window.rem_size());
    let dragged_width = f32::from(rems(9.).to_pixels(rem_size));
    let sidebar = cx
        .debug_bounds("workspace-sidebar")
        .expect("sidebar laid out");

    let seam = gpui_kit::point(sidebar.right() - gpui_kit::px(1.), sidebar.center().y);
    drag(
        cx,
        seam,
        gpui_kit::px(dragged_width) - seam.x + sidebar.left(),
    );
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!((width(cx, "workspace-sidebar") - dragged_width).abs() < 1.0);
    assert!(cx.debug_bounds("workspace-sidebar-collapsed").is_none());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
        assert!(!tab.is_sidebar_collapsed());
    });
}

pub(super) fn run_sidebar_groups_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let tab_id = with_app(cx, |cx| tab.read(cx).id);

    // Each Git section has its own fixed icon in the left activity bar and renders its dedicated panel.
    assert!(
        cx.debug_bounds("sidebar-header-remote").is_some(),
        "remote collapsible section should be rendered inside the Branches panel"
    );
    for (activity_id, selector) in [
        ("activity-bar-local", "sidebar-header-local"),
        ("activity-bar-stashes", "sidebar-header-stashes"),
        ("activity-bar-tags", "sidebar-header-tags"),
        ("activity-bar-worktrees", "sidebar-header-worktrees"),
        ("activity-bar-submodules", "sidebar-header-submodules"),
    ] {
        if activity_id != "activity-bar-local" {
            cx.update(|window, cx| window.click(activity_id, cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
        }
        assert!(
            cx.debug_bounds(selector).is_some(),
            "{selector} panel header should be visible"
        );
    }

    // Virtual scrolling works inside the dedicated Tags panel with 100 tags.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("sidebar tab").clone();
        tab.update(cx, |tab, cx| {
            let mut snapshot = tab.snapshot.clone().expect("sidebar snapshot");
            snapshot.tags = (0..100)
                .map(|index| std::sync::Arc::<str>::from(format!("tag-{index}")))
                .collect();
            snapshot.sidebar_fingerprint += 1;
            tab.apply_snapshot(snapshot);
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    cx.update(|window, cx| {
        window.scroll(
            gpui_kit::ElementId::Name(format!("sidebar-entry-{tab_id}-Tags-tag-0").into()),
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                gpui_kit::px(0.),
                gpui_kit::px(-10_000.),
            )),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(element_exists(
        cx,
        gpui_kit::ElementId::Name(format!("sidebar-entry-{tab_id}-Tags-tag-99").into())
    ));
}

pub(super) fn run_sidebar_right_click_opens_the_menu_on_the_first_press(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let tab_id = with_app(cx, |cx| tab.read(cx).id);
    let stash_reference = with_app(cx, |cx| {
        tab.read(cx)
            .snapshot
            .as_ref()
            .expect("sidebar snapshot")
            .stashes[0]
            .reference
            .clone()
    });
    let checkout_label = crate::t!("commit_menu.checkout_detached").to_string();
    let apply_label =
        crate::t!("sidebar_menu.apply_stash", reference = &stash_reference).to_string();
    let head_before = GitCli::default()
        .output(&repo.path, &["rev-parse", "HEAD"], None)
        .expect("read HEAD before right clicks");
    assert!(
        !menu_has_label(cx, &checkout_label),
        "the menu starts closed"
    );

    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));

    assert!(
        menu_has_label(cx, &checkout_label),
        "the first right click opens the tag context menu"
    );
    with_app(cx, |cx| {
        assert!(
            app.read(cx)
                .sidebar_view
                .read(cx)
                .selected_entry()
                .is_none(),
            "a right click must not select the entry"
        );
    });

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.click("activity-bar-stashes", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    right_click_element(cx, sidebar_entry(tab_id, "Stashes", &stash_reference));

    assert!(
        menu_has_label(cx, &apply_label),
        "the first right click on a stash opens its context menu"
    );
    assert!(
        !menu_has_label(cx, &checkout_label),
        "the previous entry's menu is closed"
    );
    with_app(cx, |cx| {
        assert!(
            app.read(cx)
                .sidebar_view
                .read(cx)
                .selected_entry()
                .is_none(),
            "right clicking a stash must not select it"
        );
    });

    click_graph_row(cx, 1, gpui_kit::Modifiers::default());
    assert!(
        !menu_has_label(cx, &apply_label),
        "clicking outside the menu dismisses it"
    );
    let head_after = GitCli::default()
        .output(&repo.path, &["rev-parse", "HEAD"], None)
        .expect("read HEAD after right clicks");
    assert_eq!(
        head_after.stdout, head_before.stdout,
        "right clicks must not check out anything"
    );
}

pub(super) fn run_sidebar_context_menu_closes_and_reopens(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    let checkout_label = crate::t!("commit_menu.checkout_detached").to_string();

    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));
    assert!(menu_has_label(cx, &checkout_label));

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        !menu_has_label(cx, &checkout_label),
        "Escape dismisses the sidebar context menu"
    );

    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        menu_has_label(cx, &checkout_label),
        "dismissing returns focus to the entry, so Shift+F10 reopens the menu"
    );

    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        !menu_has_label(cx, &checkout_label),
        "Shift+F10 on an open menu closes it"
    );
}

pub(super) fn run_sidebar_context_menu_action_reuses_the_active_app_borrow(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));
    let checkout_label = crate::t!("commit_menu.checkout_detached").to_string();
    assert!(menu_has_label(cx, &checkout_label));
    click_label(cx, &checkout_label);
    cx.run_until_parked();

    let cli = GitCli::default();
    assert!(
        !cli.output_unchecked(&repo.path, &["symbolic-ref", "HEAD"], None)
            .expect("inspect HEAD after tag checkout")
            .status
            .success(),
        "checking out the tag detaches HEAD"
    );
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert!(tab.busy.is_none());
        assert!(tab.error.is_none());
        assert_eq!(
            tab.notice.as_deref(),
            Some(crate::t!("commit_menu.checked_out").as_ref())
        );
    });
}

pub(super) fn run_sidebar_menu_button_opens_the_context_menu(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let entry = sidebar_entry(tab_id, "Tags", "v1.0.0");
    let menu_button = sidebar_menu_button(tab_id, "Tags", "v1.0.0");
    let checkout_label = crate::t!("commit_menu.checkout_detached").to_string();
    let head_before = GitCli::default()
        .output(&repo.path, &["rev-parse", "HEAD"], None)
        .expect("read HEAD before opening the menu");
    assert!(
        !menu_has_label(cx, &checkout_label),
        "the menu starts closed"
    );

    let row_bounds = cx.update(|window, _| window.find(entry).bounds());
    cx.simulate_mouse_move(row_bounds.center(), None, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        element_exists(cx, menu_button.clone()),
        "the trailing menu button is laid out inside the hovered row"
    );

    let button_bounds = cx.update(|window, _| window.find(menu_button).bounds());
    cx.simulate_mouse_move(button_bounds.center(), None, gpui_kit::Modifiers::default());
    cx.simulate_click(button_bounds.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(
        menu_has_label(cx, &checkout_label),
        "clicking the row menu button opens the same context menu"
    );
    with_app(cx, |cx| {
        assert!(
            app.read(cx)
                .sidebar_view
                .read(cx)
                .selected_entry()
                .is_none(),
            "the menu button must not select the entry"
        );
    });
    let head_after = GitCli::default()
        .output(&repo.path, &["rev-parse", "HEAD"], None)
        .expect("read HEAD after opening the menu");
    assert_eq!(
        head_after.stdout, head_before.stdout,
        "opening the row menu must not check out anything"
    );

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        !menu_has_label(cx, &checkout_label),
        "escape dismisses the row menu"
    );
}

pub(super) fn run_sidebar_menu_button_keeps_the_menu_focused(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let entry = sidebar_entry(tab_id, "Tags", "v1.0.0");
    let menu_button = sidebar_menu_button(tab_id, "Tags", "v1.0.0");
    let checkout_label = crate::t!("commit_menu.checkout_detached").to_string();

    let row_bounds = cx.update(|window, _| window.find(entry).bounds());
    cx.simulate_mouse_move(row_bounds.center(), None, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let button_bounds = cx.update(|window, _| window.find(menu_button).bounds());
    cx.simulate_mouse_move(button_bounds.center(), None, gpui_kit::Modifiers::default());
    cx.simulate_click(button_bounds.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(menu_has_label(cx, &checkout_label), "the menu opens");

    cx.simulate_keystrokes("down");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(
        !menu_has_label(cx, &checkout_label),
        "the menu keeps focus after opening from the row menu button and activates on Enter"
    );
}

pub(super) fn run_sidebar_right_click_on_the_row_menu_button_opens_the_menu(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let checkout_label = crate::t!("commit_menu.checkout_detached").to_string();

    let row_bounds = cx.update(|window, _| {
        window
            .find(sidebar_entry(tab_id, "Tags", "v1.0.0"))
            .bounds()
    });
    cx.simulate_mouse_move(row_bounds.center(), None, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    right_click_element(cx, sidebar_menu_button(tab_id, "Tags", "v1.0.0"));
    assert!(
        menu_has_label(cx, &checkout_label),
        "a right click on the row menu button opens the menu"
    );
}

pub(super) fn run_sidebar_right_click_switches_rows_while_a_menu_is_open(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    cx.update(|window, cx| window.click("activity-bar-local", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let branch_menu = crate::t!("commit_menu.create_branch").to_string();

    right_click_element(cx, sidebar_entry(tab_id, "Local", "feature/review"));
    assert!(
        menu_has_label(cx, &branch_menu),
        "the first branch menu opens"
    );

    right_click_element(cx, sidebar_entry(tab_id, "Local", "main"));
    assert!(
        menu_has_label(cx, &branch_menu),
        "a right click on another row opens its menu on the first press"
    );
}
