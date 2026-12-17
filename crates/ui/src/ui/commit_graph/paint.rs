use super::*;
use std::collections::HashMap;

pub(super) const CHAIN_DIMMED_OPACITY: f32 = 0.28;

#[derive(Debug, Clone)]
pub(super) struct RelatedCommitChain {
    related_rows: Vec<bool>,
    related_lane_spans: Vec<Vec<(usize, usize)>>,
}

impl RelatedCommitChain {
    pub(super) fn compute(
        commits: &githunk_git_types::CommitHistory,
        layout: &GraphLayout,
        selected_oid: [u8; 20],
    ) -> Self {
        let n = commits.commits.len();
        let mut oid_to_idx = HashMap::with_capacity(n);
        for (idx, commit) in commits.commits.iter().enumerate() {
            oid_to_idx.insert(commit.oid, idx);
        }

        let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (idx, commit) in commits.commits.iter().enumerate() {
            for parent_oid in &commit.parents {
                if let Some(&parent_idx) = oid_to_idx.get(parent_oid) {
                    children[parent_idx].push(idx);
                }
            }
        }

        let mut is_ancestor_or_selected = vec![false; n];
        let mut related_rows = vec![false; n];
        if let Some(&start_idx) = oid_to_idx.get(&selected_oid) {
            let mut stack = vec![start_idx];
            is_ancestor_or_selected[start_idx] = true;
            related_rows[start_idx] = true;
            while let Some(idx) = stack.pop() {
                for parent_oid in &commits.commits[idx].parents {
                    if let Some(&parent_idx) = oid_to_idx.get(parent_oid)
                        && !is_ancestor_or_selected[parent_idx]
                    {
                        is_ancestor_or_selected[parent_idx] = true;
                        related_rows[parent_idx] = true;
                        stack.push(parent_idx);
                    }
                }
            }

            let mut desc_visited = vec![false; n];
            desc_visited[start_idx] = true;
            stack.push(start_idx);
            while let Some(idx) = stack.pop() {
                for &child_idx in &children[idx] {
                    if !desc_visited[child_idx] {
                        desc_visited[child_idx] = true;
                        related_rows[child_idx] = true;
                        stack.push(child_idx);
                    }
                }
            }
        }

        let mut lane_child: Vec<Option<usize>> = vec![None; layout.lane_count];
        let mut related_lane_spans: Vec<Vec<(usize, usize)>> = vec![Vec::new(); layout.lane_count];
        for (row_idx, row) in layout.rows.iter().enumerate().take(n) {
            for &lane in &row.incoming_lanes {
                let l = usize::from(lane);
                if let Some(child_idx) = lane_child.get_mut(l).and_then(Option::take)
                    && related_rows[child_idx]
                    && related_rows[row_idx]
                {
                    related_lane_spans[l].push((child_idx, row_idx));
                }
            }
            for &lane in &row.outgoing_lanes {
                let l = usize::from(lane);
                if let Some(slot) = lane_child.get_mut(l) {
                    *slot = Some(row_idx);
                }
            }
        }
        for (l, slot) in lane_child.into_iter().enumerate() {
            if let Some(child_idx) = slot
                && is_ancestor_or_selected[child_idx]
            {
                related_lane_spans[l].push((child_idx, n));
            }
        }

        Self {
            related_rows,
            related_lane_spans,
        }
    }

    pub(super) fn is_row_related(&self, index: usize) -> bool {
        self.related_rows.get(index).copied().unwrap_or(false)
    }

    pub(super) fn is_through_lane_related(&self, index: usize, lane: LaneIndex) -> bool {
        self.related_lane_spans
            .get(usize::from(lane))
            .is_some_and(|spans| {
                let pos = spans.partition_point(|&(_, end)| end <= index);
                spans
                    .get(pos)
                    .is_some_and(|&(start, end)| start < index && index < end)
            })
    }

    pub(super) fn is_incoming_lane_related(&self, index: usize, lane: LaneIndex) -> bool {
        self.is_row_related(index)
            && self
                .related_lane_spans
                .get(usize::from(lane))
                .is_some_and(|spans| {
                    let pos = spans.partition_point(|&(_, end)| end < index);
                    spans.get(pos).is_some_and(|&(_, end)| end == index)
                })
    }

    pub(super) fn is_outgoing_lane_related(&self, index: usize, lane: LaneIndex) -> bool {
        self.is_row_related(index)
            && self
                .related_lane_spans
                .get(usize::from(lane))
                .is_some_and(|spans| {
                    let pos = spans.partition_point(|&(start, _)| start < index);
                    spans.get(pos).is_some_and(|&(start, _)| start == index)
                })
    }
}

