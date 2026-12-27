use super::{
    StickyEdge, StickyPillPlacement, compute_sticky_workspace_pill_xs,
    compute_stuck_underline_span, compute_workspace_pill_jump_scroll_x, px, tab_bar_scroll_delta_x,
};

#[test]
fn left_stuck_underline_bridges_rail_gap_when_group_continues_right() {
    assert_eq!(
        compute_stuck_underline_span(
            StickyEdge::Left,
            0.0,
            60.0,
            Some((-100.0, 320.0)),
            Some(64.0),
            None,
            true,
        ),
        (0.0, 64.0)
    );
    assert_eq!(
        compute_stuck_underline_span(
            StickyEdge::Left,
            0.0,
            60.0,
            Some((-400.0, 50.0)),
            Some(64.0),
            None,
            true,
        ),
        (0.0, 60.0)
    );
    assert_eq!(
        compute_stuck_underline_span(
            StickyEdge::Left,
            0.0,
            60.0,
            Some((-100.0, 320.0)),
            Some(128.0),
            None,
            false,
        ),
        (0.0, 60.0)
    );
}

#[test]
fn pills_within_viewport_stay_at_natural_positions() {
    let placements =
        compute_sticky_workspace_pill_xs(&[(10.0, 60.0), (200.0, 70.0)], 0.0, 500.0, 4.0);
    assert_eq!(
        placements,
        vec![
            StickyPillPlacement {
                x: 10.0,
                edge: StickyEdge::Natural,
            },
            StickyPillPlacement {
                x: 200.0,
                edge: StickyEdge::Natural,
            },
        ]
    );
}

#[test]
fn scrolled_left_and_offscreen_right_pills_stick_to_respective_edges() {
    let placements = compute_sticky_workspace_pill_xs(
        &[(-180.0, 60.0), (120.0, 50.0), (540.0, 70.0)],
        0.0,
        400.0,
        4.0,
    );
    assert_eq!(
        placements,
        vec![
            StickyPillPlacement {
                x: 0.0,
                edge: StickyEdge::Left,
            },
            StickyPillPlacement {
                x: 120.0,
                edge: StickyEdge::Natural,
            },
            StickyPillPlacement {
                x: 330.0,
                edge: StickyEdge::Right,
            },
        ]
    );
}

#[test]
fn multiple_pills_stack_in_order_on_both_left_and_right_edges() {
    let placements = compute_sticky_workspace_pill_xs(
        &[(-400.0, 50.0), (-150.0, 60.0), (520.0, 70.0), (900.0, 80.0)],
        20.0,
        420.0,
        4.0,
    );
    assert_eq!(
        placements,
        vec![
            StickyPillPlacement {
                x: 20.0,
                edge: StickyEdge::Left,
            },
            StickyPillPlacement {
                x: 74.0,
                edge: StickyEdge::Left,
            },
            StickyPillPlacement {
                x: 266.0,
                edge: StickyEdge::Right,
            },
            StickyPillPlacement {
                x: 340.0,
                edge: StickyEdge::Right,
            },
        ]
    );
}

#[test]
fn ultra_narrow_viewport_never_panics_or_overlaps() {
    let placements = compute_sticky_workspace_pill_xs(
        &[(0.0, 60.0), (200.0, 60.0), (400.0, 60.0)],
        10.0,
        100.0,
        4.0,
    );
    assert_eq!(placements.len(), 3);
    assert_eq!(placements[0].x, 10.0);
    assert_eq!(placements[1].x, 74.0);
    assert_eq!(placements[2].x, 138.0);
}

#[test]
fn jump_scroll_brings_right_and_left_stuck_workspace_pills_into_view() {
    let next_x = compute_workspace_pill_jump_scroll_x(
        &[(100.0, 80.0), (1800.0, 80.0)],
        1,
        100.0,
        500.0,
        2500.0,
        0.0,
        4.0,
    )
    .unwrap();
    assert_eq!(next_x, -1616.0);

    let back_x = compute_workspace_pill_jump_scroll_x(
        &[(-1516.0, 80.0), (184.0, 80.0)],
        0,
        100.0,
        500.0,
        2500.0,
        -1616.0,
        4.0,
    )
    .unwrap();
    assert_eq!(back_x, 0.0);
}

#[test]
fn tab_bar_scroll_delta_maps_vertical_wheel_for_pixels_and_lines() {
    let lh = px(20.0);
    assert_eq!(
        tab_bar_scroll_delta_x(
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.0), px(-48.0))),
            lh,
            true,
        ),
        Some(px(-48.0))
    );
    assert_eq!(
        tab_bar_scroll_delta_x(
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(-30.0), px(0.0))),
            lh,
            true,
        ),
        None
    );
    assert_eq!(
        tab_bar_scroll_delta_x(
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(-30.0), px(0.0))),
            lh,
            false,
        ),
        Some(px(-30.0))
    );
    assert_eq!(
        tab_bar_scroll_delta_x(
            gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -3.0)),
            lh,
            true,
        ),
        Some(px(-60.0))
    );
}

