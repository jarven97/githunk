use super::*;

fn run_sidebar_collapse_and_expand(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_collapses_to_a_rail_and_expands_without_losing_state() {
    with_test_context(
        "sidebar_collapses_to_a_rail_and_expands_without_losing_state",
        run_sidebar_collapse_and_expand,
    );
}

fn run_activity_bar_switches_panels_and_collapses_on_reclick(cx: &mut gpui_kit::TestAppContext) {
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

    // Clicking the FileTree icon expands and switches to the file tree panel.
    cx.update(|window, cx| window.click("activity-bar-file-tree", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("repo-file-tree-panel").is_some());
    assert_eq!(width(cx, "repo-file-tree-panel"), sidebar_before);
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(
            app.active_sidebar_panel,
            crate::settings::SidebarPanel::FileTree
        );
        assert!(!app.active_tab().unwrap().read(cx).is_sidebar_collapsed());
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
    assert_eq!(width(cx, "workspace-sidebar"), sidebar_before);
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

#[test]
fn activity_bar_switches_between_git_refs_and_file_tree_and_collapses_on_reclick() {
    with_test_context(
        "activity_bar_switches_between_git_refs_and_file_tree_and_collapses_on_reclick",
        run_activity_bar_switches_panels_and_collapses_on_reclick,
    );
}

fn run_sidebar_drag_collapses_to_the_rail(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_drag_collapses_to_the_rail() {
    with_test_context(
        "sidebar_drag_collapses_to_the_rail",
        run_sidebar_drag_collapses_to_the_rail,
    );
}

fn run_sidebar_drag_expands_from_the_rail(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_drag_expands_from_the_rail() {
    with_test_context(
        "sidebar_drag_expands_from_the_rail",
        run_sidebar_drag_expands_from_the_rail,
    );
}

fn run_sidebar_rail_appears_while_dragging(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_rail_appears_while_dragging() {
    with_test_context(
        "sidebar_rail_appears_while_dragging",
        run_sidebar_rail_appears_while_dragging,
    );
}

fn run_sidebar_intermediate_drag_stays_expanded(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_intermediate_drag_stays_expanded() {
    with_test_context(
        "sidebar_intermediate_drag_stays_expanded",
        run_sidebar_intermediate_drag_stays_expanded,
    );
}

fn run_sidebar_groups_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_shows_tags_stashes_remote_and_local_groups() {
    with_test_context(
        "sidebar_shows_tags_stashes_remote_and_local_groups",
        run_sidebar_groups_through_the_ui,
    );
}

fn run_sidebar_right_click_opens_the_menu_on_the_first_press(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_right_click_opens_the_menu_on_the_first_press() {
    with_test_context(
        "sidebar_right_click_opens_the_menu_on_the_first_press",
        run_sidebar_right_click_opens_the_menu_on_the_first_press,
    );
}

fn run_sidebar_context_menu_closes_and_reopens(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_context_menu_closes_and_reopens() {
    with_test_context(
        "sidebar_context_menu_closes_and_reopens",
        run_sidebar_context_menu_closes_and_reopens,
    );
}

fn run_sidebar_context_menu_action_reuses_the_active_app_borrow(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_context_menu_action_reuses_the_active_app_borrow() {
    with_test_context(
        "sidebar_context_menu_action_reuses_the_active_app_borrow",
        run_sidebar_context_menu_action_reuses_the_active_app_borrow,
    );
}

fn run_sidebar_menu_button_opens_the_context_menu(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_menu_button_keeps_the_menu_focused() {
    with_test_context(
        "sidebar_menu_button_keeps_the_menu_focused",
        run_sidebar_menu_button_keeps_the_menu_focused,
    );
}

fn run_sidebar_menu_button_keeps_the_menu_focused(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_right_click_on_the_row_menu_button_opens_the_menu() {
    with_test_context(
        "sidebar_right_click_on_the_row_menu_button_opens_the_menu",
        run_sidebar_right_click_on_the_row_menu_button_opens_the_menu,
    );
}

fn run_sidebar_right_click_on_the_row_menu_button_opens_the_menu(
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

#[test]
fn sidebar_right_click_switches_rows_while_a_menu_is_open() {
    with_test_context(
        "sidebar_right_click_switches_rows_while_a_menu_is_open",
        run_sidebar_right_click_switches_rows_while_a_menu_is_open,
    );
}

fn run_sidebar_right_click_switches_rows_while_a_menu_is_open(cx: &mut gpui_kit::TestAppContext) {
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

#[test]
fn sidebar_branch_row_opens_the_commit_menu() {
    with_test_context(
        "sidebar_branch_row_opens_the_commit_menu",
        run_sidebar_branch_row_opens_the_commit_menu,
    );
}

fn run_sidebar_branch_row_opens_the_commit_menu(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let tip = repo.history.head.expect("test repository has HEAD");
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

    right_click_element(cx, sidebar_entry(tab_id, "Remote", "origin/main"));
    assert!(
        menu_has_label(cx, &crate::t!("commit_menu.create_branch")),
        "a remote branch row shows the commit menu"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    let _ = tip;
    right_click_element(cx, sidebar_entry(tab_id, "Local", "main"));

    for label in [
        crate::t!("commit_menu.pull").to_string(),
        crate::t!("commit_menu.create_branch").to_string(),
        crate::t!("commit_menu.submenu_rewrite").to_string(),
        crate::t!("commit_menu.submenu_compare_review").to_string(),
        crate::t!("commit_menu.submenu_copy_patch").to_string(),
        crate::t!("commit_menu.submenu_tag").to_string(),
        crate::t!("commit_menu.rename_named", name = "main").to_string(),
    ] {
        assert!(
            menu_has_label(cx, &label),
            "a local branch row shows the unified branch + commit menu: {label}"
        );
    }
    hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
    assert!(menu_has_label(
        cx,
        crate::t!("commit_menu.cherry_pick").as_ref()
    ));
    hover_label(cx, crate::t!("commit_menu.submenu_copy_patch").as_ref());
    assert!(menu_has_label(
        cx,
        crate::t!("commit_menu.copy_branch").as_ref()
    ));
    hover_label(cx, crate::t!("commit_menu.submenu_tag").as_ref());
    assert!(menu_has_label(
        cx,
        crate::t!("commit_menu.create_tag").as_ref()
    ));
    hover_label(cx, crate::t!("commit_menu.submenu_compare_review").as_ref());
    assert!(menu_has_label(
        cx,
        crate::t!("review.menu.incremental").as_ref()
    ));
}

#[test]
fn sidebar_right_click_keeps_the_open_menu() {
    with_test_context(
        "sidebar_right_click_keeps_the_open_menu",
        run_sidebar_right_click_keeps_the_open_menu,
    );
}

fn run_sidebar_right_click_keeps_the_open_menu(cx: &mut gpui_kit::TestAppContext) {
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

    right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));
    assert!(menu_has_label(cx, &checkout_label), "the tag menu opens");

    right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));
    assert!(
        menu_has_label(cx, &checkout_label),
        "right clicking an open row keeps its menu visible"
    );
}

#[test]
fn sidebar_menu_button_opens_the_context_menu() {
    with_test_context(
        "sidebar_menu_button_opens_the_context_menu",
        run_sidebar_menu_button_opens_the_context_menu,
    );
}

#[test]
fn sidebar_context_menu_survives_a_scroll_without_travel() {
    with_test_context(
        "sidebar_context_menu_survives_a_scroll_without_travel",
        run_sidebar_context_menu_survives_a_scroll_without_travel,
    );
}

/// A trackpad reports scroll events that carry no travel around a
/// two-finger click. Treating those as "the list moved" closed the menu the
/// same press had just opened, which read as the menu flashing and closing.
fn run_sidebar_context_menu_survives_a_scroll_without_travel(cx: &mut gpui_kit::TestAppContext) {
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
    let row = cx.update(|window, _| window.find(entry.clone()).bounds());
    let checkout_label = crate::t!("commit_menu.checkout_detached").to_string();

    right_click_element(cx, entry.clone());
    assert!(menu_has_label(cx, &checkout_label), "the tag menu opens");

    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: row.center(),
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                    gpui_kit::px(0.0),
                    gpui_kit::px(0.0),
                )),
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        menu_has_label(cx, &checkout_label),
        "a scroll with no travel keeps the open menu"
    );

    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: row.center(),
                delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -3.0)),
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        !menu_has_label(cx, &checkout_label),
        "a scroll that moves the list closes it"
    );
}

fn run_repo_file_tree_lists_searches_and_opens_preview(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let mut repo = test_repo_with_directory_history();
    // Modify notes.txt so it has an unstaged change in the worktree.
    fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\nmodified\n").unwrap();
    reload_test_repo(&mut repo);

    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    cx.update(|window, cx| window.click("activity-bar-file-tree", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("repo-file-tree-panel").is_some());

    let files = with_app(cx, |cx| {
        app.read(cx)
            .active_tab()
            .expect("tab")
            .read(cx)
            .repo_files()
            .to_vec()
    });
    assert!(
        files
            .iter()
            .any(|p| p == std::path::Path::new("src/one.rs"))
    );
    assert!(files.iter().any(|p| p == std::path::Path::new("README.md")));

    // Toggle to List view.
    cx.update(|window, cx| window.click("repo-files-view-toggle", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    // Modified file shows its VS Code-style trailing Git status badge; clean file does not.
    assert!(cx.debug_bounds("repo-file-status:notes.txt").is_some());
    assert!(cx.debug_bounds("repo-file-status:README.md").is_none());

    // Clicking a clean file opens pure read-only FilePreview (not Diff).
    let readme_id = gpui_kit::SharedString::from("file:README.md");
    assert!(element_exists(
        cx,
        gpui_kit::ElementId::Name(readme_id.clone())
    ));
    cx.update(|window, cx| window.click(gpui_kit::ElementId::Name(readme_id), cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("file-preview-view").is_some());
    assert!(cx.debug_bounds("diff-view").is_none());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("tab").read(cx);
        assert_eq!(tab.center_view(), CenterView::FilePreview);
        assert_eq!(
            tab.file_preview_path(),
            Some(std::path::Path::new("README.md"))
        );
        assert!(tab.file_preview().is_some());
    });

    // Clicking a modified file in the left file tree STILL opens pure FilePreview (not Diff).
    let notes_id = gpui_kit::SharedString::from("file:notes.txt");
    cx.update(|window, cx| window.click(gpui_kit::ElementId::Name(notes_id), cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("file-preview-view").is_some());
    assert!(cx.debug_bounds("diff-view").is_none());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("tab").read(cx);
        assert_eq!(tab.center_view(), CenterView::FilePreview);
        assert_eq!(
            tab.file_preview_path(),
            Some(std::path::Path::new("notes.txt"))
        );
    });

    // Clicking Close returns to the Graph view.
    cx.update(|window, cx| window.click("file-preview-close", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("file-preview-view").is_none());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("tab").read(cx);
        assert_eq!(tab.center_view(), CenterView::Graph);
    });
}

#[test]
fn repo_file_tree_lists_searches_toggles_and_opens_file_preview() {
    with_test_context(
        "repo_file_tree_lists_searches_toggles_and_opens_file_preview",
        run_repo_file_tree_lists_searches_and_opens_preview,
    );
}

fn run_sidebar_cache_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = search_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let sidebar_view = with_app(cx, |cx| app.read(cx).sidebar_view.clone());
    let invalidations = std::rc::Rc::new(std::cell::Cell::new(0));
    let observer_invalidations = invalidations.clone();
    let _sidebar_observer = cx.update(|_, cx| {
        cx.observe(&sidebar_view, move |_, _| {
            observer_invalidations.set(observer_invalidations.get() + 1);
        })
    });
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(320.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let graph_bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::MouseMoveEvent {
                position: graph_bounds.center(),
                pressed_button: None,
                modifiers: window.modifiers(),
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let render_count = invalidations.get();
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: graph_bounds.center(),
                delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -3.0)),
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(
        invalidations.get(),
        render_count,
        "graph scrolling should reuse the cached sidebar",
    );
    assert!(
        with_app(cx, |cx| app.read(cx).graph_ui.commit_graph_offset_y) > 0.0,
        "the native wheel event should move the graph down",
    );
    assert!(
        with_app(cx, |cx| app
            .read(cx)
            .graph_ui
            .commit_graph_scroll
            .offset()
            .y)
            < gpui_kit::px(0.0),
        "the graph should use the scroll owner's negative downward offset",
    );
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: graph_bounds.center(),
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                    gpui_kit::px(0.0),
                    gpui_kit::px(-10_000.0),
                )),
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let (row_height, commit_count) = with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = app.active_tab().expect("graph tab");
        (
            gpui_kit::px(app.graph_ui.commit_graph_row_height),
            tab.read(cx).history().expect("graph history").commits.len(),
        )
    });
    let max_offset = row_height * commit_count as f32 - graph_bounds.size.height;
    assert_eq!(
        with_app(cx, |cx| app
            .read(cx)
            .graph_ui
            .commit_graph_scroll
            .offset()
            .y),
        gpui_kit::px(-f32::from(max_offset.max(gpui_kit::px(0.0)))),
        "scrolling past the end should stop with the last row at the viewport bottom",
    );

    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let expanded_count = invalidations.get();
    assert!(expanded_count > render_count);

    let mut snapshot = repo.snapshot.clone();
    snapshot.tags.push("refreshed-tag".into());
    snapshot.refs_fingerprint += 1;
    snapshot.sidebar_fingerprint += 1;
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("sidebar tab");
        tab.update(cx, |tab, cx| {
            tab.apply_snapshot(snapshot);
            cx.notify();
        });
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let tab_id = with_app(cx, |cx| tab.read(cx).id);
    let refreshed_tag =
        gpui_kit::ElementId::Name(format!("sidebar-entry-{tab_id}-Tags-refreshed-tag").into());
    assert!(
        cx.update(|window, _| window.find(refreshed_tag).bounds())
            .size
            .height
            > gpui_kit::px(0.0),
        "a changed repository snapshot should refresh sidebar entries",
    );
}

