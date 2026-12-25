mod lanes;
mod node;
pub(crate) use node::*;
#[cfg(test)]
mod tests;

use super::*;
use std::collections::HashMap;

pub(crate) const CHAIN_DIMMED_OPACITY: f32 = 0.28;

#[derive(Debug, Clone)]
pub(crate) struct RelatedCommitChain {
    related_rows: Vec<bool>,
    related_lane_spans: Vec<Vec<(usize, usize)>>,
}

impl RelatedCommitChain {
    pub(crate) fn compute(
        commits: &githunk_core::CommitHistory,
        layout: &GraphLayout,
        selected_oid: [u8; 20],
    ) -> Self {
        let n = commits.commits.len();
        let mut oid_to_ix = HashMap::with_capacity(n);
        for (idx, commit) in commits.commits.iter().enumerate() {
            oid_to_ix.insert(commit.oid, idx);
        }

        let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (idx, commit) in commits.commits.iter().enumerate() {
            for parent_oid in &commit.parents {
                if let Some(&parent_ix) = oid_to_ix.get(parent_oid) {
                    children[parent_ix].push(idx);
                }
            }
        }

        let mut is_ancestor_or_selected = vec![false; n];
        let mut related_rows = vec![false; n];
        if let Some(&start_ix) = oid_to_ix.get(&selected_oid) {
            let mut stack = vec![start_ix];
            is_ancestor_or_selected[start_ix] = true;
            related_rows[start_ix] = true;
            while let Some(idx) = stack.pop() {
                for parent_oid in &commits.commits[idx].parents {
                    if let Some(&parent_ix) = oid_to_ix.get(parent_oid)
                        && !is_ancestor_or_selected[parent_ix]
                    {
                        is_ancestor_or_selected[parent_ix] = true;
                        related_rows[parent_ix] = true;
                        stack.push(parent_ix);
                    }
                }
            }

            let mut desc_visited = vec![false; n];
            desc_visited[start_ix] = true;
            stack.push(start_ix);
            while let Some(idx) = stack.pop() {
                for &child_ix in &children[idx] {
                    if !desc_visited[child_ix] {
                        desc_visited[child_ix] = true;
                        related_rows[child_ix] = true;
                        stack.push(child_ix);
                    }
                }
            }
        }

        let mut lane_child: Vec<Option<usize>> = vec![None; layout.lane_count];
        let mut related_lane_spans: Vec<Vec<(usize, usize)>> = vec![Vec::new(); layout.lane_count];
        for (row_ix, row) in layout.rows.iter().enumerate().take(n) {
            for &lane in &row.incoming_lanes {
                let l = usize::from(lane);
                if let Some(child_ix) = lane_child.get_mut(l).and_then(Option::take)
                    && related_rows[child_ix]
                    && related_rows[row_ix]
                {
                    related_lane_spans[l].push((child_ix, row_ix));
                }
            }
            for &lane in &row.outgoing_lanes {
                let l = usize::from(lane);
                if let Some(slot) = lane_child.get_mut(l) {
                    *slot = Some(row_ix);
                }
            }
        }
        for (l, slot) in lane_child.into_iter().enumerate() {
            if let Some(child_ix) = slot
                && is_ancestor_or_selected[child_ix]
            {
                related_lane_spans[l].push((child_ix, n));
            }
        }

        Self {
            related_rows,
            related_lane_spans,
        }
    }

    pub(crate) fn is_row_related(&self, index: usize) -> bool {
        self.related_rows.get(index).copied().unwrap_or(false)
    }

    pub(crate) fn is_through_lane_related(&self, index: usize, lane: LaneIndex) -> bool {
        self.related_lane_spans
            .get(usize::from(lane))
            .is_some_and(|spans| {
                let pos = spans.partition_point(|&(_, end)| end <= index);
                spans
                    .get(pos)
                    .is_some_and(|&(start, end)| start < index && index < end)
            })
    }

