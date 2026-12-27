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