#[test]
fn graph_scroll_reuses_sidebar_until_its_state_changes() {
    with_test_context(
        "graph_scroll_reuses_sidebar_until_its_state_changes",
        run_sidebar_cache_through_the_ui,
    );
}

#[test]
fn sidebar_rows_jump_to_their_commit_in_the_graph() {
    with_test_context(
        "sidebar_rows_jump_to_their_commit_in_the_graph",
        run_sidebar_commit_jump_through_the_ui,
    );
}

#[test]
fn sidebar_jump_keeps_the_graph_still_when_the_commit_is_visible() {
    with_test_context(
        "sidebar_jump_keeps_the_graph_still_when_the_commit_is_visible",
        run_sidebar_visible_jump_through_the_ui,
    );
}

fn run_sidebar_commit_jump_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let repo = sidebar_jump_repo();
    let stash_oid = repo.snapshot.stashes.first().expect("fixture stash").oid;
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(560.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("repository tab"));
    let tab_id = with_app(cx, |cx| tab.read(cx).id);
    let branch_oid = with_app(cx, |cx| {
        commit_oid_by_subject(tab.read(cx), "Jump commit 2")
    });
    let tag_oid = with_app(cx, |cx| {
        commit_oid_by_subject(tab.read(cx), "Jump commit 3")
    });

    assert_sidebar_commit_jump(cx, &app, tab_id, "Local", "old-line", branch_oid);

    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_sidebar_commit_jump(cx, &app, tab_id, "Tags", "v-early", tag_oid);

    cx.update(|window, cx| window.click("activity-bar-stashes", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_sidebar_commit_jump(cx, &app, tab_id, "Stashes", "stash@{0}", stash_oid);
}

/// A sidebar row whose commit is already on screen must not move the graph:
/// only the selection changes.
fn run_sidebar_visible_jump_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let repo = sidebar_jump_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(560.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("repository tab"));
    let tab_id = with_app(cx, |cx| tab.read(cx).id);
    let branch_oid = with_app(cx, |cx| {
        commit_oid_by_subject(tab.read(cx), "Jump commit 2")
    });
    let tag_oid = with_app(cx, |cx| {
        commit_oid_by_subject(tab.read(cx), "Jump commit 3")
    });

    // Scrolling to the branch first leaves its neighbouring tag row inside
    // the viewport, which is exactly the case that used to recenter.
    assert_sidebar_commit_jump(cx, &app, tab_id, "Local", "old-line", branch_oid);
    let offset_before = with_app(cx, |cx| app.read(cx).graph_ui.commit_graph_offset_y);
    assert!(offset_before > 0.0, "the first jump scrolls the graph");

    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let entry = sidebar_entry(tab_id, "Tags", "v-early");
    cx.update(|window, cx| window.click(entry, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = app.active_tab().expect("repository tab");
        assert_eq!(
            tab.read(cx).selected_commit(),
            Some(tag_oid),
            "clicking a visible tag still selects its commit"
        );
        assert_eq!(
            app.graph_ui.commit_graph_offset_y, offset_before,
            "a commit that is already on screen should not move the graph"
        );
    });
}