    pub(crate) fn is_incoming_lane_related(&self, index: usize, lane: LaneIndex) -> bool {
        self.is_row_related(index)
            && self
                .related_lane_spans
                .get(usize::from(lane))
                .is_some_and(|spans| {
                    let pos = spans.partition_point(|&(_, end)| end < index);
                    spans.get(pos).is_some_and(|&(_, end)| end == index)
                })
    }

    pub(crate) fn is_outgoing_lane_related(&self, index: usize, lane: LaneIndex) -> bool {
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_wip_connector_line(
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
pub(crate) fn paint_wip_merge_parent_connector(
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
pub(crate) fn paint_history(
    bounds: Bounds<gpui_kit::Pixels>,
    commits: &Arc<githunk_core::CommitHistory>,
    layout: &Arc<GraphLayout>,
    wip_row: Option<WipRowState>,
    working_tree_selected: bool,
    selected: &SelectedCommits,
    hovered_wip: bool,
    hovered: Option<HoveredCommit>,
    hovered_subject_link: Option<&HoveredSubjectLink>,
    comparison_pair: Option<githunk_core::CommitPair>,
    search_match: Option<[u8; 20]>,
    search_query: &SharedString,
    search_options: githunk_core::SearchOptions,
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
    on_decorate_text: Option<&SubjectTextDecorator>,
    author_avatar_resolver: Option<&CommitAuthorAvatarResolver>,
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
    let scale_factor = window.scale_factor();
    let lane_step = px(snap_physical_pixels(f32::from(lane_step), scale_factor));
    let graph_metrics = GraphMetrics::new(row_height, lane_step);
    let mut curves_normal = CurveBuffers::new(layout.color_count);
    let mut curves_dimmed = CurveBuffers::new(layout.color_count);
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
        on_decorate_text.is_some(),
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
                on_decorate_text,
                window,
                cx,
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
                let conn_right = (head_placement.x - graph_metrics.node_radius + px(1.0))
                    .min(graph_viewport.right());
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
        lanes::paint_graph_column(
            bounds,
            graph_column_left,
            graph_column_width,
            graph_viewport,
            lane_origin,
            lane_step,
            graph_metrics,
            commits,
            layout,
            wip_row,
            paint_wip_row,
            wip_offset,
            working_tree_selected,
            hovered_wip,
            first_row,
            last_row,
            offset_y,
            row_height,
            scale_factor,
            colors,
            &lane_palette,
            author_filter_active,
            &related_chain,
            &mut curves_normal,
            &mut curves_dimmed,
            &mut text_cache,
            &visuals,
            author_avatar_resolver,
            window,
            cx,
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
            on_decorate_text,
            window,
            cx,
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
            let hovered_subject = hovered_subject_link
                .filter(|link| link.commit_index == index)
                .map(|link| {
                    let width_bits = f32::from(column_text_width(
                        column_widths,
                        CommitGraphColumn::Description,
                        rem_size,
                    ))
                    .to_bits();
                    let cache_hit = text_cache.hovered_subject.as_ref().is_some_and(|c| {
                        c.commit_index == index
                            && c.link_start == link.range.start
                            && c.link_end == link.range.end
                            && c.width_bits == width_bits
                            && c.selected == visuals.is_selected
                            && c.is_search_match == visuals.is_search_match
                    });
                    if !cache_hit {
                        let fitted = fit_hovered_subject_text(
                            &commits.commits[index],
                            column_widths,
                            rem_size,
                            colors,
                            visuals.is_selected,
                            visuals.is_search_match,
                            visuals.opacity,
                            search_query.as_ref(),
                            search_options,
                            text_cache.compiled_search.as_deref(),
                            &link.range,
                            window,
                        );
                        text_cache.hovered_subject = Some(CachedHoveredSubject {
                            commit_index: index,
                            link_start: link.range.start,
                            link_end: link.range.end,
                            width_bits,
                            selected: visuals.is_selected,
                            is_search_match: visuals.is_search_match,
                            fitted,
                        });
                    }
                    &text_cache
                        .hovered_subject
                        .as_ref()
                        .expect("hovered subject just populated")
                        .fitted
                });
            paint_text(
                hovered_subject.unwrap_or(&text.subject),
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