pub(super) fn blend_head_tint(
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

pub(super) fn history_row_background(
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

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_wip_connector_line(
    window: &mut gpui_kit::Window,
    bounds: Bounds<gpui_kit::Pixels>,
    wip: WipRowState,
    wip_x: gpui_kit::Pixels,
    head_x: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    offset_y: gpui_kit::Pixels,
    row_height: gpui_kit::Pixels,
    wip_offset: usize,
    graph_metrics: GraphMetrics,
    scale_factor: f32,
    vis_left: gpui_kit::Pixels,
    vis_right: gpui_kit::Pixels,
) {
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
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_wip_merge_parent_connector(
    window: &mut gpui_kit::Window,
    bounds: Bounds<gpui_kit::Pixels>,
    wip_x: gpui_kit::Pixels,
    merge_x: gpui_kit::Pixels,
    merge_parent: MergeParentState,
    color: gpui_kit::Hsla,
    offset_y: gpui_kit::Pixels,
    row_height: gpui_kit::Pixels,
    wip_offset: usize,
    graph_metrics: GraphMetrics,
    scale_factor: f32,
    vis_left: gpui_kit::Pixels,
    vis_right: gpui_kit::Pixels,
) {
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

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_history(
    bounds: Bounds<gpui_kit::Pixels>,
    commits: &Arc<githunk_git_types::CommitHistory>,
    layout: &Arc<GraphLayout>,
    wip_row: Option<WipRowState>,
    working_tree_selected: bool,
    selected: &SelectedCommits,
    hovered_wip: bool,
    hovered: Option<HoveredCommit>,
    comparison_pair: Option<githunk_git_types::CommitPair>,
    search_match: Option<[u8; 20]>,
    search_query: &SharedString,
    search_options: githunk_git_types::SearchOptions,
    author_filter_active: bool,
    author_filter_matches: &HashSet<[u8; 20]>,
    highlight_commit_chain: bool,
    ref_metadata: &RefSlotMetadata,
    colors: ThemeColor,
    offset_y: f32,
    horizontal_scroll: gpui_kit::ScrollHandle,
    row_height: gpui_kit::Pixels,
    visible_columns: &[CommitGraphColumn],
    column_widths: [f32; 6],
    lane_step: gpui_kit::Pixels,
    text_cache: &CommitTextCacheHandle,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let offset_y = px(offset_y);
    // Rows are painted from a manually applied offset, which is fractional
    // while a trackpad scroll is in flight. Landing every row between pixels
    // makes each segment's anti-aliased edges move from frame to frame, so the
    // graph appears to drift; snapping the row grid to physical pixels keeps
    // the lines and nodes still while the list scrolls.
    let offset_y = snapped_row_offset(bounds.origin.y, offset_y, window.scale_factor());
    let offset_x = horizontal_scroll.offset().x;
    let viewport_height = bounds.size.height;
    let wip_offset = usize::from(wip_row.is_some());
    let total_rows = commits.commits.len() + wip_offset;
    let visible_visual_rows = visible_row_range(offset_y, viewport_height, row_height, total_rows);
    let paint_wip_row = wip_row.filter(|_| visible_visual_rows.contains(&0));
    let first_row = visible_visual_rows.start.saturating_sub(wip_offset);
    let last_row = visible_visual_rows
        .end
        .saturating_sub(wip_offset)
        .min(commits.commits.len());
    // Glyph culling in `ShapedLine::paint` keys off the line box, so a row that
    // is scrolled past the top edge still needs the clip rect it is drawn into.
    let clip_top = window.content_mask().bounds.top();
    let ref_col_left = column_text_left_for(
        bounds,
        visible_columns,
        column_widths,
        CommitGraphColumn::Ref,
    );
    let refs_left = ref_col_left.map(|left| left + refs_inset(window.rem_size()));
    let graph_origin_x = column_text_left_for(
        bounds,
        visible_columns,
        column_widths,
        CommitGraphColumn::Graph,
    );
    let graph_track = graph_scrollbar_track(visible_columns, column_widths);
    let details_left = column_text_left_for(
        bounds,
        visible_columns,
        column_widths,
        CommitGraphColumn::Description,
    );
    let date_left = column_text_left_for(
        bounds,
        visible_columns,
        column_widths,
        CommitGraphColumn::Date,
    );
    let author_left = column_text_left_for(
        bounds,
        visible_columns,
        column_widths,
        CommitGraphColumn::Author,
    );
    let oid_left = column_text_left_for(
        bounds,
        visible_columns,
        column_widths,
        CommitGraphColumn::Commit,
    );
    let table_width = table_right_from_visible(visible_columns, column_widths);

    window.paint_quad(fill(bounds, colors.background));
    let lane_palette = lane_palette(colors);
    let row_radius = cx.theme().radius;
    let graph_metrics = GraphMetrics::new(row_height, lane_step);
    let mut curves_normal = CurveBuffers::new(layout.color_count);
    let mut curves_dimmed = CurveBuffers::new(layout.color_count);
    let scale_factor = window.scale_factor();
    let lane_step = px(snap_physical_pixels(f32::from(lane_step), scale_factor));
    let head_oid = commits.head;
    let related_chain = if highlight_commit_chain && comparison_pair.is_none() {
        selected.single_oid().map(|oid| {
            text_cache
                .0
                .borrow_mut()
                .get_or_compute_related_chain(commits, layout, oid)
        })
    } else {
        None
    };
    let has_active_selection = !selected.is_empty()
        || comparison_pair.is_some()
        || (wip_row.is_some() && working_tree_selected);
    let visuals = |index: usize| -> RowVisuals {
        let commit = &commits.commits[index];
        let is_selected = selected.contains(commit.oid);
        let is_head = head_oid == Some(commit.oid);
        let is_hovered =
            hovered.is_some_and(|hovered| hovered.index == index && hovered.oid == commit.oid);
        let highlight = if comparison_pair.is_some_and(|pair| pair.base == commit.oid) {
            Some(CommitHighlight::Base)
        } else if comparison_pair.is_some_and(|pair| pair.target == commit.oid) {
            Some(CommitHighlight::Target)
        } else if is_selected {
            Some(CommitHighlight::Selected)
        } else {
            None
        };
        let is_search_match = search_match == Some(commit.oid);
        let is_chain_dimmed = related_chain
            .as_deref()
            .is_some_and(|chain| !chain.is_row_related(index));
        let is_dimmed = ((author_filter_active && !author_filter_matches.contains(&commit.oid))
            || is_chain_dimmed)
            && highlight.is_none()
            && !is_search_match;
        let opacity = if is_dimmed { CHAIN_DIMMED_OPACITY } else { 1.0 };
        let head_tint = lane_color(usize::from(layout.rows[index].color), &lane_palette)
            .opacity(if is_hovered { 0.16 } else { 0.11 });
        RowVisuals {
            highlight,
            is_selected,
            is_head,
            is_hovered,
            opacity,
            background: blend_head_tint(
                history_row_background(index, highlight, is_search_match, is_hovered, colors),
                is_head,
                highlight,
                is_search_match,
                has_active_selection,
                head_tint,
            ),
            is_search_match,
        }
    };

    // Row fills first: paint WIP row (if visible) and visible commits cleanly.
    if let Some(wip) = paint_wip_row {
        let row_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
        let row_bounds = Bounds::new(row_bounds.origin, size(table_width, row_height));
        let clipped_radius = row_radius.min(row_height / 4.0);
        let painted_row_bounds = Bounds::new(
            point(row_bounds.origin.x + px(4.0), row_bounds.origin.y + px(1.0)),
            size(
                (row_bounds.size.width - px(8.0)).max(px(0.0)),
                row_height - px(2.0),
            ),
        );
        let wip_lane_color = lane_color(wip.color, &lane_palette);
        let wip_bg = if working_tree_selected {
            colors.accent
        } else if hovered_wip {
            colors
                .background
                .blend(wip_lane_color.opacity(0.14))
                .blend(colors.list_hover.opacity(0.25))
        } else {
            colors.background.blend(wip_lane_color.opacity(0.08))
        };
        window.paint_quad(
            fill(painted_row_bounds, wip_bg).corner_radii(Corners::all(clipped_radius)),
        );
    }

    for (offset, row) in layout.rows[first_row..last_row].iter().enumerate() {
        let index = first_row + offset;
        let visual_index = index + wip_offset;
        let row_bounds = history_row_bounds(bounds, visual_index, row_height, offset_y);
        let row_bounds = Bounds::new(row_bounds.origin, size(table_width, row_height));
        let clipped_radius = row_radius.min(row_height / 4.0);
        let painted_row_bounds = Bounds::new(
            point(row_bounds.origin.x + px(4.0), row_bounds.origin.y + px(1.0)),
            size(
                (row_bounds.size.width - px(8.0)).max(px(0.0)),
                row_height - px(2.0),
            ),
        );
        let visuals = visuals(index);
        window.paint_quad(
            fill(painted_row_bounds, visuals.background).corner_radii(Corners::all(clipped_radius)),
        );
        if visuals.is_search_match {
            window.paint_quad(fill(
                Bounds::new(row_bounds.origin, size(px(2.0), row_height)),
                colors.primary,
            ));
        } else if visuals.is_head {
            window.paint_quad(fill(
                Bounds::new(row_bounds.origin, size(px(2.0), row_height)),
                lane_color(usize::from(row.color), &lane_palette).opacity(visuals.opacity),
            ));
        }
    }

    let rem_size = window.rem_size();
    let mut text_cache = text_cache.0.borrow_mut();
    text_cache.sync_epoch(
        commits,
        layout,
        ref_metadata,
        column_widths,
        rem_size,
        colors,
        author_filter_active,
        search_query,
        search_options,
    );

    // Collect HEAD branch connector lines when Ref sits immediately to the
    // left of Graph so we can leave a clean gap in the Ref|Graph divider.
    let ref_adjacent_before_graph = visible_columns
        .windows(2)
        .any(|pair| pair == [CommitGraphColumn::Ref, CommitGraphColumn::Graph]);
    let graph_geom = graph_origin_x.zip(graph_track).map(
        |(graph_origin, (graph_column_left_offset, graph_column_width))| {
            let graph_column_left = bounds.origin.x + graph_column_left_offset;
            let graph_left = graph_origin + offset_x;
            let graph_viewport = Bounds::new(
                point(graph_column_left, bounds.top()),
                size(graph_column_width, bounds.size.height),
            );
            let lane_origin = snapped_lane_origin(graph_left, scale_factor);
            (
                graph_column_left,
                graph_column_width,
                graph_viewport,
                lane_origin,
            )
        },
    );
    let mut head_connectors: Vec<(
        gpui_kit::Pixels,
        gpui_kit::Pixels,
        gpui_kit::Pixels,
        gpui_kit::Hsla,
    )> = Vec::new();
    if ref_adjacent_before_graph
        && let (Some(refs_left), Some((_, _, graph_viewport, lane_origin))) =
            (refs_left, graph_geom)
    {
        for (offset, row) in layout.rows[first_row..last_row].iter().enumerate() {
            let index = first_row + offset;
            let visuals = visuals(index);
            if !visuals.is_head {
                continue;
            }
            let row_bounds = history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
            let row_lane_color =
                lane_color(usize::from(row.color), &lane_palette).opacity(visuals.opacity);
            let text = text_cache.get_or_fit_synced(
                commits,
                ref_metadata,
                index,
                column_widths,
                rem_size,
                row_lane_color,
                colors,
                visuals.is_selected,
                visuals.is_search_match,
                visuals.opacity,
                author_filter_active,
                visuals.opacity < 1.0,
                search_query.as_ref(),
                search_options,
                window,
            );
            if let Some(slot) = &text.refs {
                let slot_width = slot.total_inner_width + px(TAG_HORIZONTAL_PADDING * 2.0);
                let head_placement = clamped_graph_node_placement(
                    lane_origin + lane_step * f32::from(row.lane),
                    graph_viewport,
                    graph_metrics.node_radius,
                    lane_step,
                );
                let conn_left = refs_left + slot_width;
                let conn_right =
                    (head_placement.x - graph_metrics.halo_radius).min(graph_viewport.right());
                if conn_right > conn_left {
                    let (_, center_y, _) =
                        graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                    head_connectors.push((conn_left, conn_right, center_y, row_lane_color));
                }
            }
        }
    }

    // Paint idle vertical column dividers between adjacent visible columns,
    // breaking the Ref|Graph divider around any crossing HEAD connector.
    let ref_divider_x =
        ref_col_left.map(|left| left + px(column_widths[CommitGraphColumn::Ref.index()]));
    let divider_gap = px(4.0);
    let mut cursor_x = bounds.origin.x;
    for (idx, column) in visible_columns.iter().enumerate() {
        cursor_x += px(column_widths[column.index()]);
        if idx + 1 >= visible_columns.len() {
            break;
        }
        let divider_x = cursor_x;
        cursor_x += px(COLUMN_GAP);
        if ref_divider_x == Some(divider_x) && !head_connectors.is_empty() {
            let mut cursor_y = bounds.origin.y;
            let bottom_y = bounds.origin.y + bounds.size.height;
            for &(conn_left, conn_right, center_y, _) in &head_connectors {
                if conn_left <= divider_x + px(1.0) && conn_right >= divider_x {
                    let gap_top = (center_y - divider_gap).max(cursor_y).min(bottom_y);
                    if gap_top > cursor_y {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(divider_x, cursor_y),
                                size(px(1.0), gap_top - cursor_y),
                            ),
                            colors.border,
                        ));
                    }
                    cursor_y = (center_y + divider_gap).max(cursor_y).min(bottom_y);
                }
            }
            if bottom_y > cursor_y {
                window.paint_quad(fill(
                    Bounds::new(
                        point(divider_x, cursor_y),
                        size(px(1.0), bottom_y - cursor_y),
                    ),
                    colors.border,
                ));
            }
        } else {
            window.paint_quad(fill(
                Bounds::new(
                    point(divider_x, bounds.origin.y),
                    size(px(1.0), bounds.size.height),
                ),
                colors.border,
            ));
        }
    }

    // Paint the HEAD branch connector line above the Ref|Graph divider but
    // below the commit graph lanes and nodes so it never covers commit dots.
    for &(conn_left, conn_right, center_y, color) in &head_connectors {
        paint_horizontal_line(window, conn_left, conn_right, center_y, color, px(1.5));
    }

    // Paint the entire commit graph (merged vertical lane runs, viewport-clipped
    // bends and horizontal bridges, WIP connector, and nodes) under a single column content mask.
    if let Some((graph_column_left, graph_column_width, graph_viewport, lane_origin)) = graph_geom {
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
                        let wip_lane_color = lane_color(wip.color, &lane_palette);
                        paint_wip_connector_line(
                            window,
                            bounds,
                            wip,
                            lane_x(wip.lane),
                            lane_x(wip.head_lane),
                            wip_lane_color,
                            offset_y,
                            row_height,
                            wip_offset,
                            graph_metrics,
                            scale_factor,
                            clamp_min_x,
                            clamp_max_x,
                        );
                    }
                    if let Some((wip, placement)) = wip_rail_placement
                        && let Some(merge_parent) = wip.merge_parent
                    {
                        let merge_color = lane_color(merge_parent.color, &lane_palette);
                        paint_wip_merge_parent_connector(
                            window,
                            bounds,
                            placement.x,
                            clamped_lane_x(merge_parent.lane),
                            merge_parent,
                            merge_color,
                            offset_y,
                            row_height,
                            wip_offset,
                            graph_metrics,
                            scale_factor,
                            clamp_min_x,
                            clamp_max_x,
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
                                        &lane_palette,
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
                                lane_color(color, &lane_palette).opacity(lane_opacity)
                            };
                            for &(lane, color) in through_lanes {
                                if lane_in_interior(lane) {
                                    let lane_opacity = if let Some(chain) = related_chain.as_deref()
                                    {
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
                                    let lane_opacity = if let Some(chain) = related_chain.as_deref()
                                    {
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
                                    let lane_opacity = if let Some(chain) = related_chain.as_deref()
                                    {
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
                                let bridge_color = lane_color(color, &lane_palette);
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
                                push_planned_bend(
                                    curves,
                                    color,
                                    from,
                                    bend,
                                    to,
                                    graph_metrics,
                                    dashed,
                                );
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
                                    lane_color(color, &lane_palette).opacity(lane_opacity);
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
                                push_planned_bend(
                                    curves,
                                    color,
                                    from,
                                    bend,
                                    to,
                                    graph_metrics,
                                    dashed,
                                );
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
                                    lane_color(color, &lane_palette).opacity(lane_opacity);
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
                                push_planned_bend(
                                    curves,
                                    color,
                                    from,
                                    bend,
                                    to,
                                    graph_metrics,
                                    dashed,
                                );
                            }
                        }
                    }
                }
                let dimmed_curve_opacity = if author_filter_active || related_chain.is_some() {
                    CHAIN_DIMMED_OPACITY
                } else {
                    0.56
                };
                curves_normal.paint(|color| lane_color(color, &lane_palette), window);
                curves_dimmed.paint(
                    |color| lane_color(color, &lane_palette).opacity(dimmed_curve_opacity),
                    window,
                );

                let paint_wip_node =
                    |node_x: gpui_kit::Pixels,
                     node_opacity: f32,
                     force_halo: bool,
                     window: &mut gpui_kit::Window| {
                        if let Some(wip) = paint_wip_row {
                            let wip_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
                            let (_, wip_center_y, _) =
                                graph_row_geometry(wip_bounds, graph_metrics, scale_factor);
                            let wip_color =
                                lane_color(wip.color, &lane_palette).opacity(node_opacity);
                            let wip_bg = if working_tree_selected {
                                colors.accent
                            } else {
                                colors.background
                            };
                            if force_halo
                                || halo_fits_viewport(
                                    point(node_x, wip_center_y),
                                    graph_metrics.halo_radius,
                                    graph_viewport,
                                )
                            {
                                paint_circle(
                                    window,
                                    node_x,
                                    wip_center_y,
                                    graph_metrics.halo_radius,
                                    wip_bg,
                                );
                            }
                            paint_circle(
                                window,
                                node_x,
                                wip_center_y,
                                graph_metrics.node_radius,
                                wip_bg,
                            );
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
                            let row_bounds = history_row_bounds(
                                bounds,
                                index + wip_offset,
                                row_height,
                                offset_y,
                            );
                            graph_row_geometry(row_bounds, graph_metrics, scale_factor)
                        },
                        |index| visuals(index).opacity,
                        &lane_palette,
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
                        paint_vertical_line(
                            window, run.x, run.top, run.bottom, run.color, line_width,
                        );
                    }
                }
                edge_curves_normal.paint(|color| lane_color(color, &lane_palette), window);
                edge_curves_dimmed.paint(
                    |color| lane_color(color, &lane_palette).opacity(dimmed_curve_opacity),
                    window,
                );
                if !layout_has_wip_row
                    && let Some((wip, placement)) = wip_rail_placement
                    && (placement.edge.is_some() || !lane_in_interior(wip.head_lane))
                {
                    let wip_lane_color = lane_color(wip.color, &lane_palette);
                    paint_wip_connector_line(
                        window,
                        bounds,
                        wip,
                        placement.x,
                        clamped_lane_x(wip.head_lane),
                        wip_lane_color,
                        offset_y,
                        row_height,
                        wip_offset,
                        graph_metrics,
                        scale_factor,
                        clamp_min_x,
                        clamp_max_x,
                    );
                }
                // Paint all commit nodes (interior and edge-clamped) after every
                // lane, curve, and horizontal bridge so lines never overlap dots.
                if let Some(placement) = interior_wip {
                    paint_wip_node(placement.x, 1.0, false, window);
                }
                for (index, placement) in interior_nodes {
                    let row = &layout.rows[index];
                    let row_bounds =
                        history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                    let (_, center_y, _) =
                        graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                    let visuals = visuals(index);
                    let node_fill =
                        lane_color(usize::from(row.color), &lane_palette).opacity(visuals.opacity);
                    let author_initial = if row.is_stash {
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
                        graph_viewport,
                        row,
                        visuals.highlight,
                        visuals.is_head,
                        visuals.opacity,
                        false,
                        colors,
                        visuals.background,
                        &lane_palette,
                        graph_metrics,
                        author_initial,
                        window,
                        cx,
                    );
                }
                if let Some(placement) = clamped_wip {
                    paint_wip_node(placement.x, 1.0, true, window);
                }
                for (index, placement) in clamped_nodes {
                    let row = &layout.rows[index];
                    let row_bounds =
                        history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                    let (_, center_y, _) =
                        graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                    let visuals = visuals(index);
                    let node_fill =
                        lane_color(usize::from(row.color), &lane_palette).opacity(visuals.opacity);
                    let author_initial = if row.is_stash {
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
                        graph_viewport,
                        row,
                        visuals.highlight,
                        visuals.is_head,
                        visuals.opacity,
                        true,
                        colors,
                        visuals.background,
                        &lane_palette,
                        graph_metrics,
                        author_initial,
                        window,
                        cx,
                    );
                }
            },
        );
    }

    if let (Some(wip), Some(details_left)) = (paint_wip_row, details_left) {
        let row_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
        let wip_color = if wip.is_merging {
            colors.warning
        } else {
            lane_color(wip.color, &lane_palette)
        };
        let wip_label = text_cache.get_or_fit_wip_label(
            wip.change_count,
            wip.is_merging,
            column_widths,
            rem_size,
            wip_color,
            window,
        );
        paint_text(
            wip_label,
            point(details_left, row_bounds.origin.y),
            row_height,
            clip_top,
            window,
            cx,
        );
    }

    for (offset, row) in layout.rows[first_row..last_row].iter().enumerate() {
        let index = first_row + offset;
        let visuals = visuals(index);
        let row_bounds = history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
        let row_bounds = Bounds::new(row_bounds.origin, size(table_width, row_height));
        let clipped_radius = row_radius.min(row_height / 4.0);
        let row_lane_color =
            lane_color(usize::from(row.color), &lane_palette).opacity(visuals.opacity);
        let text = text_cache.get_or_fit_synced(
            commits,
            ref_metadata,
            index,
            column_widths,
            rem_size,
            row_lane_color,
            colors,
            visuals.is_selected,
            visuals.is_search_match,
            visuals.opacity,
            author_filter_active,
            visuals.opacity < 1.0,
            search_query.as_ref(),
            search_options,
            window,
        );
        if let Some(refs_left) = refs_left {
            if let Some(slot) = &text.refs {
                let slot_width = slot.total_inner_width + px(TAG_HORIZONTAL_PADDING * 2.0);
                paint_ref_slot(
                    slot,
                    Bounds::new(
                        point(refs_left, row_bounds.origin.y),
                        size(slot_width, row_height),
                    ),
                    row_lane_color,
                    clipped_radius,
                    clip_top,
                    window,
                    cx,
                );
            } else if visuals.is_hovered
                && let Some(tip_index) = text_cache.branch_owners.get(index).copied().flatten()
                && let Some(ghost_slot) = text_cache.get_or_fit_ghost_ref(
                    commits,
                    tip_index,
                    ref_metadata,
                    column_widths,
                    rem_size,
                    colors,
                    window,
                )
            {
                let ghost_width = ghost_slot.total_inner_width + px(TAG_HORIZONTAL_PADDING * 2.0);
                paint_ref_slot_ghost(
                    &ghost_slot,
                    Bounds::new(
                        point(refs_left, row_bounds.origin.y),
                        size(ghost_width, row_height),
                    ),
                    colors,
                    clipped_radius,
                    clip_top,
                    window,
                    cx,
                );
            }
        }
        if let Some(details_left) = details_left {
            paint_text(
                &text.subject,
                point(details_left, row_bounds.origin.y),
                row_height,
                clip_top,
                window,
                cx,
            );
        }
        if let Some(date_left) = date_left {
            paint_text(
                &text.date,
                point(date_left, row_bounds.origin.y),
                row_height,
                clip_top,
                window,
                cx,
            );
        }
        if let Some(author_left) = author_left {
            paint_text(
                &text.author,
                point(author_left, row_bounds.origin.y),
                row_height,
                clip_top,
                window,
                cx,
            );
        }
        if let Some(oid_left) = oid_left {
            paint_text(
                &text.commit,
                point(oid_left, row_bounds.origin.y),
                row_height,
                clip_top,
                window,
                cx,
            );
        }
    }
}