#[test]
fn sidebar_custom_dash_grouping_renders_and_collapses_nested_folders() {
    with_test_context(
        "sidebar_custom_dash_grouping_renders_and_collapses_nested_folders",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            let branch_name = "sprint1-dev-featWorkspaceSettings";
            cli.run(&repo.path, &["branch", branch_name])
                .expect("create nested branch fixture");
            repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
            app.update(cx, |app, cx| {
                let id = app.settings_form.settings.branch_grouping_separator.rules()[0]
                    .id
                    .clone();
                app.set_branch_grouping_rule_pattern(id, "-".into(), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            let tab_id = with_app(cx, |cx| {
                app.read(cx).active_tab().expect("active tab").read(cx).id
            });
            let root_folder = crate::state::repo_tab::SidebarFolderId::new(
                SidebarGroup::Local,
                vec!["sprint1".into()],
            );
            let dev_folder = crate::state::repo_tab::SidebarFolderId::new(
                SidebarGroup::Local,
                vec!["sprint1".into(), "dev".into()],
            );
            let root_id = sidebar_entry(tab_id, "Local", &root_folder.identity());
            let dev_id = sidebar_entry(tab_id, "Local", &dev_folder.identity());
            let leaf_id = sidebar_entry(tab_id, "Local", branch_name);

            assert!(element_exists(cx, root_id.clone()));
            assert!(element_exists(cx, dev_id.clone()));
            assert!(element_exists(cx, leaf_id.clone()));
            cx.update(|window, _| {
                let root_bounds = window.find(root_id.clone()).bounds();
                let dev_bounds = window.find(dev_id.clone()).bounds();
                let leaf_bounds = window.find(leaf_id.clone()).bounds();
                assert!(root_bounds.origin.y < dev_bounds.origin.y);
                assert!(dev_bounds.origin.y < leaf_bounds.origin.y);
            });

            cx.update(|window, cx| window.click(dev_id.clone(), cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert!(element_exists(cx, root_id));
            assert!(element_exists(cx, dev_id));
            assert!(!element_exists(cx, leaf_id));
        },
    );
}

#[test]
fn sidebar_fuzzy_search_filters_counts_expands_and_restores_groups() {
    with_test_context(
        "sidebar_fuzzy_search_filters_counts_expands_and_restores_groups",
        |cx| {
            let repo = sidebar_repo();
            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
            let tab_id = with_app(cx, |cx| tab.read(cx).id);
            let tag_entry = sidebar_entry(tab_id, "Tags", "v1.0.0");
            let feature_entry = sidebar_entry(tab_id, "Local", "feature/review");
            let main_entry = sidebar_entry(tab_id, "Local", "main");

            // Tags starts collapsed by default.
            assert!(!element_exists(cx, tag_entry.clone()));
            assert!(element_exists(cx, feature_entry.clone()));
            assert!(cx.debug_bounds("sidebar-search-control").is_some());
            assert!(cx.debug_bounds("sidebar-search-count").is_none());

            // Switch to Tags panel and search "v100" -> "v1.0.0".
            cx.update(|window, cx| window.click("activity-bar-tags", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            let search_focus = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .sidebar_search_input
                    .read(cx)
                    .focus_handle(cx)
            });
            cx.update(|window, cx| search_focus.focus(window, cx));
            cx.simulate_input("v100");
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            assert!(cx.debug_bounds("sidebar-search-count").is_some());
            assert!(element_exists(cx, tag_entry.clone()));
            assert!(!element_exists(cx, main_entry.clone()));
            assert!(!element_exists(cx, feature_entry.clone()));
            with_app(cx, |cx| {
                let tab = tab.read(cx);
                assert_eq!(tab.sidebar_search_query(SidebarGroup::Tags), "v100");
                assert_eq!(tab.sidebar_search_query(SidebarGroup::Local), "");
            });

            // Switching from Tags to Local isolates the search input and list.
            cx.update(|window, cx| window.click("activity-bar-local", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .search_inputs
                        .sidebar_search_input
                        .read(cx)
                        .value()
                        .as_ref(),
                    ""
                );
            });
            assert!(element_exists(cx, main_entry.clone()));
            assert!(element_exists(cx, feature_entry.clone()));

            // Switching to Submodules and typing does not leak into Local.
            cx.update(|window, cx| window.click("activity-bar-submodules", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            cx.update(|window, cx| search_focus.focus(window, cx));
            cx.simulate_input("sub-only");
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                let tab = tab.read(cx);
                assert_eq!(
                    tab.sidebar_search_query(SidebarGroup::Submodules),
                    "sub-only"
                );
                assert_eq!(tab.sidebar_search_query(SidebarGroup::Local), "");
                assert_eq!(tab.sidebar_search_query(SidebarGroup::Tags), "v100");
            });
            cx.update(|window, cx| window.click("activity-bar-local", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .search_inputs
                        .sidebar_search_input
                        .read(cx)
                        .value()
                        .as_ref(),
                    ""
                );
            });
            assert!(element_exists(cx, main_entry.clone()));

            // Switching back to Tags restores its previous search query.
            cx.update(|window, cx| window.click("activity-bar-tags", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .search_inputs
                        .sidebar_search_input
                        .read(cx)
                        .value()
                        .as_ref(),
                    "v100"
                );
            });

            // Unmatched query renders empty state.
            replace_search_input(cx, "zzz-no-match");
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert!(cx.debug_bounds("sidebar-search-empty").is_some());

            // Pressing Escape clears the sidebar search and restores original collapse state.
            cx.update(|window, cx| search_focus.focus(window, cx));
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert!(cx.debug_bounds("sidebar-search-count").is_none());
            assert!(cx.debug_bounds("sidebar-search-empty").is_none());
            assert!(element_exists(cx, tag_entry));
            cx.update(|window, cx| window.click("activity-bar-local", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert!(element_exists(cx, feature_entry));
            with_app(cx, |cx| {
                assert_eq!(tab.read(cx).sidebar_search_query(SidebarGroup::Tags), "");
                assert_eq!(
                    tab.read(cx).sidebar_search_query(SidebarGroup::Submodules),
                    "sub-only"
                );
                assert!(tab.read(cx).is_sidebar_group_collapsed(SidebarGroup::Tags));
            });

            // Search query is isolated per tab.
            cx.update(|window, cx| search_focus.focus(window, cx));
            cx.simulate_input("review");
            cx.run_until_parked();
            let second = cx.new(|_| RepoTab::new(2, repo.path.clone()));
            second.update(cx, |second_tab, cx| {
                second_tab.apply_snapshot(repo.snapshot.clone());
                cx.notify();
            });
            app.update(cx, |app, cx| {
                app.tab_state
                    .tabs
                    .push(AppTab::repository(2, second.clone()));
                app.tab_state.active_tab = Some(1);
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .search_inputs
                        .sidebar_search_input
                        .read(cx)
                        .value()
                        .as_ref(),
                    ""
                );
            });
            cx.update(|window, cx| window.click(("repo-tab", 1_u64), cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .search_inputs
                        .sidebar_search_input
                        .read(cx)
                        .value()
                        .as_ref(),
                    "review"
                );
            });
        },
    );
}

#[test]
fn sidebar_remote_header_add_remote_dialog_and_validation() {
    with_test_context("sidebar_remote_header_add_remote", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo_with_parent();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        let tab_id = with_app(cx, |cx| tab.read(cx).id);

        // Local and Remote are both visible in the unified Branches panel.
        // Right-clicking the Remote header opens the popup menu with "Add remote…".
        let remote_header_bounds = cx
            .debug_bounds("sidebar-header-remote")
            .expect("remote header laid out");
        cx.simulate_mouse_down(
            remote_header_bounds.center(),
            gpui_kit::MouseButton::Right,
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            remote_header_bounds.center(),
            gpui_kit::MouseButton::Right,
            gpui_kit::Modifiers::default(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.update(|window, _| window.try_find("popup-menu").is_some()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.update(|window, _| window.try_find("popup-menu").is_none()));

        // Hovering the Remote header exposes the `+` button without toggling collapse.
        let header_bounds = cx
            .debug_bounds("sidebar-header-remote")
            .expect("remote header laid out");
        cx.simulate_mouse_move(header_bounds.center(), None, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let add_bounds = cx
            .debug_bounds("sidebar-remote-add")
            .expect("remote header + button laid out");
        cx.simulate_click(add_bounds.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // Submitting without a Fetch URL keeps the dialog open and shows validation inline.
        click_label(cx, crate::t!("remote_dialog.add_submit").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("remote-dialog-error").is_some());

        clear_and_type_into(
            cx,
            "remote-fetch-url-input",
            "https://example.invalid/org/repo.git",
        );
        clear_and_type_into(
            cx,
            "remote-push-url-input",
            "git@example.invalid:org/repo.git",
        );
        click_label(cx, crate::t!("remote_dialog.add_submit").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(!tab.is_sidebar_group_collapsed(SidebarGroup::Remote));
            let snapshot = tab.snapshot.as_ref().expect("snapshot reloaded");
            assert_eq!(snapshot.remotes.len(), 1);
            assert_eq!(snapshot.remotes[0].name, "origin");
            assert_eq!(
                snapshot.remotes[0].fetch_url,
                "https://example.invalid/org/repo.git"
            );
            assert_eq!(
                snapshot.remotes[0].push_url.as_deref(),
                Some("git@example.invalid:org/repo.git")
            );
        });
        assert!(element_exists(
            cx,
            sidebar_entry(tab_id, "Remote", "remote-host:origin")
        ));
    });
}

#[test]
fn sidebar_remote_host_menu_edit_copy_visibility_and_remove() {
    with_test_context("sidebar_remote_host_menu", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_remote();
        let cli = GitCli::default();
        cli.run(
            &repo.path,
            &[
                "remote",
                "set-url",
                "origin",
                "git@github.com:example/origin-repo.git",
            ],
        )
        .expect("set https-convertible origin url");
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        let tab_id = with_app(cx, |cx| tab.read(cx).id);

        // Local and Remote are both visible in the unified Branches panel.

        let origin_entry = sidebar_entry(tab_id, "Remote", "folder:Remote:6:origin");
        assert!(element_exists(cx, origin_entry.clone()));
        right_click_element(cx, origin_entry.clone());

        for expected in [
            crate::t!("sidebar_menu.fetch_remote", name = "origin").to_string(),
            crate::t!("sidebar_menu.edit_remote", name = "origin").to_string(),
            crate::t!("sidebar_menu.remove_remote", name = "origin").to_string(),
            crate::t!("sidebar_menu.hide").to_string(),
            crate::t!("sidebar_menu.solo").to_string(),
            crate::t!("sidebar_menu.copy_remote_link", name = "origin").to_string(),
        ] {
            assert!(menu_has_label(cx, &expected), "missing item {expected}");
        }

        // Copy link copies normalized web URL.
        click_label(
            cx,
            crate::t!("sidebar_menu.copy_remote_link", name = "origin").as_ref(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some("https://github.com/example/origin-repo".to_owned())
        );

        // Solo origin displays banner, then exiting clears it.
        right_click_element(cx, origin_entry.clone());
        click_label(cx, crate::t!("sidebar_menu.solo").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("graph-solo-banner").is_some());
        with_app(cx, |cx| {
            assert_eq!(
                tab.read(cx).history_visibility().solo,
                vec![githunk_git_core::VisibilityTarget::Remote("origin".into())]
            );
        });
        cx.update(|window, cx| window.click("graph-solo-exit", cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            assert!(tab.read(cx).history_visibility().is_empty());
        });

        // Hide origin hides remote commits cleanly.
        right_click_element(cx, origin_entry.clone());
        click_label(cx, crate::t!("sidebar_menu.hide").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            assert_eq!(
                tab.read(cx).history_visibility().hidden,
                vec![githunk_git_core::VisibilityTarget::Remote("origin".into())]
            );
        });
        cx.update(|window, cx| window.click("graph-solo-exit", cx));
        cx.run_until_parked();

        // Edit renames origin -> upstream and updates its fetch URL.
        right_click_element(cx, origin_entry);
        click_label(
            cx,
            crate::t!("sidebar_menu.edit_remote", name = "origin").as_ref(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        clear_and_type_into(cx, "remote-name-input", "upstream");
        clear_and_type_into(
            cx,
            "remote-fetch-url-input",
            "https://gitlab.com/example/upstream-repo.git",
        );
        click_label(cx, crate::t!("remote_dialog.save_submit").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            let snapshot = tab.read(cx).snapshot.as_ref().unwrap();
            assert_eq!(snapshot.remotes.len(), 1);
            assert_eq!(snapshot.remotes[0].name, "upstream");
            assert_eq!(
                snapshot.remotes[0].fetch_url,
                "https://gitlab.com/example/upstream-repo.git"
            );
        });

        // Remove asks for confirmation before deleting the remote.
        let upstream_entry = sidebar_entry(tab_id, "Remote", "folder:Remote:8:upstream");
        right_click_element(cx, upstream_entry);
        click_label(
            cx,
            crate::t!("sidebar_menu.remove_remote", name = "upstream").as_ref(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            assert_eq!(tab.read(cx).snapshot.as_ref().unwrap().remotes.len(), 1);
        });
        click_label(cx, crate::t!("sidebar_menu.remove_remote_confirm").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            assert!(tab.read(cx).snapshot.as_ref().unwrap().remotes.is_empty());
        });
    });
}

fn run_sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss(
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

    let main_entry = sidebar_entry(tab_id, "Local", "main");
    let bounds = cx.update(|window, _| window.find(main_entry.clone()).bounds());
    cx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        cx.debug_bounds("focus-ring").is_none(),
        "left-clicking a sidebar branch row must not paint a focus ring"
    );

    let feature_entry = sidebar_entry(tab_id, "Local", "feature/review");
    right_click_element(cx, feature_entry);
    assert!(cx.update(|window, _| window.try_find("popup-menu").is_some()));

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.update(|window, _| window.try_find("popup-menu").is_none()));
    assert!(
        cx.debug_bounds("focus-ring").is_none(),
        "dismissing a sidebar context menu must not leave a focus ring on the row"
    );
}

