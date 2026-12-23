use super::*;

fn gpui_round_half_toward_zero(value: f32) -> f32 {
    (value.abs() - 0.5).ceil().copysign(value)
}

#[test]
fn snapped_circle_bounds_stay_centered_on_lane_across_scales() {
    let metrics = GraphMetrics::new(px(30.0), px(22.0));
    assert_eq!(metrics.node_radius, px(8.5));

    for scale_factor in [1.0_f32, 1.25, 1.5, 2.0] {
        let lane_x = px(snap_physical_pixels(191.5, scale_factor));
        let center_y = px(snap_physical_pixels(45.5, scale_factor));
        let expected_cx = (f32::from(lane_x) * scale_factor).round();
        let expected_cy = (f32::from(center_y) * scale_factor).round();

        for radius in [
            metrics.node_radius,
            metrics.node_radius + px(2.5),
            metrics.node_radius + px(3.0),
        ] {
            let (bounds, _) = snapped_circle_bounds(lane_x, center_y, radius, scale_factor);
            let left = gpui_round_half_toward_zero(f32::from(bounds.left()) * scale_factor);
            let right = gpui_round_half_toward_zero(f32::from(bounds.right()) * scale_factor);
            let top = gpui_round_half_toward_zero(f32::from(bounds.top()) * scale_factor);
            let bottom = gpui_round_half_toward_zero(f32::from(bounds.bottom()) * scale_factor);

            assert_eq!(
                (left + right) / 2.0,
                expected_cx,
                "circle x center drifted at scale {scale_factor} for radius {radius:?}"
            );
            assert_eq!(
                (top + bottom) / 2.0,
                expected_cy,
                "circle y center drifted at scale {scale_factor} for radius {radius:?}"
            );
        }
    }
}

#[test]
fn centered_cap_text_origin_centers_uppercase_ink_on_node() {
    for scale_factor in [1.0_f32, 1.5, 2.0] {
        let center_x = px(100.0);
        let center_y = px(45.0);
        let ascent = px(8.0);
        let descent = px(2.5);
        let cap_height = px(7.2);
        let line_height = px(11.5);
        let origin = centered_cap_text_origin(
            center_x,
            center_y,
            px(6.4),
            ascent,
            descent,
            cap_height,
            line_height,
            scale_factor,
        );
        let padding_top = (line_height - ascent - descent) / 2.0;
        let baseline_y = origin.y + padding_top + ascent;
        let visual_center_y = baseline_y - cap_height / 2.0;
        assert!(
            (f32::from(visual_center_y) - f32::from(center_y)).abs() <= 0.5 / scale_factor + 1e-4,
            "cap center {visual_center_y:?} drifted from {center_y:?} at scale {scale_factor}"
        );
    }
}

#[test]
fn graph_metrics_scale_node_radius_with_lane_step_while_keeping_line_width_fixed() {
    let base = GraphMetrics::new(px(36.0), px(BASE_LANE_STEP));
    let zoomed_in = GraphMetrics::new(px(54.0), px(BASE_LANE_STEP * 1.5));
    let zoomed_out = GraphMetrics::new(px(27.0), px(BASE_LANE_STEP * 0.75));
    let tiny = GraphMetrics::new(px(18.0), px(BASE_LANE_STEP * 0.5));

    assert_eq!(base.node_radius, px(8.5));
    assert_eq!(zoomed_in.node_radius, px(12.75));
    assert_eq!(zoomed_out.node_radius, px(6.375));
    assert_eq!(tiny.node_radius, px(5.5));
    assert_eq!(base.line_width, px(2.0));
    assert_eq!(zoomed_in.line_width, px(2.0));
    assert_eq!(zoomed_out.line_width, px(2.0));
}