/// Paints the parts of a row that cannot be shared across rows: the bends into
/// and out of the node, and the node itself. The straight lane runs are painted
/// once for the whole viewport by [`LaneRuns`].
///
/// Nodes are only painted when they fit inside `viewport`. Rows scroll
/// continuously, so the first and last visible rows are usually cut in half; a
/// node clipped by the edge becomes a stub, and the surviving sliver of its
/// background-coloured halo erases the lane beside it, which reads as a blank
/// segment in the graph at the edge of the list.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_graph_node(
    node_x: gpui_kit::Pixels,
    center_y: gpui_kit::Pixels,
    viewport: Bounds<gpui_kit::Pixels>,
    row: &GraphRow,
    highlight: Option<CommitHighlight>,
    is_head: bool,
    opacity: f32,
    force_halo: bool,
    colors: ThemeColor,
    background: gpui_kit::Hsla,
    lane_palette: &[gpui_kit::Hsla; 8],
    metrics: GraphMetrics,
    author_initial: Option<&gpui_kit::ShapedLine>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let node_color = lane_color(usize::from(row.color), lane_palette).opacity(opacity);
    let node = metrics.node_radius;
    let halo = metrics.halo_radius;
    if let Some(highlight) = highlight {
        let color = match highlight {
            CommitHighlight::Selected => colors.accent_foreground,
            CommitHighlight::Base => colors.info,
            CommitHighlight::Target => colors.success,
        };
        paint_circle(
            window,
            node_x,
            center_y,
            halo + px(1.5),
            color.opacity(0.45),
        );
    } else if is_head {
        paint_circle(
            window,
            node_x,
            center_y,
            halo + px(1.0),
            node_color.opacity(0.45),
        );
    }
    if row.is_stash {
        let badge_half = node;
        let badge_bounds = Bounds::new(
            point(node_x - badge_half, center_y - badge_half),
            size(badge_half * 2.0, badge_half * 2.0),
        );
        if force_halo || halo_fits_viewport(point(node_x, center_y), halo, viewport) {
            let halo_bounds = Bounds::new(
                point(node_x - halo, center_y - halo),
                size(halo * 2.0, halo * 2.0),
            );
            window.paint_quad(fill(halo_bounds, background).corner_radii(Corners::all(px(5.0))));
        }
        let mut badge_quad = fill(badge_bounds, background).corner_radii(Corners::all(px(4.0)));
        badge_quad.border_widths = gpui_kit::Edges::all(px(1.5));
        badge_quad.border_color = node_color;
        window.paint_quad(badge_quad);
        let icon_size = px(10.0);
        let icon_bounds = Bounds::new(
            point(node_x - icon_size / 2.0, center_y - icon_size / 2.0),
            size(icon_size, icon_size),
        );
        window
            .paint_svg(
                icon_bounds,
                AssetIconName::ArchiveRestore.path(),
                None,
                gpui_kit::TransformationMatrix::unit(),
                node_color,
                cx,
            )
            .ok();
        return;
    }

    // The node is always painted: the column mask clips it, and a clipped node
    // is the half disc the scrolled edges should show. The halo uses the row's
    // background colour, so it is only painted when it fits whole inside the
    // viewport and cannot erase neighbouring lanes at a clipped edge.
    if force_halo || halo_fits_viewport(point(node_x, center_y), halo, viewport) {
        paint_circle(window, node_x, center_y, halo, background);
    }
    paint_circle(window, node_x, center_y, node, node_color);
    if let Some(initial) = author_initial {
        let line_height = initial.font_size * 1.15;
        let _ = initial.paint(
            point(node_x - initial.width / 2.0, center_y - line_height / 2.0),
            line_height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod related_chain_tests {
    use super::*;
    use githunk_git_types::{CommitHistory, CommitInfo};
    use githunk_review_model::layout_graph;

    fn oid(byte: u8) -> [u8; 20] {
        [byte; 20]
    }

    fn commit(id: u8, parents: &[u8]) -> CommitInfo {
        CommitInfo {
            oid: oid(id),
            parents: parents.iter().copied().map(oid).collect(),
            author: githunk_git_types::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: format!("commit {id}").into(),
            body: Default::default(),
            refs: Default::default(),
        }
    }

    fn build_layout(history: &CommitHistory) -> GraphLayout {
        layout_graph(
            history
                .commits
                .iter()
                .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
        )
    }

    #[test]
    fn highlights_ancestors_and_descendants_while_dimming_unrelated_sibling() {
        let history = CommitHistory {
            commits: vec![
                commit(4, &[3]), // idx 0: tip (descendant of 3)
                commit(5, &[2]), // idx 1: side (unrelated to 3)
                commit(3, &[2]), // idx 2: feat (selected)
                commit(2, &[1]), // idx 3: base (ancestor of 3)
                commit(1, &[]),  // idx 4: root (ancestor of 3)
            ],
            head: Some(oid(4)),
            truncated: false,
        };
        let layout = build_layout(&history);
        let chain = RelatedCommitChain::compute(&history, &layout, oid(3));

        assert!(chain.is_row_related(0), "descendant tip must be related");
        assert!(
            !chain.is_row_related(1),
            "unrelated sibling branch must be dimmed"
        );
        assert!(chain.is_row_related(2), "selected commit must be related");
        assert!(chain.is_row_related(3), "ancestor base must be related");
        assert!(chain.is_row_related(4), "ancestor root must be related");

        let side_lane = layout.rows[1].lane;
        assert!(
            !chain.is_outgoing_lane_related(1, side_lane),
            "unrelated sibling outgoing edge must be dimmed"
        );
        if side_lane != layout.rows[3].lane {
            assert!(
                !chain.is_incoming_lane_related(3, side_lane),
                "incoming edge from unrelated sibling into shared ancestor must be dimmed"
            );
        }
    }

    #[test]
    fn merge_descendant_dims_unrelated_second_parent_edge() {
        let history = CommitHistory {
            commits: vec![
                commit(4, &[2, 3]), // idx 0: merge
                commit(3, &[1]),    // idx 1: b (unrelated)
                commit(2, &[1]),    // idx 2: a (selected)
                commit(1, &[]),     // idx 3: root
            ],
            head: Some(oid(4)),
            truncated: false,
        };
        let layout = build_layout(&history);
        let chain = RelatedCommitChain::compute(&history, &layout, oid(2));

        assert!(chain.is_row_related(0));
        assert!(!chain.is_row_related(1));
        assert!(chain.is_row_related(2));
        assert!(chain.is_row_related(3));

        let b_lane = layout.rows[1].lane;
        assert!(
            !chain.is_incoming_lane_related(1, b_lane),
            "edge into unrelated commit b must be dimmed"
        );
        assert!(
            !chain.is_outgoing_lane_related(0, b_lane),
            "merge's outgoing edge toward unrelated commit b must be dimmed"
        );
    }

    #[test]
    fn open_ended_ancestor_lane_stays_highlighted() {
        let history = CommitHistory {
            commits: vec![
                commit(3, &[2]), // idx 0: selected
                commit(2, &[9]), // idx 1: ancestor with unloaded parent 9
            ],
            head: Some(oid(3)),
            truncated: true,
        };
        let layout = build_layout(&history);
        let chain = RelatedCommitChain::compute(&history, &layout, oid(3));

        assert!(chain.is_row_related(0));
        assert!(chain.is_row_related(1));
        for &lane in &layout.rows[1].outgoing_lanes {
            assert!(
                chain.is_outgoing_lane_related(1, lane),
                "open-ended ancestor outgoing lane must remain highlighted"
            );
        }
    }
}