#[test]
fn sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss() {
    with_test_context(
        "sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss",
        run_sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss,
    );
}

fn run_graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let mut repo = sidebar_repo();
    reload_test_repo(&mut repo);
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let tab_id = with_app(cx, |cx| tab.read(cx).id);

    cx.update(|window, cx| window.click("activity-bar-stashes", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    let stash_entry = sidebar_entry(tab_id, "Stashes", "stash@{0}");
    let stash_row_bounds = cx.update(|window, _| window.find(stash_entry.clone()).bounds());
    assert!(stash_row_bounds.size.width > gpui_kit::px(0.));

    right_click_element(cx, stash_entry);
    let apply_label = crate::t!("sidebar_menu.apply_stash", reference = "stash@{0}").to_string();
    let pop_label = crate::t!("sidebar_menu.pop_stash", reference = "stash@{0}").to_string();
    let drop_label = crate::t!("sidebar_menu.drop_stash").to_string();
    for expected in [&apply_label, &pop_label, &drop_label] {
        assert!(
            menu_has_label(cx, expected),
            "sidebar menu missing {expected}"
        );
    }
    assert!(
        !menu_has_label(cx, "stash@{0}"),
        "sidebar stash menu must not render a top title header"
    );

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    let stash_row = with_app(cx, |cx| {
        tab.read(cx)
            .history()
            .expect("history loaded")
            .commits
            .iter()
            .position(|commit| {
                commit
                    .refs
                    .iter()
                    .any(|reference| reference == "refs/stash")
            })
            .expect("stash commit in graph")
    });
    right_click_graph_row(cx, stash_row);
    for expected in [&apply_label, &pop_label, &drop_label] {
        assert!(
            menu_has_label(cx, expected),
            "graph stash menu missing {expected}"
        );
    }
}

#[test]
fn graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title() {
    with_test_context(
        "graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title",
        run_graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title,
    );
}

fn run_remote_and_graph_double_click_checkout_and_status_dismiss(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let mut repo = test_repo_with_remote();
    let cli = GitCli::default();
    cli.run(&repo.path, &["switch", "main"]).unwrap();
    let base_oid = repo.history.commits[1].oid;
    let base_hex = githunk_git_core::oid_hex(&base_oid);
    cli.run(
        &repo.path,
        &[
            "update-ref",
            "refs/remotes/origin/sprint2-dev-fixDialogTooltip",
            &base_hex,
        ],
    )
    .unwrap();
    reload_test_repo(&mut repo);

    let (app, cx) = mount_repo_with_root(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let tab_id = with_app(cx, |cx| tab.read(cx).id);

    // Local and Remote are both visible in the unified Branches panel.

    let remote_entry = sidebar_entry(tab_id, "Remote", "origin/sprint2-dev-fixDialogTooltip");
    double_click_element(cx, remote_entry);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(
            tab.error.is_none(),
            "sidebar remote checkout should succeed without error: {:?}",
            tab.error
        );
        assert_eq!(
            tab.snapshot.as_ref().map(|s| s.branch.as_str()),
            Some("sprint2-dev-fixDialogTooltip")
        );
    });

    let main_row = with_app(cx, |cx| {
        tab.read(cx)
            .history()
            .unwrap()
            .commits
            .iter()
            .position(|commit| {
                commit
                    .refs
                    .iter()
                    .any(|r| r == "main" || r == "HEAD -> main" || r == "refs/heads/main")
            })
            .expect("main commit in graph")
    });
    let visual_row = main_row + active_graph_wip_offset(cx);
    let bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport laid out");
    let row_height = f32::from(rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
    let ref_pill_pos = bounds.origin
        + gpui_kit::point(
            gpui_kit::px(36.0),
            gpui_kit::px(row_height * (visual_row as f32 + 0.5)),
        );
    double_click_at(cx, ref_pill_pos);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(
            tab.error.is_none(),
            "graph double-click checkout should succeed without error: {:?}",
            tab.error
        );
        assert_eq!(
            tab.snapshot.as_ref().map(|s| s.branch.as_str()),
            Some("main")
        );
    });

    tab.update(cx, |tab, cx| {
        tab.notice = Some("Saved".into());
        tab.busy = Some("Working".into());
        tab.error = Some("fatal: simulated git error".into());
        cx.notify();
    });
    app.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("status-bar-status-message").is_none());
    assert!(cx.debug_bounds("status-bar-dismiss-status").is_none());
}

