use super::super::*;
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_graph_column(
    bounds: Bounds<gpui_kit::Pixels>,
    graph_column_left: gpui_kit::Pixels,
    graph_column_width: gpui_kit::Pixels,
    graph_viewport: Bounds<gpui_kit::Pixels>,
    lane_origin: gpui_kit::Pixels,
    lane_step: gpui_kit::Pixels,
    graph_metrics: GraphMetrics,
    commits: &Arc<githunk_core::CommitHistory>,
    layout: &Arc<GraphLayout>,
    wip_row: Option<WipRowState>,
    paint_wip_row: Option<WipRowState>,
    wip_offset: usize,
    working_tree_selected: bool,
    _hovered_wip: bool,
    first_row: usize,
    last_row: usize,
    offset_y: gpui_kit::Pixels,
    row_height: gpui_kit::Pixels,
    scale_factor: f32,
    colors: ThemeColor,
    lane_palette: &[gpui_kit::Hsla; 8],
    author_filter_active: bool,
    related_chain: &Option<Rc<RelatedCommitChain>>,
    mut curves_normal: &mut CurveBuffers,
    mut curves_dimmed: &mut CurveBuffers,
    text_cache: &mut CommitTextCache,
    visuals: &impl Fn(usize) -> RowVisuals,
    author_avatar_resolver: Option<&CommitAuthorAvatarResolver>,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let lane_x = |lane: LaneIndex| lane_origin + lane_step * f32::from(lane);
    let edge_padding = graph_metrics.node_radius + px(GRAPH_NODE_EDGE_GAP);
    let (clamp_min_x, clamp_max_x) = if graph_viewport.size.width <= edge_padding * 2.0 {
        let center_x = graph_viewport.center().x;
        (center_x, center_x)
    } else {
        (
            graph_viewport.left() + edge_padding,
            graph_viewport.right() - edge_padding,
        )
    };
    let lane_in_interior = |lane: LaneIndex| {
        let x = lane_x(lane);
        x >= clamp_min_x && x <= clamp_max_x
    };
    let clamped_lane_x = |lane: LaneIndex| lane_x(lane).clamp(clamp_min_x, clamp_max_x);
    window.with_content_mask(
        Some(graph_column_mask(
            bounds,
            graph_column_left,
            graph_column_width,
        )),
        |window| {
            let line_width = graph_metrics.line_width;
            let wip_rail_placement = wip_row.map(|wip| {
                (
                    wip,
                    clamped_graph_node_placement(
                        lane_x(wip.lane),
                        graph_viewport,
                        graph_metrics.node_radius,
                        lane_step,
                    ),
                )
            });
            let layout_has_wip_row = layout.wip_row.is_some();
            if !layout_has_wip_row {
                if let Some((wip, placement)) = wip_rail_placement
                    && placement.edge.is_none()
                    && lane_in_interior(wip.lane)
                    && lane_in_interior(wip.head_lane)
                {
                    let wip_lane_color = lane_color(wip.color, lane_palette);
                    paint_wip_connector_line(
                        window,
                        &WipConnectorLayout {
                            bounds,
                            offset_y,
                            row_height,
                            wip_offset,
                            graph_metrics,
                            scale_factor,
                            vis_left: clamp_min_x,
                            vis_right: clamp_max_x,
                        },
                        wip,
                        lane_x(wip.lane),
                        lane_x(wip.head_lane),
                        wip_lane_color,
                    );
                }
                if let Some((wip, placement)) = wip_rail_placement
                    && let Some(merge_parent) = wip.merge_parent
                {
                    let merge_color = lane_color(merge_parent.color, lane_palette);
                    paint_wip_merge_parent_connector(
                        window,
                        &WipConnectorLayout {
                            bounds,
                            offset_y,
                            row_height,
                            wip_offset,
                            graph_metrics,
                            scale_factor,
                            vis_left: clamp_min_x,
                            vis_right: clamp_max_x,
                        },
                        placement.x,
                        clamped_lane_x(merge_parent.lane),
                        merge_parent,
                        merge_color,
                    );
                }
            }
            if let Some(visible_lanes) =
                visible_lane_range(layout.lane_count, lane_origin, lane_step, graph_viewport)
            {
                let min_lane = *visible_lanes.start();
                let max_lane = *visible_lanes.end();
                let mut runs = LaneRuns::new_window(min_lane, max_lane);
                let mut out = |run: LaneRun| {
                    if run.dashed {
                        paint_dashed_vertical_line(
                            window,
                            run.x,
                            run.top,
                            run.bottom,
                            run.color,
                            line_width,
                            graph_metrics.dash,
                        );
                    } else {
                        paint_vertical_line(
                            window, run.x, run.top, run.bottom, run.color, line_width,
                        );
                    }
                };
                if paint_wip_row.is_some()
                    && let Some(wip_graph_row) = layout.wip_row.as_ref()
                {
                    let wip_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
                    let (_, wip_center, wip_bottom) =
                        graph_row_geometry(wip_bounds, graph_metrics, scale_factor);
                    for &lane in &wip_graph_row.outgoing_lanes {
                        if lane == wip_graph_row.lane && lane_in_interior(lane) {
                            runs.push(
                                &mut out,
                                0,
                                lane,
                                lane_x(lane),
                                lane_color(
                                    layout.outgoing_lane_color(wip_graph_row, lane),
                                    lane_palette,
                                ),
                                wip_center,
                                wip_bottom,
                                wip_graph_row.dashed_outgoing_lanes().contains(&lane),
                            );
                        }
                    }
                    runs.end_row(0, &mut out);
                }
                let lane_range = (min_lane as LaneIndex)..=(max_lane as LaneIndex);
                layout.for_each_visible_through_lanes_with_colors(
                    first_row..last_row,
                    lane_range,
                    |index, through_lanes| {
                        let row = &layout.rows[index];
                        let visual_row = index + wip_offset;
                        let row_bounds =
                            history_row_bounds(bounds, visual_row, row_height, offset_y);
                        let (top, center, bottom) =
                            graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                        let opacity = visuals(index).opacity;
                        let palette_color = |color: usize, lane_opacity: f32| {
                            lane_color(color, lane_palette).opacity(lane_opacity)
                        };
                        for &(lane, color) in through_lanes {
                            if lane_in_interior(lane) {
                                let lane_opacity = if let Some(chain) = related_chain.as_deref() {
                                    if chain.is_through_lane_related(index, lane) {
                                        1.0
                                    } else {
                                        CHAIN_DIMMED_OPACITY
                                    }
                                } else {
                                    opacity
                                };
                                runs.push(
                                    &mut out,
                                    visual_row,
                                    lane,
                                    lane_x(lane),
                                    palette_color(usize::from(color), lane_opacity),
                                    top,
                                    bottom,
                                    row.dashed_lanes().contains(&lane),
                                );
                            }
                        }
                        for &lane in &row.incoming_lanes {
                            if lane == row.lane && lane_in_interior(lane) {
                                let lane_opacity = if let Some(chain) = related_chain.as_deref() {
                                    if chain.is_incoming_lane_related(index, lane) {
                                        1.0
                                    } else {
                                        CHAIN_DIMMED_OPACITY
                                    }
                                } else {
                                    opacity
                                };
                                runs.push(
                                    &mut out,
                                    visual_row,
                                    lane,
                                    lane_x(lane),
                                    palette_color(
                                        layout.incoming_lane_color(row, lane),
                                        lane_opacity,
                                    ),
                                    top,
                                    center,
                                    row.dashed_incoming_lanes().contains(&lane),
                                );
                            }
                        }
                        for &lane in &row.outgoing_lanes {
                            if lane == row.lane && lane_in_interior(lane) {
                                let lane_opacity = if let Some(chain) = related_chain.as_deref() {
                                    if chain.is_outgoing_lane_related(index, lane) {
                                        1.0
                                    } else {
                                        CHAIN_DIMMED_OPACITY
                                    }
                                } else {
                                    opacity
                                };
                                runs.push(
                                    &mut out,
                                    visual_row,
                                    lane,
                                    lane_x(lane),
                                    palette_color(
                                        layout.outgoing_lane_color(row, lane),
                                        lane_opacity,
                                    ),
                                    center,
                                    bottom,
                                    row.dashed_outgoing_lanes().contains(&lane),
                                );
                            }
                        }
                        runs.end_row(visual_row, &mut out);
                    },
                );
                runs.finish(&mut out);
            }

            let vis_left = clamp_min_x;
            let vis_right = clamp_max_x;
            let mut edge_curves_normal = CurveBuffers::new(lane_palette.len());
            let mut edge_curves_dimmed = CurveBuffers::new(lane_palette.len());
            if paint_wip_row.is_some()
                && let Some(wip_graph_row) = layout.wip_row.as_ref()
            {
                let wip_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
                let (_, wip_center_y, wip_bottom_y) =
                    graph_row_geometry(wip_bounds, graph_metrics, scale_factor);
                let wip_clamped = !lane_in_interior(wip_graph_row.lane);
                let wip_from_x = clamped_lane_x(wip_graph_row.lane);
                for &lane in &wip_graph_row.outgoing_lanes {
                    if lane == wip_graph_row.lane {
                        continue;
                    }
                    let color = layout.outgoing_lane_color(wip_graph_row, lane);
                    let dashed = wip_graph_row.dashed_outgoing_lanes().contains(&lane);
                    let from = point(wip_from_x, wip_center_y);
                    let to = point(clamped_lane_x(lane), wip_bottom_y);
                    let touches_edge = wip_clamped || !lane_in_interior(lane);
                    let curves = if touches_edge {
                        &mut edge_curves_normal
                    } else {
                        &mut curves_normal
                    };
                    match plan_bend_draw(from, to, graph_metrics, false, vis_left, vis_right) {
                        BendDraw::Skip => {}
                        BendDraw::HorizontalBridge { left, right, y } => {
                            let bridge_color = lane_color(color, lane_palette);
                            if dashed {
                                paint_dashed_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                    graph_metrics.dash,
                                );
                            } else {
                                paint_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                );
                            }
                        }
                        BendDraw::ClippedPath { from, bend, to } => {
                            push_planned_bend(curves, color, from, bend, to, graph_metrics, dashed);
                        }
                    }
                }
            }
            for index in first_row..last_row {
                let row = &layout.rows[index];
                let row_bounds =
                    history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                let (row_top, center_y, bottom_y) =
                    graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                let opacity = visuals(index).opacity;
                let row_clamped = !lane_in_interior(row.lane);
                let to_row_x = clamped_lane_x(row.lane);

                for &lane in &row.incoming_lanes {
                    if lane == row.lane {
                        continue;
                    }
                    let lane_opacity = if let Some(chain) = related_chain.as_deref() {
                        if chain.is_incoming_lane_related(index, lane) {
                            1.0
                        } else {
                            CHAIN_DIMMED_OPACITY
                        }
                    } else {
                        opacity
                    };
                    let color = layout.incoming_lane_color(row, lane);
                    let dashed = row.dashed_incoming_lanes().contains(&lane);
                    let from = point(clamped_lane_x(lane), row_top);
                    let to = point(to_row_x, center_y);
                    let touches_edge = row_clamped || !lane_in_interior(lane);
                    let curves = match (touches_edge, lane_opacity < 1.0) {
                        (true, true) => &mut edge_curves_dimmed,
                        (true, false) => &mut edge_curves_normal,
                        (false, true) => &mut curves_dimmed,
                        (false, false) => &mut curves_normal,
                    };
                    match plan_bend_draw(from, to, graph_metrics, true, vis_left, vis_right) {
                        BendDraw::Skip => {}
                        BendDraw::HorizontalBridge { left, right, y } => {
                            let bridge_color =
                                lane_color(color, lane_palette).opacity(lane_opacity);
                            if dashed {
                                paint_dashed_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                    graph_metrics.dash,
                                );
                            } else {
                                paint_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                );
                            }
                        }
                        BendDraw::ClippedPath { from, bend, to } => {
                            push_planned_bend(curves, color, from, bend, to, graph_metrics, dashed);
                        }
                    }
                }
                for &lane in &row.outgoing_lanes {
                    if lane == row.lane {
                        continue;
                    }
                    let lane_opacity = if let Some(chain) = related_chain.as_deref() {
                        if chain.is_outgoing_lane_related(index, lane) {
                            1.0
                        } else {
                            CHAIN_DIMMED_OPACITY
                        }
                    } else {
                        opacity
                    };
                    let color = layout.outgoing_lane_color(row, lane);
                    let dashed = row.dashed_outgoing_lanes().contains(&lane);
                    let from = point(to_row_x, center_y);
                    let to = point(clamped_lane_x(lane), bottom_y);
                    let touches_edge = row_clamped || !lane_in_interior(lane);
                    let curves = match (touches_edge, lane_opacity < 1.0) {
                        (true, true) => &mut edge_curves_dimmed,
                        (true, false) => &mut edge_curves_normal,
                        (false, true) => &mut curves_dimmed,
                        (false, false) => &mut curves_normal,
                    };
                    match plan_bend_draw(from, to, graph_metrics, false, vis_left, vis_right) {
                        BendDraw::Skip => {}
                        BendDraw::HorizontalBridge { left, right, y } => {
                            let bridge_color =
                                lane_color(color, lane_palette).opacity(lane_opacity);
                            if dashed {
                                paint_dashed_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                    graph_metrics.dash,
                                );
                            } else {
                                paint_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                );
                            }
                        }
                        BendDraw::ClippedPath { from, bend, to } => {
                            push_planned_bend(curves, color, from, bend, to, graph_metrics, dashed);
                        }
                    }
                }
            }
            let dimmed_curve_opacity = if author_filter_active || related_chain.is_some() {
                CHAIN_DIMMED_OPACITY
            } else {
                0.56
            };
            curves_normal.paint(|color| lane_color(color, lane_palette), window);
            curves_dimmed.paint(
                |color| lane_color(color, lane_palette).opacity(dimmed_curve_opacity),
                window,
            );

            let paint_wip_node =
                |node_x: gpui_kit::Pixels, node_opacity: f32, window: &mut gpui_kit::Window| {
                    if let Some(wip) = paint_wip_row {
                        let wip_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
                        let (_, wip_center_y, _) =
                            graph_row_geometry(wip_bounds, graph_metrics, scale_factor);
                        let wip_color = lane_color(wip.color, lane_palette).opacity(node_opacity);
                        let wip_bg = if working_tree_selected {
                            colors.accent
                        } else {
                            colors.background
                        };
                        if working_tree_selected {
                            paint_circle(
                                window,
                                node_x,
                                wip_center_y,
                                graph_metrics.node_radius + px(3.0),
                                colors.accent_foreground.opacity(0.45),
                            );
                            paint_circle(
                                window,
                                node_x,
                                wip_center_y,
                                graph_metrics.node_radius + px(1.5),
                                wip_bg,
                            );
                        } else {
                            paint_circle(
                                window,
                                node_x,
                                wip_center_y,
                                graph_metrics.node_radius,
                                wip_bg,
                            );
                        }
                        paint_dashed_circle(
                            window,
                            node_x,
                            wip_center_y,
                            graph_metrics.node_radius,
                            wip_color,
                            px(1.6),
                        );
                    }
                };

            let mut interior_wip: Option<ClampedNodePlacement> = None;
            let mut clamped_wip: Option<ClampedNodePlacement> = None;
            if let Some(wip) = paint_wip_row {
                let raw_x = lane_x(wip.lane);
                let placement = clamped_graph_node_placement(
                    raw_x,
                    graph_viewport,
                    graph_metrics.node_radius,
                    lane_step,
                );
                if placement.edge.is_some() {
                    clamped_wip = Some(placement);
                } else {
                    interior_wip = Some(placement);
                }
            }

            let mut interior_nodes: Vec<(usize, ClampedNodePlacement)> = Vec::new();
            let mut clamped_nodes: Vec<(usize, ClampedNodePlacement)> = Vec::new();
            for (index, row) in layout
                .rows
                .iter()
                .enumerate()
                .take(last_row)
                .skip(first_row)
            {
                let raw_x = lane_x(row.lane);
                let placement = clamped_graph_node_placement(
                    raw_x,
                    graph_viewport,
                    graph_metrics.node_radius,
                    lane_step,
                );
                if placement.edge.is_some() {
                    clamped_nodes.push((index, placement));
                } else {
                    interior_nodes.push((index, placement));
                }
            }

            let any_lane_can_clamp = layout.lane_count > 0
                && (lane_x(0) < graph_viewport.left() + edge_padding
                    || lane_x((layout.lane_count - 1) as LaneIndex)
                        > graph_viewport.right() - edge_padding);
            let (left_rail_runs, right_rail_runs) = if any_lane_can_clamp {
                collect_clamped_edge_rails(
                    layout,
                    first_row..last_row,
                    graph_viewport,
                    graph_metrics,
                    lane_origin,
                    lane_step,
                    |index| {
                        let row_bounds =
                            history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                        graph_row_geometry(row_bounds, graph_metrics, scale_factor)
                    },
                    |index| visuals(index).opacity,
                    lane_palette,
                )
            } else {
                (Vec::new(), Vec::new())
            };
            for run in left_rail_runs.into_iter().chain(right_rail_runs) {
                if run.dashed {
                    paint_dashed_vertical_line(
                        window,
                        run.x,
                        run.top,
                        run.bottom,
                        run.color,
                        line_width,
                        graph_metrics.dash,
                    );
                } else {
                    paint_vertical_line(window, run.x, run.top, run.bottom, run.color, line_width);
                }
            }
            edge_curves_normal.paint(|color| lane_color(color, lane_palette), window);
            edge_curves_dimmed.paint(
                |color| lane_color(color, lane_palette).opacity(dimmed_curve_opacity),
                window,
            );
            if !layout_has_wip_row
                && let Some((wip, placement)) = wip_rail_placement
                && (placement.edge.is_some() || !lane_in_interior(wip.head_lane))
            {
                let wip_lane_color = lane_color(wip.color, lane_palette);
                paint_wip_connector_line(
                    window,
                    &WipConnectorLayout {
                        bounds,
                        offset_y,
                        row_height,
                        wip_offset,
                        graph_metrics,
                        scale_factor,
                        vis_left: clamp_min_x,
                        vis_right: clamp_max_x,
                    },
                    wip,
                    placement.x,
                    clamped_lane_x(wip.head_lane),
                    wip_lane_color,
                );
            }
            // Paint all commit nodes (interior and edge-clamped) after every
            // lane, curve, and horizontal bridge so lines never overlap dots.
            if let Some(placement) = interior_wip {
                paint_wip_node(placement.x, 1.0, window);
            }
            for (index, placement) in interior_nodes {
                let row = &layout.rows[index];
                let row_bounds =
                    history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                let (_, center_y, _) = graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                let visuals = visuals(index);
                let node_fill =
                    lane_color(usize::from(row.color), lane_palette).opacity(visuals.opacity);
                let author_avatar = if row.is_stash {
                    None
                } else {
                    author_avatar_resolver.and_then(|resolve| {
                        let commit = &commits.commits[index];
                        resolve(commit.oid, commit.author_name(), commit.author_email(), cx)
                    })
                };
                let author_initial = if row.is_stash || author_avatar.is_some() {
                    None
                } else {
                    Some(text_cache.get_or_shape_author_initial(
                        commits.commits[index].author_name(),
                        node_fill,
                        colors,
                        window,
                    ))
                };
                paint_graph_node(
                    placement.x,
                    center_y,
                    row,
                    visuals.highlight,
                    visuals.is_head,
                    visuals.opacity,
                    colors,
                    visuals.background,
                    lane_palette,
                    graph_metrics,
                    author_initial,
                    author_avatar,
                    window,
                    cx,
                );
            }
            if let Some(placement) = clamped_wip {
                paint_wip_node(placement.x, 1.0, window);
            }
            for (index, placement) in clamped_nodes {
                let row = &layout.rows[index];
                let row_bounds =
                    history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                let (_, center_y, _) = graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                let visuals = visuals(index);
                let node_fill =
                    lane_color(usize::from(row.color), lane_palette).opacity(visuals.opacity);
                let author_avatar = if row.is_stash {
                    None
                } else {
                    author_avatar_resolver.and_then(|resolve| {
                        let commit = &commits.commits[index];
                        resolve(commit.oid, commit.author_name(), commit.author_email(), cx)
                    })
                };
                let author_initial = if row.is_stash || author_avatar.is_some() {
                    None
                } else {
                    Some(text_cache.get_or_shape_author_initial(
                        commits.commits[index].author_name(),
                        node_fill,
                        colors,
                        window,
                    ))
                };
                paint_graph_node(
                    placement.x,
                    center_y,
                    row,
                    visuals.highlight,
                    visuals.is_head,
                    visuals.opacity,
                    colors,
                    visuals.background,
                    lane_palette,
                    graph_metrics,
                    author_initial,
                    author_avatar,
                    window,
                    cx,
                );
            }
        },
    );
}
