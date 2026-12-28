#[test]
fn bottom_spacer_matches_code_view_padding_y() {
    use gpui_kit::px;
    assert_eq!(
        super::super::compute_bottom_spacer_height(px(600.0), px(20.0)),
        githunk_diff::CODE_VIEW_PADDING_Y
    );
    assert_eq!(
        super::super::compute_bottom_spacer_height(px(16.0), px(20.0)),
        githunk_diff::CODE_VIEW_PADDING_Y
    );
    assert_eq!(
        super::super::compute_bottom_spacer_rows(px(600.0), px(20.0)),
        0
    );
    assert_eq!(
        super::super::compute_bottom_spacer_rows(px(615.0), px(20.0)),
        0
    );
    assert_eq!(
        super::super::compute_bottom_spacer_rows(px(20.0), px(20.0)),
        0
    );
    assert_eq!(
        super::super::compute_bottom_spacer_rows(px(10.0), px(20.0)),
        0
    );
}

#[test]
fn overview_marker_fractions_account_for_bottom_spacer_rows() {
    let (top_without_spacer, height_without_spacer) =
        super::super::compute_overview_marker_fractions(29, 30, 30, 0.0);
    let (top_with_spacer, height_with_spacer) =
        super::super::compute_overview_marker_fractions(29, 30, 30, 29.0);

    assert!((top_without_spacer - (29.0 / 30.0)).abs() < 1e-5);
    assert!((height_without_spacer - (1.0 / 30.0)).abs() < 1e-5);

    assert!((top_with_spacer - (29.0 / 59.0)).abs() < 1e-5);
    assert!((height_with_spacer - (1.0 / 59.0)).abs() < 1e-5);
    assert!(top_with_spacer < top_without_spacer);

    assert_eq!(
        super::super::compute_overview_marker_fractions(0, 1, 0, 0.0),
        (0.0, 0.0)
    );
    let (top_neg, height_neg) = super::super::compute_overview_marker_fractions(5, 10, 20, -10.0);
    assert!((top_neg - 0.25).abs() < 1e-5);
    assert!((height_neg - 0.25).abs() < 1e-5);
}

#[test]
fn overview_marker_opacity_is_translucent() {
    let opacity = std::hint::black_box(super::super::DIFF_OVERVIEW_MARKER_OPACITY);
    assert!(
        opacity > 0.2 && opacity <= 0.5,
        "overview marker opacity should be subtly translucent, got {opacity}",
    );
}