#[test]
fn remote_and_graph_double_click_checkout_and_status_dismiss() {
    with_test_context(
        "remote_and_graph_double_click_checkout_and_status_dismiss",
        run_remote_and_graph_double_click_checkout_and_status_dismiss,
    );
}

fn run_double_clicking_diverged_remote_branch_prompts_and_resets_local(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let mut repo = test_repo_with_remote();
    let cli = GitCli::default();
    let remote_oid = repo.history.head.expect("HEAD exists");
    // Advance local `main` ahead of `origin/main` so local and remote diverge.
    fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\nlocal-only\n").unwrap();
    cli.run(&repo.path, &["add", "notes.txt"]).unwrap();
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
            "Local ahead commit",
        ],
        None,
    )
    .unwrap();
    reload_test_repo(&mut repo);
    assert_ne!(repo.history.head, Some(remote_oid));

    let (app, cx) = mount_repo_with_root(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let tab_id = with_app(cx, |cx| tab.read(cx).id);

    // Local and Remote are both visible in the unified Branches panel.

    // Double-clicking origin/main while local main is at a different commit opens GitKraken's
    // "Local branch already exists" dialog with "Reset Local to Here".
    let remote_entry = sidebar_entry(tab_id, "Remote", "origin/main");
    double_click_element(cx, remote_entry);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        cx.debug_bounds("remote-checkout-diverged-dialog").is_some(),
        "diverged remote branch double-click should prompt like GitKraken"
    );
    assert!(
        cx.debug_bounds("remote-checkout-switch-local").is_none(),
        "already on local main, so Switch to Local button is omitted"
    );

    // Clicking "Reset Local to Here" resets local `main` to `origin/main`.
    click_label(cx, crate::t!("remote_checkout.reset_local").as_ref());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(tab.error.is_none(), "reset failed: {:?}", tab.error);
        let snapshot = tab.snapshot.as_ref().expect("snapshot reloaded");
        assert_eq!(snapshot.branch, "main");
        assert_eq!(snapshot.head, Some(remote_oid));
    });
}

