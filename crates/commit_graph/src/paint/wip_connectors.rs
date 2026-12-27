use super::*;

pub(crate) fn blend_head_tint(
    background: gpui_kit::Hsla,
    is_head: bool,
    highlight: Option<CommitHighlight>,
    is_search_match: bool,
    has_active_selection: bool,
    tint: gpui_kit::Hsla,
) -> gpui_kit::Hsla {
    if is_head && highlight.is_none() && !is_search_match && !has_active_selection {
        background.blend(tint)
    } else {
        background
    }
}

pub(crate) fn history_row_background(
    index: usize,
    highlight: Option<CommitHighlight>,
    is_search_match: bool,
    hovered: bool,
    colors: ThemeColor,
) -> gpui_kit::Hsla {
    if is_search_match {
        colors.list_active
    } else if highlight == Some(CommitHighlight::Base) {
        colors.info.opacity(0.16)
    } else if highlight == Some(CommitHighlight::Target) {
        colors.success.opacity(0.16)
    } else if highlight == Some(CommitHighlight::Selected) {
        colors.accent
    } else if hovered {
        colors.list_hover.opacity(0.45)
    } else if index % 2 == 1 {
        colors.list_even.opacity(0.35)
    } else {
        colors.background
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_phase_aligned_dashed_vertical(
    window: &mut gpui_kit::Window,
    bounds: Bounds<gpui_kit::Pixels>,
    x: gpui_kit::Pixels,
    base_top: gpui_kit::Pixels,
    target_bottom: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    graph_metrics: GraphMetrics,
) {
    let period = f32::from(graph_metrics.dash) * 2.0;
    let skip_periods = ((f32::from(bounds.top() - graph_metrics.dash - base_top)) / period)
        .floor()
        .max(0.0);
    let span_top = base_top + px(skip_periods * period);
    let span_bottom = target_bottom.min(bounds.bottom() + graph_metrics.line_width);
    if span_bottom > span_top {
        paint_dashed_vertical_line(
            window,
            x,
            span_top,
            span_bottom,
            color,
            graph_metrics.line_width,
            graph_metrics.dash,
        );
    }
}

pub(crate) struct WipConnectorLayout {
    pub(crate) bounds: Bounds<gpui_kit::Pixels>,
    pub(crate) offset_y: gpui_kit::Pixels,
    pub(crate) row_height: gpui_kit::Pixels,
    pub(crate) wip_offset: usize,
    pub(crate) graph_metrics: GraphMetrics,
    pub(crate) scale_factor: f32,
    pub(crate) vis_left: gpui_kit::Pixels,
    pub(crate) vis_right: gpui_kit::Pixels,
}

pub(crate) fn paint_wip_connector_line(
    window: &mut gpui_kit::Window,
    layout: &WipConnectorLayout,
    wip: WipRowState,
    wip_x: gpui_kit::Pixels,
    head_x: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
) {
    let WipConnectorLayout {
        bounds,
        offset_y,
        row_height,
        wip_offset,
        graph_metrics,
        scale_factor,
        vis_left,
        vis_right,
    } = *layout;
    let wip_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
    let (_, wip_center_y, _) = graph_row_geometry(wip_bounds, graph_metrics, scale_factor);
    let Some(head_commit_index) = wip.head_commit_index else {
        paint_phase_aligned_dashed_vertical(
            window,
            bounds,
            wip_x,
            wip_center_y + graph_metrics.node_radius,
            bounds.bottom() + graph_metrics.line_width,
            color,
            graph_metrics,
        );
        return;
    };
    let head_bounds =
        history_row_bounds(bounds, head_commit_index + wip_offset, row_height, offset_y);
    let (head_top_y, head_center_y, _) =
        graph_row_geometry(head_bounds, graph_metrics, scale_factor);
    if (f32::from(wip_x) - f32::from(head_x)).abs() <= 0.5 {
        paint_phase_aligned_dashed_vertical(
            window,
            bounds,
            wip_x,
            wip_center_y + graph_metrics.node_radius,
            head_center_y,
            color,
            graph_metrics,
        );
        return;
    }
    if wip_x >= vis_left - px(1.0) && wip_x <= vis_right + px(1.0) {
        paint_phase_aligned_dashed_vertical(
            window,
            bounds,
            wip_x,
            wip_center_y + graph_metrics.node_radius,
            head_top_y,
            color,
            graph_metrics,
        );
    }
    let from = point(wip_x, head_top_y);
    let to = point(head_x, head_center_y);
    match plan_bend_draw(from, to, graph_metrics, true, vis_left, vis_right) {
        BendDraw::Skip => {}
        BendDraw::HorizontalBridge { left, right, y } => {
            paint_dashed_horizontal_line(
                window,
                left,
                right,
                y,
                color,
                graph_metrics.line_width,
                graph_metrics.dash,
            );
        }
        BendDraw::ClippedPath { from, bend, to } => {
            let mut path = gpui_kit::PathBuilder::stroke(graph_metrics.line_width);
            push_dashed_bend(&mut path, from, bend, to, graph_metrics.dash);
            if let Ok(built) = path.build() {
                window.paint_path(built, color);
            }
        }
    }
}

/// Draws the GitKraken-style dashed merge connector from the incoming
/// `MERGE_HEAD` commit up into the WIP/Merge node so both parents visibly
/// converge into the pending merge.
pub(crate) fn paint_wip_merge_parent_connector(
    window: &mut gpui_kit::Window,
    layout: &WipConnectorLayout,
    wip_x: gpui_kit::Pixels,
    merge_x: gpui_kit::Pixels,
    merge_parent: MergeParentState,
    color: gpui_kit::Hsla,
) {
    let WipConnectorLayout {
        bounds,
        offset_y,
        row_height,
        wip_offset,
        graph_metrics,
        scale_factor,
        vis_left,
        vis_right,
    } = *layout;
    let wip_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
    let (_, wip_center_y, wip_bottom_y) =
        graph_row_geometry(wip_bounds, graph_metrics, scale_factor);
    let merge_bounds = history_row_bounds(
        bounds,
        merge_parent.commit_index + wip_offset,
        row_height,
        offset_y,
    );
    let (_, merge_center_y, _) = graph_row_geometry(merge_bounds, graph_metrics, scale_factor);

    if (f32::from(merge_x) - f32::from(wip_x)).abs() <= 0.5 {
        paint_phase_aligned_dashed_vertical(
            window,
            bounds,
            merge_x,
            wip_center_y + graph_metrics.node_radius,
            merge_center_y,
            color,
            graph_metrics,
        );
        return;
    }

    // Dashed curve out of the WIP node into the MERGE_HEAD lane.
    let from = point(wip_x, wip_center_y);
    let to = point(merge_x, wip_bottom_y);
    match plan_bend_draw(from, to, graph_metrics, false, vis_left, vis_right) {
        BendDraw::Skip => {}
        BendDraw::HorizontalBridge { left, right, y } => {
            paint_dashed_horizontal_line(
                window,
                left,
                right,
                y,
                color,
                graph_metrics.line_width,
                graph_metrics.dash,
            );
        }
        BendDraw::ClippedPath { from, bend, to } => {
            let mut path = gpui_kit::PathBuilder::stroke(graph_metrics.line_width);
            push_dashed_bend(&mut path, from, bend, to, graph_metrics.dash);
            if let Ok(built) = path.build() {
                window.paint_path(built, color);
            }
        }
    }

    // Dashed vertical segment from below the WIP row down to the MERGE_HEAD commit.
    if merge_x >= vis_left - px(1.0) && merge_x <= vis_right + px(1.0) {
        paint_phase_aligned_dashed_vertical(
            window,
            bounds,
            merge_x,
            wip_bottom_y,
            merge_center_y - graph_metrics.node_radius,
            color,
            graph_metrics,
        );
    }
}
