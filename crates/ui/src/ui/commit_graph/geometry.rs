use super::*;

pub(super) fn table_right_from_visible(
    visible_columns: &[CommitGraphColumn],
    widths: [f32; 6],
) -> gpui_kit::Pixels {
    let sum: f32 = visible_columns.iter().map(|col| widths[col.index()]).sum();
    let gaps = visible_columns.len().saturating_sub(1) as f32 * COLUMN_GAP;
    px(sum + gaps)
}

#[cfg(test)]
pub(super) fn table_right_from_widths(widths: [f32; 6]) -> gpui_kit::Pixels {
    table_right_from_visible(&CommitGraphColumn::DEFAULT_ORDER, widths)
}

pub fn available_table_width_for(viewport_width: f32, visible_count: usize) -> f32 {
    viewport_width - COLUMN_GAP * visible_count.saturating_sub(1) as f32
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn available_table_width(viewport_width: f32) -> f32 {
    available_table_width_for(viewport_width, COLUMN_COUNT)
}

pub(super) fn visible_widths_sum(visible_columns: &[CommitGraphColumn], widths: [f32; 6]) -> f32 {
    visible_columns.iter().map(|col| widths[col.index()]).sum()
}

pub(super) fn resolved_column_widths_for(
    mut widths: [f32; 6],
    visible_columns: &[CommitGraphColumn],
    available_width: f32,
) -> [f32; 6] {
    let description_index = CommitGraphColumn::Description.index();
    let other_width: f32 = visible_columns
        .iter()
        .filter(|&&col| col != CommitGraphColumn::Description)
        .map(|col| widths[col.index()])
        .sum();
    if visible_columns.contains(&CommitGraphColumn::Description) {
        let description_width = if widths[description_index] <= 0.0 {
            available_width - other_width
        } else {
            widths[description_index].min(available_width - other_width)
        }
        .max(CommitGraphColumn::Description.min_width());
        widths[description_index] = description_width;
    }

    // When the viewport narrows (for example after expanding a sidebar while
    // Graph was dragged very wide), temporarily shrink wider columns down to
    // their minimum width—starting with Graph since it scrolls horizontally—so
    // trailing columns like Date, Author, and Hash stay visible.
    let mut overflow = visible_widths_sum(visible_columns, widths) - available_width;
    if overflow > 0.0 {
        for column in [
            CommitGraphColumn::Graph,
            CommitGraphColumn::Ref,
            CommitGraphColumn::Author,
            CommitGraphColumn::Date,
            CommitGraphColumn::Commit,
        ] {
            if overflow <= 0.0 {
                break;
            }
            if !visible_columns.contains(&column) {
                continue;
            }
            let index = column.index();
            let reducible = (widths[index] - column.min_width()).max(0.0);
            let shrink = overflow.min(reducible);
            widths[index] -= shrink;
            overflow -= shrink;
        }
    }
    widths
}

#[cfg(test)]
pub(super) fn resolved_column_widths(widths: [f32; 6], available_width: f32) -> [f32; 6] {
    resolved_column_widths_for(widths, &CommitGraphColumn::DEFAULT_ORDER, available_width)
}

fn paired_resize_column(
    visible_columns: &[CommitGraphColumn],
    column: CommitGraphColumn,
) -> Option<CommitGraphColumn> {
    let pos = visible_columns.iter().position(|&c| c == column)?;
    if let Some(desc_pos) = visible_columns
        .iter()
        .position(|&c| c == CommitGraphColumn::Description)
        && pos < desc_pos
    {
        return Some(CommitGraphColumn::Description);
    }
    visible_columns.get(pos + 1).copied()
}

pub fn resize_column_widths_for(
    mut widths: [f32; 6],
    visible_columns: &[CommitGraphColumn],
    column: CommitGraphColumn,
    delta: f32,
    available_width: f32,
) -> [f32; 6] {
    let automatic_description = widths[CommitGraphColumn::Description.index()] <= 0.0;
    widths = resolved_column_widths_for(widths, visible_columns, available_width);
    let index = column.index();
    let old_width = widths[index];
    let paired_column = paired_resize_column(visible_columns, column);
    let mut minimum_delta = column.min_width() - old_width;
    let mut maximum_delta = column.max_width() - old_width;
    if let Some(paired_column) = paired_column {
        let paired_index = paired_column.index();
        let paired_old_width = widths[paired_index];
        minimum_delta = minimum_delta.max(-(paired_column.max_width() - paired_old_width));
        maximum_delta = maximum_delta.min(-(paired_column.min_width() - paired_old_width));
        let applied = delta.clamp(minimum_delta, maximum_delta);
        widths[index] = old_width + applied;
        widths[paired_index] = paired_old_width - applied;
    } else {
        let other_width: f32 = visible_columns
            .iter()
            .filter(|&&other| other != column)
            .map(|other| widths[other.index()])
            .sum();
        maximum_delta = maximum_delta.min(available_width - other_width - old_width);
        maximum_delta = maximum_delta.max(minimum_delta);
        widths[index] = old_width + delta.clamp(minimum_delta, maximum_delta);
    }
    if automatic_description {
        widths[CommitGraphColumn::Description.index()] = 0.0;
    }
    widths
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn resize_column_widths(
    widths: [f32; 6],
    column: CommitGraphColumn,
    delta: f32,
    available_width: f32,
) -> [f32; 6] {
    resize_column_widths_for(
        widths,
        &CommitGraphColumn::DEFAULT_ORDER,
        column,
        delta,
        available_width,
    )
}

pub fn reset_column_widths_for(
    widths: [f32; 6],
    visible_columns: &[CommitGraphColumn],
    column: CommitGraphColumn,
    available_width: f32,
) -> [f32; 6] {
    let automatic_description = widths[CommitGraphColumn::Description.index()] <= 0.0;
    let mut widths = resolved_column_widths_for(widths, visible_columns, available_width);
    widths = resize_column_widths_for(widths, visible_columns, column, 0.0, available_width);
    if column == CommitGraphColumn::Description {
        widths[column.index()] = 0.0;
        return widths;
    }

    let index = column.index();
    let target = DEFAULT_COLUMN_WIDTHS[index];
    let current = widths[index];
    if let Some(paired_column) = paired_resize_column(visible_columns, column) {
        let paired_index = paired_column.index();
        let paired_current = widths[paired_index];
        let delta = target - current;
        let minimum_delta =
            (column.min_width() - current).max(-(paired_column.max_width() - paired_current));
        let maximum_delta =
            (column.max_width() - current).min(-(paired_column.min_width() - paired_current));
        let applied = delta.clamp(minimum_delta, maximum_delta);
        widths[index] = current + applied;
        widths[paired_index] = paired_current - applied;
    } else {
        widths = resize_column_widths_for(
            widths,
            visible_columns,
            column,
            target - current,
            available_width,
        );
    }
    if automatic_description {
        widths[CommitGraphColumn::Description.index()] = 0.0;
    }
    widths
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn reset_column_widths(
    widths: [f32; 6],
    column: CommitGraphColumn,
    available_width: f32,
) -> [f32; 6] {
    reset_column_widths_for(
        widths,
        &CommitGraphColumn::DEFAULT_ORDER,
        column,
        available_width,
    )
}

#[cfg(test)]
pub(super) fn horizontal_scroll_indicator_geometry(
    viewport_width: gpui_kit::Pixels,
    graph_width: gpui_kit::Pixels,
    offset_x: gpui_kit::Pixels,
) -> (gpui_kit::Pixels, gpui_kit::Pixels) {
    if graph_width <= viewport_width {
        return (px(0.0), viewport_width);
    }
    let graph_width = f32::from(graph_width);
    let viewport_width = f32::from(viewport_width);
    let thumb_width = viewport_width * viewport_width / graph_width;
    let max_offset = graph_width - viewport_width;
    let thumb_left = (-f32::from(offset_x) / max_offset) * (viewport_width - thumb_width);
    (px(thumb_left), px(thumb_width))
}

pub(super) fn visible_lane_range(
    lane_count: usize,
    lane_origin: gpui_kit::Pixels,
    lane_step: gpui_kit::Pixels,
    graph_viewport: Bounds<gpui_kit::Pixels>,
) -> Option<std::ops::RangeInclusive<usize>> {
    if lane_count == 0 || f32::from(lane_step) <= 0.0 {
        return None;
    }
    let step = f32::from(lane_step);
    let margin = step.max(12.0);
    let left_edge = f32::from(graph_viewport.left()) - margin;
    let right_edge = f32::from(graph_viewport.right()) + margin;
    let origin = f32::from(lane_origin);
    let min_lane = ((left_edge - origin) / step).floor().max(0.0) as usize;
    let max_lane_f = ((right_edge - origin) / step).ceil();
    if max_lane_f < 0.0 {
        return None;
    }
    let max_lane = (max_lane_f as usize).min(lane_count - 1);
    (min_lane <= max_lane).then_some(min_lane..=max_lane)
}

pub(super) const GRAPH_NODE_EDGE_GAP: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GraphNodeEdge {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ClampedNodePlacement {
    pub(super) x: gpui_kit::Pixels,
    pub(super) edge: Option<GraphNodeEdge>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) edge_progress: f32,
}

pub(super) fn clamped_graph_node_placement(
    raw_x: gpui_kit::Pixels,
    graph_viewport: Bounds<gpui_kit::Pixels>,
    node_radius: gpui_kit::Pixels,
    lane_step: gpui_kit::Pixels,
) -> ClampedNodePlacement {
    let edge_padding = node_radius + px(GRAPH_NODE_EDGE_GAP);
    let fade_span = f32::from(lane_step).max(1.0);
    if graph_viewport.size.width <= edge_padding * 2.0 {
        let center_x = graph_viewport.center().x;
        let edge = if raw_x < center_x {
            Some(GraphNodeEdge::Left)
        } else if raw_x > center_x {
            Some(GraphNodeEdge::Right)
        } else {
            None
        };
        let dist = f32::from((raw_x - center_x).abs());
        return ClampedNodePlacement {
            x: center_x,
            edge,
            edge_progress: if edge.is_some() {
                (dist / fade_span).clamp(0.0, 1.0)
            } else {
                0.0
            },
        };
    }
    let min_x = graph_viewport.left() + edge_padding;
    let max_x = graph_viewport.right() - edge_padding;
    if raw_x < min_x {
        ClampedNodePlacement {
            x: min_x,
            edge: Some(GraphNodeEdge::Left),
            edge_progress: (f32::from(min_x - raw_x) / fade_span).clamp(0.0, 1.0),
        }
    } else if raw_x > max_x {
        ClampedNodePlacement {
            x: max_x,
            edge: Some(GraphNodeEdge::Right),
            edge_progress: (f32::from(raw_x - max_x) / fade_span).clamp(0.0, 1.0),
        }
    } else {
        ClampedNodePlacement {
            x: raw_x,
            edge: None,
            edge_progress: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct EdgeRailRun {
    pub(super) x: gpui_kit::Pixels,
    pub(super) top: gpui_kit::Pixels,
    pub(super) bottom: gpui_kit::Pixels,
    pub(super) color: gpui_kit::Hsla,
    pub(super) dashed: bool,
}

pub(super) fn push_edge_rail_segment(
    runs: &mut Vec<EdgeRailRun>,
    x: gpui_kit::Pixels,
    top: gpui_kit::Pixels,
    bottom: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    dashed: bool,
) {
    if bottom <= top {
        return;
    }
    if let Some(last) = runs.last_mut()
        && (f32::from(last.x) - f32::from(x)).abs() <= 0.5
        && last.dashed == dashed
        && last.color == color
        && f32::from(top) <= f32::from(last.bottom) + 0.5
        && f32::from(bottom) >= f32::from(last.bottom)
    {
        last.bottom = bottom;
        return;
    }
    runs.push(EdgeRailRun {
        x,
        top,
        bottom,
        color,
        dashed,
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn collect_clamped_edge_rails(
    layout: &GraphLayout,
    row_range: std::ops::Range<usize>,
    graph_viewport: Bounds<gpui_kit::Pixels>,
    graph_metrics: GraphMetrics,
    lane_origin: gpui_kit::Pixels,
    lane_step: gpui_kit::Pixels,
    row_geometry: impl Fn(usize) -> (gpui_kit::Pixels, gpui_kit::Pixels, gpui_kit::Pixels),
    row_opacity: impl Fn(usize) -> f32,
    lane_palette: &[gpui_kit::Hsla; 8],
) -> (Vec<EdgeRailRun>, Vec<EdgeRailRun>) {
    if layout.lane_count == 0 || row_range.start >= row_range.end {
        return (Vec::new(), Vec::new());
    }
    let lane_x = |lane: LaneIndex| lane_origin + lane_step * f32::from(lane);
    let placement_of = |lane: LaneIndex| {
        clamped_graph_node_placement(
            lane_x(lane),
            graph_viewport,
            graph_metrics.node_radius,
            lane_step,
        )
    };
    let max_lane = (layout.lane_count - 1) as LaneIndex;
    let mut left_runs = Vec::new();
    let mut right_runs = Vec::new();

    layout.for_each_visible_through_lanes_with_colors(
        row_range,
        0..=max_lane,
        |index, through_lanes| {
            let row = &layout.rows[index];
            let (top, center, bottom) = row_geometry(index);
            let base_opacity = row_opacity(index);
            let row_placement = placement_of(row.lane);
            let color_for = |color_ix: usize, _progress: f32| {
                lane_color(color_ix, lane_palette).opacity(base_opacity)
            };
            let through_for_edge = |edge: GraphNodeEdge| {
                let mut picked = None;
                for &(lane, color) in through_lanes {
                    let placement = placement_of(lane);
                    if placement.edge == Some(edge) {
                        let candidate = (lane, usize::from(color), placement);
                        match edge {
                            GraphNodeEdge::Left => picked = Some(candidate),
                            GraphNodeEdge::Right => return Some(candidate),
                        }
                    }
                }
                picked
            };
            let list_for_edge = |lanes: &[LaneIndex], edge: GraphNodeEdge| {
                let mut picked = None;
                for &lane in lanes {
                    let placement = placement_of(lane);
                    if placement.edge == Some(edge) {
                        let candidate = (lane, placement);
                        match edge {
                            GraphNodeEdge::Left => picked = Some(candidate),
                            GraphNodeEdge::Right => return Some(candidate),
                        }
                    }
                }
                picked
            };

            for (edge, runs) in [
                (GraphNodeEdge::Left, &mut left_runs),
                (GraphNodeEdge::Right, &mut right_runs),
            ] {
                let through = through_for_edge(edge);
                if row_placement.edge == Some(edge) {
                    let top_segment = if row.incoming_lanes.contains(&row.lane) {
                        Some((
                            row_placement.x,
                            color_for(
                                layout.incoming_lane_color(row, row.lane),
                                row_placement.edge_progress,
                            ),
                            row.dashed_incoming_lanes().contains(&row.lane),
                        ))
                    } else if let Some((lane, placement)) = list_for_edge(&row.incoming_lanes, edge)
                    {
                        Some((
                            row_placement.x,
                            color_for(
                                layout.incoming_lane_color(row, lane),
                                placement.edge_progress,
                            ),
                            row.dashed_incoming_lanes().contains(&lane),
                        ))
                    } else {
                        through.map(|(lane, color_ix, placement)| {
                            (
                                row_placement.x,
                                color_for(color_ix, placement.edge_progress),
                                row.dashed_lanes().contains(&lane),
                            )
                        })
                    };
                    if let Some((x, color, dashed)) = top_segment {
                        push_edge_rail_segment(runs, x, top, center, color, dashed);
                    }

                    let bottom_segment = if row.outgoing_lanes.contains(&row.lane) {
                        Some((
                            row_placement.x,
                            color_for(
                                layout.outgoing_lane_color(row, row.lane),
                                row_placement.edge_progress,
                            ),
                            row.dashed_outgoing_lanes().contains(&row.lane),
                        ))
                    } else if let Some((lane, placement)) = list_for_edge(&row.outgoing_lanes, edge)
                    {
                        Some((
                            row_placement.x,
                            color_for(
                                layout.outgoing_lane_color(row, lane),
                                placement.edge_progress,
                            ),
                            row.dashed_outgoing_lanes().contains(&lane),
                        ))
                    } else {
                        through.map(|(lane, color_ix, placement)| {
                            (
                                row_placement.x,
                                color_for(color_ix, placement.edge_progress),
                                row.dashed_lanes().contains(&lane),
                            )
                        })
                    };
                    if let Some((x, color, dashed)) = bottom_segment {
                        push_edge_rail_segment(runs, x, center, bottom, color, dashed);
                    }
                } else if let Some((lane, color_ix, placement)) = through {
                    push_edge_rail_segment(
                        runs,
                        placement.x,
                        top,
                        bottom,
                        color_for(color_ix, placement.edge_progress),
                        row.dashed_lanes().contains(&lane),
                    );
                }
            }
        },
    );

    (left_runs, right_runs)
}

/// The per-row paint inputs that several passes need to agree on.
#[derive(Clone, Copy)]
pub(super) struct RowVisuals {
    pub(super) highlight: Option<CommitHighlight>,
    pub(super) is_selected: bool,
    pub(super) is_head: bool,
    pub(super) is_hovered: bool,
    pub(super) opacity: f32,
    pub(super) background: gpui_kit::Hsla,
    pub(super) is_search_match: bool,
}

pub(super) fn graph_column_mask(
    viewport: Bounds<gpui_kit::Pixels>,
    graph_left: gpui_kit::Pixels,
    graph_width: gpui_kit::Pixels,
) -> gpui_kit::ContentMask<gpui_kit::Pixels> {
    gpui_kit::ContentMask {
        bounds: Bounds::new(
            point(graph_left, viewport.top()),
            size(graph_width, viewport.size.height),
        ),
    }
}

#[cfg(test)]
pub(super) fn graph_row_mask(
    viewport: Bounds<gpui_kit::Pixels>,
    row: Bounds<gpui_kit::Pixels>,
    graph_left: gpui_kit::Pixels,
    graph_width: gpui_kit::Pixels,
) -> gpui_kit::ContentMask<gpui_kit::Pixels> {
    let column = graph_column_mask(viewport, graph_left, graph_width);
    gpui_kit::ContentMask {
        bounds: column.bounds.intersect(&row),
    }
}

/// A row's top, node centre and bottom, all on the physical pixel grid.
///
/// The lane runs and the per-row bends both derive their y from this, so the
/// two passes cannot disagree about where a row starts or ends.
pub(super) fn graph_row_geometry(
    bounds: Bounds<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    scale_factor: f32,
) -> (gpui_kit::Pixels, gpui_kit::Pixels, gpui_kit::Pixels) {
    let top = px(snap_physical_pixels(
        f32::from(bounds.origin.y),
        scale_factor,
    ));
    let bottom = top + metrics.row_height;
    let center = px(snap_physical_pixels(
        f32::from(top) + f32::from(metrics.row_height) / 2.0,
        scale_factor,
    ));
    (top, center, bottom)
}

/// An open straight run of one lane.
#[derive(Clone, Copy)]
pub(super) struct LaneRun {
    pub(super) x: gpui_kit::Pixels,
    pub(super) color: gpui_kit::Hsla,
    pub(super) top: gpui_kit::Pixels,
    pub(super) bottom: gpui_kit::Pixels,
    /// A stash line: painted as dashes instead of one solid quad.
    pub(super) dashed: bool,
}

/// Merges a lane's straight segments across consecutive rows into single quads.
///
/// The graph is painted a row at a time, so a lane that crosses forty rows used
/// to be painted as forty adjacent quads. Their anti-aliased edges only ever met
/// halfway, and the stacked coverage left a faint seam at every row boundary —
/// visible as a line that flickers or steps while the list scrolls. Extending an
/// open run instead paints the whole span once, so the only edges left are the
/// ones where the graph genuinely bends or a node interrupts it.
pub(super) struct LaneRuns {
    pub(super) base_lane: usize,
    pub(super) runs: Vec<Option<LaneRun>>,
    /// Row index that last touched each lane, used to drop runs the current row
    /// did not extend.
    pub(super) last_row: Vec<usize>,
    /// Whether the lane currently has an entry in `open`, so a run that is
    /// flushed and restarted within one row is not queued twice.
    pub(super) open_flags: Vec<bool>,
    pub(super) open: Vec<usize>,
}

impl LaneRuns {
    #[cfg(test)]
    pub(super) fn new(lane_count: usize) -> Self {
        if lane_count == 0 {
            Self {
                base_lane: 0,
                runs: Vec::new(),
                last_row: Vec::new(),
                open_flags: Vec::new(),
                open: Vec::new(),
            }
        } else {
            Self::new_window(0, lane_count - 1)
        }
    }

    pub(super) fn new_window(min_lane: usize, max_lane: usize) -> Self {
        let len = if max_lane >= min_lane {
            max_lane - min_lane + 1
        } else {
            0
        };
        Self {
            base_lane: min_lane,
            runs: vec![None; len],
            last_row: vec![usize::MAX; len],
            open_flags: vec![false; len],
            open: Vec::new(),
        }
    }

    /// Records one straight segment of `lane` on `row`, growing the open run
    /// when the segment continues it and handing it to `out` otherwise.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push(
        &mut self,
        out: &mut impl FnMut(LaneRun),
        row: usize,
        lane: LaneIndex,
        x: gpui_kit::Pixels,
        color: gpui_kit::Hsla,
        top: gpui_kit::Pixels,
        bottom: gpui_kit::Pixels,
        dashed: bool,
    ) {
        if bottom <= top {
            return;
        }
        let Some(index) = usize::from(lane).checked_sub(self.base_lane) else {
            return;
        };
        if index >= self.runs.len() {
            self.runs.resize(index + 1, None);
            self.last_row.resize(index + 1, usize::MAX);
            self.open_flags.resize(index + 1, false);
        }
        if let Some(run) = self.runs[index].take() {
            // The node's own lane can arrive twice in one row (as a through
            // lane and as the node's connector); the extra segment is already
            // inside the open run.
            if top >= run.top && bottom <= run.bottom {
                self.runs[index] = Some(run);
                return;
            }
            if run.color == color
                && run.dashed == dashed
                && top <= run.bottom
                && bottom >= run.bottom
            {
                self.runs[index] = Some(LaneRun { bottom, ..run });
                self.mark_open(row, index);
                return;
            }
            out(run);
        }
        self.runs[index] = Some(LaneRun {
            x,
            color,
            top,
            bottom,
            dashed,
        });
        self.mark_open(row, index);
    }

    pub(super) fn mark_open(&mut self, row: usize, index: usize) {
        self.last_row[index] = row;
        if !self.open_flags[index] {
            self.open_flags[index] = true;
            self.open.push(index);
        }
    }

    /// Closes every run the row did not extend, so lanes that stop at a row
    /// boundary are painted before the next row starts.
    pub(super) fn end_row(&mut self, row: usize, out: &mut impl FnMut(LaneRun)) {
        let mut kept = 0;
        for cursor in 0..self.open.len() {
            let index = self.open[cursor];
            if self.last_row[index] == row {
                self.open[kept] = index;
                kept += 1;
            } else {
                self.open_flags[index] = false;
                if let Some(run) = self.runs[index].take() {
                    out(run);
                }
            }
        }
        self.open.truncate(kept);
    }

    pub(super) fn finish(&mut self, out: &mut impl FnMut(LaneRun)) {
        for index in std::mem::take(&mut self.open) {
            self.open_flags[index] = false;
            if let Some(run) = self.runs[index].take() {
                out(run);
            }
        }
    }
}

pub(super) fn commit_node_radius(lane_step: gpui_kit::Pixels) -> gpui_kit::Pixels {
    px((f32::from(lane_step) * (8.5 / BASE_LANE_STEP)).max(5.5))
}

#[derive(Clone, Copy)]
pub(super) struct GraphMetrics {
    pub(super) row_height: gpui_kit::Pixels,
    pub(super) curve_height: gpui_kit::Pixels,
    pub(super) curve_width: gpui_kit::Pixels,
    pub(super) line_width: gpui_kit::Pixels,
    pub(super) node_radius: gpui_kit::Pixels,
    /// Dash length of a stash line, which is followed by an equal gap.
    pub(super) dash: gpui_kit::Pixels,
}

impl GraphMetrics {
    pub(super) fn new(row_height: gpui_kit::Pixels, lane_step: gpui_kit::Pixels) -> Self {
        let curve_height = row_height / 3.0;
        let curve_width = lane_step * (6.0 / BASE_LANE_STEP);
        let node_radius = commit_node_radius(lane_step);
        Self {
            row_height,
            curve_height,
            curve_width,
            line_width: px(2.0),
            node_radius,
            dash: DEFAULT_DASH,
        }
    }
}

pub(super) struct CurveBuffers {
    pub(super) color_count: usize,
    pub(super) paths: Vec<Option<gpui_kit::PathBuilder>>,
    pub(super) dashed_paths: Vec<Option<gpui_kit::PathBuilder>>,
}

impl CurveBuffers {
    pub(super) fn new(color_count: usize) -> Self {
        Self {
            color_count,
            paths: Vec::new(),
            dashed_paths: Vec::new(),
        }
    }

    pub(super) fn path_mut(&mut self, color: usize) -> &mut Option<gpui_kit::PathBuilder> {
        if self.paths.is_empty() {
            self.paths.extend((0..self.color_count).map(|_| None));
        }
        if color >= self.paths.len() {
            self.paths
                .extend((0..color + 1 - self.paths.len()).map(|_| None));
        }
        &mut self.paths[color]
    }

    pub(super) fn dashed_path_mut(&mut self, color: usize) -> &mut Option<gpui_kit::PathBuilder> {
        if self.dashed_paths.is_empty() {
            self.dashed_paths
                .extend((0..self.color_count).map(|_| None));
        }
        if color >= self.dashed_paths.len() {
            self.dashed_paths
                .extend((0..color + 1 - self.dashed_paths.len()).map(|_| None));
        }
        &mut self.dashed_paths[color]
    }

    pub(super) fn paint(
        &mut self,
        lane_color: impl Fn(usize) -> gpui_kit::Hsla,
        window: &mut gpui_kit::Window,
    ) {
        for (color, path) in self.paths.iter_mut().enumerate() {
            if let Some(path) = path.take()
                && let Ok(path) = path.build()
            {
                window.paint_path(path, lane_color(color));
            }
        }
        for (color, path) in self.dashed_paths.iter_mut().enumerate() {
            if let Some(path) = path.take()
                && let Ok(path) = path.build()
            {
                window.paint_path(path, lane_color(color));
            }
        }
    }
}

pub(super) fn paint_vertical_line(
    window: &mut gpui_kit::Window,
    x: gpui_kit::Pixels,
    top_y: gpui_kit::Pixels,
    bottom_y: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    width: gpui_kit::Pixels,
) {
    window.paint_quad(fill(
        Bounds::new(point(x - width / 2.0, top_y), size(width, bottom_y - top_y)),
        color,
    ));
}

/// Paints `top..bottom` as a dashed vertical line, keeping the dash rhythm in
/// step with the rest of the column.
pub(super) fn paint_dashed_vertical_line(
    window: &mut gpui_kit::Window,
    x: gpui_kit::Pixels,
    top_y: gpui_kit::Pixels,
    bottom_y: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    width: gpui_kit::Pixels,
    dash: gpui_kit::Pixels,
) {
    if bottom_y <= top_y {
        return;
    }
    for (top, bottom) in dash_spans(f32::from(top_y), f32::from(bottom_y), f32::from(dash)) {
        window.paint_quad(fill(
            Bounds::new(
                point(x - width / 2.0, px(top)),
                size(width, px(bottom - top)),
            ),
            color,
        ));
    }
}

pub(super) fn paint_horizontal_line(
    window: &mut gpui_kit::Window,
    left_x: gpui_kit::Pixels,
    right_x: gpui_kit::Pixels,
    y: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    width: gpui_kit::Pixels,
) {
    window.paint_quad(fill(
        Bounds::new(
            point(left_x, y - width / 2.0),
            size(right_x - left_x, width),
        ),
        color,
    ));
}

pub(super) fn paint_dashed_horizontal_line(
    window: &mut gpui_kit::Window,
    left_x: gpui_kit::Pixels,
    right_x: gpui_kit::Pixels,
    y: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    width: gpui_kit::Pixels,
    dash: gpui_kit::Pixels,
) {
    if right_x <= left_x {
        return;
    }
    for (left, right) in dash_spans(f32::from(left_x), f32::from(right_x), f32::from(dash)) {
        window.paint_quad(fill(
            Bounds::new(
                point(px(left), y - width / 2.0),
                size(px(right - left), width),
            ),
            color,
        ));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Bend {
    pub(super) start: gpui_kit::Point<gpui_kit::Pixels>,
    pub(super) control: gpui_kit::Point<gpui_kit::Pixels>,
    pub(super) end: gpui_kit::Point<gpui_kit::Pixels>,
}

pub(super) fn bend_geometry(
    from: gpui_kit::Point<gpui_kit::Pixels>,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    incoming: bool,
) -> Bend {
    let curve_height = metrics.curve_height.min((to.y - from.y).abs());
    let curve_width = metrics.curve_width.min((to.x - from.x).abs());
    let direction = if to.x >= from.x { 1.0 } else { -1.0 };
    let (start, control, end) = if incoming {
        (
            point(from.x, to.y - curve_height),
            point(from.x, to.y),
            point(from.x + curve_width * direction, to.y),
        )
    } else {
        (
            point(to.x - curve_width * direction, from.y),
            point(to.x, from.y),
            point(to.x, from.y + curve_height),
        )
    };
    Bend {
        start,
        control,
        end,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum BendDraw {
    Skip,
    HorizontalBridge {
        left: gpui_kit::Pixels,
        right: gpui_kit::Pixels,
        y: gpui_kit::Pixels,
    },
    ClippedPath {
        from: gpui_kit::Point<gpui_kit::Pixels>,
        bend: Bend,
        to: gpui_kit::Point<gpui_kit::Pixels>,
    },
}

pub(super) fn plan_bend_draw(
    from: gpui_kit::Point<gpui_kit::Pixels>,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    incoming: bool,
    vis_left: gpui_kit::Pixels,
    vis_right: gpui_kit::Pixels,
) -> BendDraw {
    if from.x == to.x || from.x.max(to.x) < vis_left || from.x.min(to.x) > vis_right {
        return BendDraw::Skip;
    }
    let bend = bend_geometry(from, to, metrics, incoming);
    if incoming {
        let corner_min = from.x.min(bend.end.x);
        let corner_max = from.x.max(bend.end.x);
        if corner_min <= vis_right && corner_max >= vis_left {
            let clamped_to_x = if to.x >= from.x {
                to.x.min(vis_right).max(bend.end.x)
            } else {
                to.x.max(vis_left).min(bend.end.x)
            };
            BendDraw::ClippedPath {
                from,
                bend,
                to: point(clamped_to_x, to.y),
            }
        } else {
            let left = bend.end.x.min(to.x).max(vis_left);
            let right = bend.end.x.max(to.x).min(vis_right);
            if right > left {
                BendDraw::HorizontalBridge {
                    left,
                    right,
                    y: to.y,
                }
            } else {
                BendDraw::Skip
            }
        }
    } else {
        let corner_min = bend.start.x.min(to.x);
        let corner_max = bend.start.x.max(to.x);
        if corner_min <= vis_right && corner_max >= vis_left {
            let clamped_from_x = if from.x <= to.x {
                from.x.max(vis_left).min(bend.start.x)
            } else {
                from.x.min(vis_right).max(bend.start.x)
            };
            BendDraw::ClippedPath {
                from: point(clamped_from_x, from.y),
                bend,
                to,
            }
        } else {
            let left = from.x.min(bend.start.x).max(vis_left);
            let right = from.x.max(bend.start.x).min(vis_right);
            if right > left {
                BendDraw::HorizontalBridge {
                    left,
                    right,
                    y: from.y,
                }
            } else {
                BendDraw::Skip
            }
        }
    }
}

pub(super) fn push_planned_bend(
    curves: &mut CurveBuffers,
    color: usize,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    bend: Bend,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    dashed: bool,
) {
    if dashed {
        let dash = metrics.dash;
        let path = curves.dashed_path_mut(color);
        let path = path.get_or_insert_with(|| gpui_kit::PathBuilder::stroke(metrics.line_width));
        push_dashed_bend(path, from, bend, to, dash);
        return;
    }
    let path = curves.path_mut(color);
    let path = path.get_or_insert_with(|| gpui_kit::PathBuilder::stroke(metrics.line_width));
    path.move_to(from);
    path.line_to(bend.start);
    path.curve_to(bend.end, bend.control);
    path.line_to(to);
}

/// Walks a bend and appends it to `path` as dashes, so a stash line reads as a
/// temporary side branch rather than a regular one.
pub(super) fn push_dashed_bend(
    path: &mut gpui_kit::PathBuilder,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    bend: Bend,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    dash: gpui_kit::Pixels,
) {
    let mut points = Vec::with_capacity(DASH_CURVE_SAMPLES + 3);
    points.push(from);
    points.push(bend.start);
    for step in 1..=DASH_CURVE_SAMPLES {
        let t = step as f32 / DASH_CURVE_SAMPLES as f32;
        points.push(quadratic_point(bend.start, bend.control, bend.end, t));
    }
    points.push(to);
    push_dashed_polyline(path, &points, dash);
}

pub(super) fn quadratic_point(
    start: gpui_kit::Point<gpui_kit::Pixels>,
    control: gpui_kit::Point<gpui_kit::Pixels>,
    end: gpui_kit::Point<gpui_kit::Pixels>,
    t: f32,
) -> gpui_kit::Point<gpui_kit::Pixels> {
    let inverse = 1.0 - t;
    let a = inverse * inverse;
    let b = 2.0 * inverse * t;
    let c = t * t;
    point(
        px(a * f32::from(start.x) + b * f32::from(control.x) + c * f32::from(end.x)),
        px(a * f32::from(start.y) + b * f32::from(control.y) + c * f32::from(end.y)),
    )
}

/// Splits a polyline into dash-length segments, keeping the pattern continuous
/// across the joints so the dashes do not restart at every sample.
pub(super) fn push_dashed_polyline(
    path: &mut gpui_kit::PathBuilder,
    points: &[gpui_kit::Point<gpui_kit::Pixels>],
    dash: gpui_kit::Pixels,
) {
    for (start, end) in dash_polyline(points, dash) {
        path.move_to(start);
        path.line_to(end);
    }
}

/// The painted parts of a dashed polyline: `dash` pixels on, `dash` pixels off.
pub(super) fn dash_polyline(
    points: &[gpui_kit::Point<gpui_kit::Pixels>],
    dash: gpui_kit::Pixels,
) -> Vec<(
    gpui_kit::Point<gpui_kit::Pixels>,
    gpui_kit::Point<gpui_kit::Pixels>,
)> {
    let dash = f32::from(dash);
    let mut segments = Vec::new();
    if dash <= 0.0 {
        return segments;
    }
    let period = dash * 2.0;
    let mut travelled = 0.0;
    for pair in points.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let (dx, dy) = (
            f32::from(end.x) - f32::from(start.x),
            f32::from(end.y) - f32::from(start.y),
        );
        let length = (dx * dx + dy * dy).sqrt();
        if length <= f32::EPSILON {
            continue;
        }
        let mut consumed: f32 = 0.0;
        while consumed < length {
            let phase = (travelled + consumed) % period;
            let step = if phase < dash {
                dash - phase
            } else {
                period - phase
            };
            let next = (consumed + step).min(length);
            if phase < dash {
                let tail = consumed / length;
                let head = next / length;
                segments.push((
                    point(
                        px(f32::from(start.x) + dx * tail),
                        px(f32::from(start.y) + dy * tail),
                    ),
                    point(
                        px(f32::from(start.x) + dx * head),
                        px(f32::from(start.y) + dy * head),
                    ),
                ));
            }
            consumed = next;
        }
        travelled += length;
    }
    // A dash that crosses a joint is emitted once per segment; stitch those
    // pieces back together so one dash stays one dash.
    let mut merged: Vec<_> = Vec::with_capacity(segments.len());
    for (start, end) in segments {
        match merged.last_mut() {
            Some((_, previous_end)) if *previous_end == start => *previous_end = end,
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// The painted spans of a dashed vertical line, in pixels.
pub(super) fn dash_spans(top: f32, bottom: f32, dash: f32) -> Vec<(f32, f32)> {
    let mut spans = Vec::new();
    if dash <= 0.0 || bottom <= top {
        return spans;
    }
    let mut y = top;
    while y < bottom {
        let end = (y + dash).min(bottom);
        spans.push((y, end));
        y = end + dash;
    }
    spans
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn push_bend(
    curves: &mut CurveBuffers,
    color: usize,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    incoming: bool,
) {
    let bend = bend_geometry(from, to, metrics, incoming);
    push_planned_bend(curves, color, from, bend, to, metrics, false);
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn push_incoming_bend(
    curves: &mut CurveBuffers,
    color: usize,
    from_x: gpui_kit::Pixels,
    to_x: gpui_kit::Pixels,
    top_y: gpui_kit::Pixels,
    center_y: gpui_kit::Pixels,
    metrics: GraphMetrics,
) {
    push_bend(
        curves,
        color,
        point(from_x, top_y),
        point(to_x, center_y),
        metrics,
        true,
    );
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn push_outgoing_bend(
    curves: &mut CurveBuffers,
    color: usize,
    from_x: gpui_kit::Pixels,
    to_x: gpui_kit::Pixels,
    center_y: gpui_kit::Pixels,
    bottom_y: gpui_kit::Pixels,
    metrics: GraphMetrics,
) {
    push_bend(
        curves,
        color,
        point(from_x, center_y),
        point(to_x, bottom_y),
        metrics,
        false,
    );
}

pub(super) fn snapped_circle_bounds(
    x: gpui_kit::Pixels,
    y: gpui_kit::Pixels,
    radius: gpui_kit::Pixels,
    scale_factor: f32,
) -> (Bounds<gpui_kit::Pixels>, gpui_kit::Pixels) {
    let cx = px(snap_physical_pixels(f32::from(x), scale_factor));
    let cy = px(snap_physical_pixels(f32::from(y), scale_factor));
    let r = px(snap_physical_pixels(f32::from(radius), scale_factor));
    (
        Bounds::new(point(cx - r, cy - r), size(r * 2.0, r * 2.0)),
        r,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn centered_cap_text_origin(
    center_x: gpui_kit::Pixels,
    center_y: gpui_kit::Pixels,
    text_width: gpui_kit::Pixels,
    ascent: gpui_kit::Pixels,
    descent: gpui_kit::Pixels,
    cap_height: gpui_kit::Pixels,
    line_height: gpui_kit::Pixels,
    scale_factor: f32,
) -> gpui_kit::Point<gpui_kit::Pixels> {
    // `ShapedLine::paint` places the baseline at:
    //   origin.y + (line_height - ascent - descent) / 2 + ascent
    //            = origin.y + (line_height + ascent - descent) / 2
    // Uppercase initials span `[baseline - cap_height, baseline]`, so placing
    // `baseline` at `center_y + cap_height / 2` visually centers the glyph.
    let baseline_y = snap_physical_pixels(
        f32::from(center_y) + f32::from(cap_height) / 2.0,
        scale_factor,
    );
    let baseline_offset_y = (f32::from(line_height) + f32::from(ascent) - f32::from(descent)) / 2.0;
    point(
        center_x - text_width / 2.0,
        px(baseline_y - baseline_offset_y),
    )
}

pub(super) fn paint_circle(
    window: &mut gpui_kit::Window,
    x: gpui_kit::Pixels,
    y: gpui_kit::Pixels,
    radius: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
) {
    let (bounds, radius) = snapped_circle_bounds(x, y, radius, window.scale_factor());
    window.paint_quad(fill(bounds, color).corner_radii(Corners::all(radius)));
}

pub(super) fn paint_dashed_circle(
    window: &mut gpui_kit::Window,
    x: gpui_kit::Pixels,
    y: gpui_kit::Pixels,
    radius: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    stroke_width: gpui_kit::Pixels,
) {
    let r = f32::from(radius);
    let cx_px = f32::from(x);
    let cy_px = f32::from(y);
    let mut builder = gpui_kit::PathBuilder::stroke(stroke_width);
    let dash_count = 8usize;
    let arc_step = std::f32::consts::TAU / dash_count as f32;
    let dash_arc = arc_step * 0.56;
    let sub_steps = 3usize;
    for i in 0..dash_count {
        let start_angle = i as f32 * arc_step;
        let p0 = point(
            px(cx_px + r * start_angle.cos()),
            px(cy_px + r * start_angle.sin()),
        );
        builder.move_to(p0);
        for s in 1..=sub_steps {
            let angle = start_angle + dash_arc * (s as f32 / sub_steps as f32);
            builder.line_to(point(
                px(cx_px + r * angle.cos()),
                px(cy_px + r * angle.sin()),
            ));
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

pub(super) fn refs_inset(rem_size: gpui_kit::Pixels) -> gpui_kit::Pixels {
    rems(REFS_INSET_REMS).to_pixels(rem_size)
}

pub(super) fn snap_physical_pixels(value: f32, scale_factor: f32) -> f32 {
    if !value.is_finite() || !scale_factor.is_finite() || scale_factor <= 0.0 {
        return value;
    }
    (value * scale_factor).round() / scale_factor
}

/// Offset that puts the first painted row on a physical pixel.
///
/// The scroll offset is fractional while a trackpad gesture is in flight, so
/// rows would otherwise land between pixels and every anti-aliased edge would
/// move from frame to frame. Snapping the grid keeps the graph still, and it
/// only ever nudges the content by less than one device pixel.
pub(super) fn snapped_row_offset(
    canvas_top: gpui_kit::Pixels,
    offset_y: gpui_kit::Pixels,
    scale_factor: f32,
) -> gpui_kit::Pixels {
    let grid_top = snap_physical_pixels(f32::from(canvas_top) - f32::from(offset_y), scale_factor);
    canvas_top - px(grid_top)
}

/// Horizontal origin of lane 0, snapped so every lane lands on a whole pixel.
pub(super) fn snapped_lane_origin(left: gpui_kit::Pixels, scale_factor: f32) -> gpui_kit::Pixels {
    px(snap_physical_pixels(
        f32::from(left) + LANE_INSET_LEFT + LANE_INSET_RIGHT,
        scale_factor,
    ))
}

pub(super) fn history_row_bounds(
    canvas_bounds: Bounds<gpui_kit::Pixels>,
    index: usize,
    row_height: gpui_kit::Pixels,
    offset_y: gpui_kit::Pixels,
) -> Bounds<gpui_kit::Pixels> {
    Bounds::new(
        point(
            canvas_bounds.origin.x,
            canvas_bounds.origin.y + row_height * index as f32 - offset_y,
        ),
        size(canvas_bounds.size.width, row_height),
    )
}

pub(super) fn visible_row_range(
    offset_y: gpui_kit::Pixels,
    viewport_height: gpui_kit::Pixels,
    row_height: gpui_kit::Pixels,
    commit_count: usize,
) -> std::ops::Range<usize> {
    if row_height <= px(0.0) || commit_count == 0 {
        return 0..0;
    }
    let first_row = (offset_y.max(px(0.0)) / row_height).floor() as usize;
    let last_row = ((offset_y.max(px(0.0)) + viewport_height) / row_height)
        .ceil()
        .min(commit_count as f32) as usize;
    first_row.min(commit_count)..last_row.max(first_row.min(commit_count))
}

pub(super) fn scrolled_graph_offset(
    current: gpui_kit::Pixels,
    delta: gpui_kit::Pixels,
    max_offset: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    (current + delta).clamp(-max_offset.max(px(0.0)), px(0.0))
}

pub(super) fn commit_at_position(
    position: gpui_kit::Point<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    offset_y: f32,
    row_height: gpui_kit::Pixels,
    commit_count: usize,
) -> Option<usize> {
    if position.x < viewport.left()
        || position.x >= viewport.right()
        || position.y < viewport.top()
        || position.y >= viewport.bottom()
        || row_height <= px(0.0)
        || commit_count == 0
    {
        return None;
    }
    let local_y = f32::from(position.y - viewport.top()) + offset_y.max(0.0);
    let index = (local_y / f32::from(row_height)).floor() as usize;
    (index < commit_count).then_some(index)
}

pub(super) fn column_left_offset(
    visible_columns: &[CommitGraphColumn],
    column_widths: [f32; 6],
    column: CommitGraphColumn,
) -> Option<gpui_kit::Pixels> {
    let pos = visible_columns.iter().position(|&c| c == column)?;
    let preceding: f32 = visible_columns[..pos]
        .iter()
        .map(|col| column_widths[col.index()])
        .sum();
    Some(px(preceding + COLUMN_GAP * pos as f32))
}

pub(super) fn column_text_left_for(
    viewport: Bounds<gpui_kit::Pixels>,
    visible_columns: &[CommitGraphColumn],
    column_widths: [f32; 6],
    column: CommitGraphColumn,
) -> Option<gpui_kit::Pixels> {
    Some(viewport.left() + column_left_offset(visible_columns, column_widths, column)?)
}

pub(super) fn graph_scrollbar_track(
    visible_columns: &[CommitGraphColumn],
    column_widths: [f32; 6],
) -> Option<(gpui_kit::Pixels, gpui_kit::Pixels)> {
    let pos = visible_columns
        .iter()
        .position(|&c| c == CommitGraphColumn::Graph)?;
    let origin = column_left_offset(visible_columns, column_widths, CommitGraphColumn::Graph)?;
    let width = px(column_widths[CommitGraphColumn::Graph.index()]);
    if pos > 0 {
        Some((origin - px(COLUMN_GAP), width + px(COLUMN_GAP)))
    } else {
        Some((origin, width))
    }
}

#[cfg(test)]
pub(super) fn column_text_left(
    viewport: Bounds<gpui_kit::Pixels>,
    column_widths: [f32; 6],
    column: CommitGraphColumn,
) -> gpui_kit::Pixels {
    column_text_left_for(
        viewport,
        &CommitGraphColumn::DEFAULT_ORDER,
        column_widths,
        column,
    )
    .unwrap_or(viewport.left())
}

#[cfg(test)]
mod circle_alignment_tests {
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
                (f32::from(visual_center_y) - f32::from(center_y)).abs()
                    <= 0.5 / scale_factor + 1e-4,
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
}