#[test]
fn double_clicking_diverged_remote_branch_prompts_and_resets_local_like_gitkraken() {
    with_test_context(
        "double_clicking_diverged_remote_branch_prompts_and_resets_local_like_gitkraken",
        run_double_clicking_diverged_remote_branch_prompts_and_resets_local,
    );
}

fn run_double_clicking_behind_remote_branch_with_clean_worktree_fast_forwards_without_prompt(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let mut repo = test_repo_with_remote();
    let cli = GitCli::default();
    let parent_oid = repo.history.commits[1].oid;
    let parent_hex = githunk_git_core::oid_hex(&parent_oid);
    let remote_oid = repo.history.head.expect("HEAD exists");
    cli.run(&repo.path, &["reset", "--hard", &parent_hex])
        .unwrap();
    reload_test_repo(&mut repo);
    assert_eq!(repo.history.head, Some(parent_oid));
    assert!(repo.snapshot.changes.is_empty());

    let (app, cx) = mount_repo_with_root(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let tab_id = with_app(cx, |cx| tab.read(cx).id);

    let remote_entry = sidebar_entry(tab_id, "Remote", "origin/main");
    double_click_element(cx, remote_entry);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(
        cx.debug_bounds("remote-checkout-diverged-dialog").is_none(),
        "clean fast-forwardable local branch should not show the diverged prompt"
    );
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(tab.error.is_none(), "fast-forward failed: {:?}", tab.error);
        let snapshot = tab.snapshot.as_ref().expect("snapshot reloaded");
        assert_eq!(snapshot.branch, "main");
        assert_eq!(snapshot.head, Some(remote_oid));
    });
}

