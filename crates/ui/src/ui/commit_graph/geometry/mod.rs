mod curves;
pub(super) use curves::*;
#[cfg(test)]
mod tests;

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