#[test]
fn titlebar_leading_inset_respects_collapse_fullscreen_option() {
    let desktop = crate::host::WindowChromeOptions::default();
    assert!(desktop.collapse_fullscreen_titlebar_inset);
    assert_eq!(
        super::effective_titlebar_leading_inset(Some(px(76.0)), desktop, true, true),
        Some(px(0.0))
    );
    assert_eq!(
        super::effective_titlebar_leading_inset(Some(px(76.0)), desktop, true, false),
        Some(px(76.0))
    );
    assert_eq!(
        super::effective_titlebar_leading_inset(Some(px(76.0)), desktop, false, true),
        Some(px(76.0))
    );

    let virtual_host = crate::host::WindowChromeOptions {
        collapse_fullscreen_titlebar_inset: false,
        ..desktop
    };
    assert_eq!(
        super::effective_titlebar_leading_inset(Some(px(76.0)), virtual_host, true, true),
        Some(px(76.0))
    );
}

#[test]
fn macos_traffic_light_position_centers_in_h10_titlebar_across_zoom_levels() {
    use gpui_kit::point;

    assert_eq!(
        super::macos_traffic_light_position(1.0),
        point(px(12.0), px(12.5))
    );
    assert_eq!(
        super::macos_traffic_light_position(0.75),
        point(px(12.0), px(7.5))
    );
    assert_eq!(
        super::macos_traffic_light_position(0.9),
        point(px(12.0), px(10.5))
    );
    assert_eq!(
        super::macos_traffic_light_position(1.25),
        point(px(12.0), px(17.5))
    );
    assert_eq!(
        super::macos_traffic_light_position(2.0),
        point(px(12.0), px(32.5))
    );
    assert_eq!(
        super::macos_traffic_light_position(f32::NAN),
        point(px(12.0), px(12.5))
    );
}

#[test]
fn tab_directional_close_labels_switch_between_horizontal_and_vertical_modes() {
    rust_i18n::set_locale("en");
    assert_eq!(
        super::menus::tab_directional_close_labels(false),
        (
            "Close to the Left".to_owned(),
            "Close to the Right".to_owned()
        )
    );
    assert_eq!(
        super::menus::tab_directional_close_labels(true),
        ("Close Above".to_owned(), "Close Below".to_owned())
    );

    rust_i18n::set_locale("zh-CN");
    assert_eq!(
        super::menus::tab_directional_close_labels(false),
        ("关闭左侧".to_owned(), "关闭右侧".to_owned())
    );
    assert_eq!(
        super::menus::tab_directional_close_labels(true),
        ("关闭上方".to_owned(), "关闭下方".to_owned())
    );
    rust_i18n::set_locale("en");
}

#[gpui_kit::test]
fn unified_non_repo_header_centers_title_and_actions_vertically(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::assets::IconName;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::{Icon, Sizable as _};
    use gpui_kit::{Context, InteractiveElement as _, IntoElement, Render, Styled as _, Window};

    struct Harness;
    impl Render for Harness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let action = Button::new("test-hub-open")
                .debug_selector(|| "test-hub-open".into())
                .small()
                .primary()
                .icon(Icon::new(IconName::FolderOpen))
                .label("Open")
                .into_any_element();
            let trailing = Button::new("test-trailing-settings")
                .debug_selector(|| "test-trailing-settings".into())
                .ghost()
                .size_8()
                .p_0()
                .icon(Icon::new(IconName::Settings))
                .into_any_element();
            super::render_unified_non_repo_header(
                super::UnifiedHeaderProps {
                    icon: Some(IconName::LayoutDashboard),
                    title: "Workbench".to_owned(),
                    subtitle: None,
                    leading_controls: Vec::new(),
                    header_actions: vec![action],
                    trailing_actions: vec![trailing],
                    titlebar_leading_inset: Some(px(76.0)),
                    window_chrome: crate::host::WindowChromeOptions::default(),
                },
                window,
                cx,
            )
        }
    }

    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Harness);
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let bar = cx.debug_bounds("app-titlebar").expect("app-titlebar drawn");
    let action = cx.debug_bounds("test-hub-open").expect("hub button drawn");
    let trailing = cx
        .debug_bounds("test-trailing-settings")
        .expect("trailing button drawn");
    assert!((f32::from(action.center().y) - f32::from(trailing.center().y)).abs() <= 1.0);
    assert!((f32::from(action.center().y) - (f32::from(bar.size.height) - 1.0) * 0.5).abs() <= 1.5);
    let right_inset = f32::from(bar.right()) - f32::from(trailing.right());
    assert!(
        (right_inset - 12.0).abs() <= 1.0,
        "expected px_3 (12px) trailing inset matching repo toolbar, got {right_inset}px"
    );
}