#[test]
fn double_clicking_behind_remote_branch_with_clean_worktree_fast_forwards_without_prompt() {
    with_test_context(
        "double_clicking_behind_remote_branch_with_clean_worktree_fast_forwards_without_prompt",
        run_double_clicking_behind_remote_branch_with_clean_worktree_fast_forwards_without_prompt,
    );
}

#[test]
fn sync_search_inputs_do_not_drop_pending_debounced_typing() {
    with_test_context(
        "sync_search_inputs_do_not_drop_pending_debounced_typing",
        |cx| {
            let repo = sidebar_repo();
            let (app, cx) = mount_repo(cx, &repo);
            cx.run_until_parked();

            // Simulate a render cycle where the user has typed into the search boxes while
            // the debounced query has not yet been committed to RepoTab.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.sync_commit_search_input(window, cx);
                    app.sync_sidebar_search_input(window, cx);
                    app.search_inputs
                        .commit_search_input
                        .update(cx, |input, cx| {
                            input.set_value("pending-commit".to_owned(), window, cx);
                        });
                    app.search_inputs
                        .sidebar_search_input
                        .update(cx, |input, cx| {
                            input.set_value("pending-branch".to_owned(), window, cx);
                        });
                    // Reset RepoTab queries to simulate debounce still in flight before applying.
                    if let Some(tab) = app.active_tab() {
                        tab.update(cx, |tab, _| {
                            tab.set_commit_search_query(String::new());
                            tab.set_sidebar_search_query(SidebarGroup::Local, String::new());
                        });
                    }
                    app.search_inputs.commit_search_last_synced_query.clear();
                    app.search_inputs.sidebar_search_last_synced_query.clear();

                    // Re-running sync on subsequent renders must preserve the user's in-flight input.
                    app.sync_commit_search_input(window, cx);
                    app.sync_sidebar_search_input(window, cx);
                    assert_eq!(
                        app.search_inputs
                            .commit_search_input
                            .read(cx)
                            .value()
                            .as_ref(),
                        "pending-commit"
                    );
                    assert_eq!(
                        app.search_inputs
                            .sidebar_search_input
                            .read(cx)
                            .value()
                            .as_ref(),
                        "pending-branch"
                    );
                });
            });
        },
    );
}

#[test]
fn search_queries_apply_before_scope_sync_and_enter_flushes_pending_commit_search() {
    with_test_context(
        "search_queries_apply_before_scope_sync_and_enter_flushes_pending_commit_search",
        |cx| {
            let repo = sidebar_repo();
            let (app, cx) = mount_repo(cx, &repo);
            cx.run_until_parked();

            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.search_inputs.commit_search_input_scope = None;
                    app.search_inputs.sidebar_search_input_scope = None;

                    app.set_commit_search_query("initial".to_owned(), cx);
                    app.set_sidebar_search_query("main".to_owned(), cx);

                    let tab = app.active_tab().expect("active tab");
                    assert_eq!(tab.read(cx).commit_search_query(), "initial");
                    assert_eq!(
                        tab.read(cx).sidebar_search_query(SidebarGroup::Local),
                        "main"
                    );

                    app.search_inputs
                        .commit_search_input
                        .update(cx, |input, cx| {
                            input.set_value("second".to_owned(), window, cx);
                        });
                    tab.update(cx, |tab, _| {
                        tab.set_commit_search_query("initial".to_owned());
                    });

                    app.step_commit_search(true, cx);
                    assert_eq!(tab.read(cx).commit_search_query(), "second");
                });
            });
        },
    );
}

#[test]
fn ctrl_click_sidebar_branch_compares_and_expands_collapsed_inspector() {
    with_test_context(
        "ctrl_click_sidebar_branch_compares_and_expands_collapsed_inspector",
        |cx| {
            let mut repo = test_repo_with_parent();
            let cli = GitCli::default();
            let parent_oid = repo.history.commits[1].oid;
            let head_oid = repo.history.commits[0].oid;
            let parent_hex = githunk_git_core::oid_hex(&parent_oid);
            cli.run(&repo.path, &["branch", "feature/compare", &parent_hex])
                .expect("create feature branch on parent commit");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.set_inspector_collapsed(true, window, cx));
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| assert!(app.read(cx).inspector_collapsed));
            assert!(cx.debug_bounds("workspace-inspector").is_none());

            let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
            let main_bounds =
                cx.update(|window, _| window.find(sidebar_entry(tab_id, "Local", "main")).bounds());
            cx.simulate_click(main_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();

            let feature_bounds = cx.update(|window, _| {
                window
                    .find(sidebar_entry(tab_id, "Local", "feature/compare"))
                    .bounds()
            });
            cx.simulate_click(feature_bounds.center(), gpui_kit::Modifiers::control());
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            with_app(cx, |cx| {
                assert!(!app.read(cx).inspector_collapsed);
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert_eq!(tab.selected_commits(), &[head_oid, parent_oid]);
                assert_eq!(
                    tab.comparison_pair(),
                    Some(githunk_git_core::CommitPair::new(parent_oid, head_oid))
                );
            });
            assert!(cx.debug_bounds("workspace-inspector").is_some());
        },
    );
}
