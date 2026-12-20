use super::*;

pub(crate) fn commit_node_radius(lane_step: gpui_kit::Pixels) -> gpui_kit::Pixels {
    px((f32::from(lane_step) * (8.5 / BASE_LANE_STEP)).max(5.5))
}

#[derive(Clone, Copy)]
pub(crate) struct GraphMetrics {
    pub(crate) row_height: gpui_kit::Pixels,
    pub(crate) curve_height: gpui_kit::Pixels,
    pub(crate) curve_width: gpui_kit::Pixels,
    pub(crate) line_width: gpui_kit::Pixels,
    pub(crate) node_radius: gpui_kit::Pixels,
    /// Dash length of a stash line, which is followed by an equal gap.
    pub(crate) dash: gpui_kit::Pixels,
}

impl GraphMetrics {
    pub(crate) fn new(row_height: gpui_kit::Pixels, lane_step: gpui_kit::Pixels) -> Self {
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

pub(crate) struct CurveBuffers {
    pub(crate) color_count: usize,
    pub(crate) paths: Vec<Option<gpui_kit::PathBuilder>>,
    pub(crate) dashed_paths: Vec<Option<gpui_kit::PathBuilder>>,
}

impl CurveBuffers {
    pub(crate) fn new(color_count: usize) -> Self {
        Self {
            color_count,
            paths: Vec::new(),
            dashed_paths: Vec::new(),
        }
    }

    pub(crate) fn path_mut(&mut self, color: usize) -> &mut Option<gpui_kit::PathBuilder> {
        if self.paths.is_empty() {
            self.paths.extend((0..self.color_count).map(|_| None));
        }
        if color >= self.paths.len() {
            self.paths
                .extend((0..color + 1 - self.paths.len()).map(|_| None));
        }
        &mut self.paths[color]
    }

    pub(crate) fn dashed_path_mut(&mut self, color: usize) -> &mut Option<gpui_kit::PathBuilder> {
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

    pub(crate) fn paint(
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

pub(crate) fn paint_vertical_line(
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
pub(crate) fn paint_dashed_vertical_line(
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

pub(crate) fn paint_horizontal_line(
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

pub(crate) fn paint_dashed_horizontal_line(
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
pub(crate) struct Bend {
    pub(crate) start: gpui_kit::Point<gpui_kit::Pixels>,
    pub(crate) control: gpui_kit::Point<gpui_kit::Pixels>,
    pub(crate) end: gpui_kit::Point<gpui_kit::Pixels>,
}

pub(crate) fn bend_geometry(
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
pub(crate) enum BendDraw {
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

pub(crate) fn plan_bend_draw(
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

pub(crate) fn push_planned_bend(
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
pub(crate) fn push_dashed_bend(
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

pub(crate) fn quadratic_point(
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
pub(crate) fn push_dashed_polyline(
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
pub(crate) fn dash_polyline(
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
pub(crate) fn dash_spans(top: f32, bottom: f32, dash: f32) -> Vec<(f32, f32)> {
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
pub(crate) fn push_bend(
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
pub(crate) fn push_incoming_bend(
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
pub(crate) fn push_outgoing_bend(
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

pub(crate) fn snapped_circle_bounds(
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
pub(crate) fn centered_cap_text_origin(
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

pub(crate) fn paint_circle(
    window: &mut gpui_kit::Window,
    x: gpui_kit::Pixels,
    y: gpui_kit::Pixels,
    radius: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
) {
    let (bounds, radius) = snapped_circle_bounds(x, y, radius, window.scale_factor());
    window.paint_quad(fill(bounds, color).corner_radii(Corners::all(radius)));
}

pub(crate) fn paint_dashed_circle(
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

pub(crate) fn refs_inset(rem_size: gpui_kit::Pixels) -> gpui_kit::Pixels {
    rems(REFS_INSET_REMS).to_pixels(rem_size)
}

pub(crate) fn snap_physical_pixels(value: f32, scale_factor: f32) -> f32 {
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
pub(crate) fn snapped_row_offset(
    canvas_top: gpui_kit::Pixels,
    offset_y: gpui_kit::Pixels,
    scale_factor: f32,
) -> gpui_kit::Pixels {
    let grid_top = snap_physical_pixels(f32::from(canvas_top) - f32::from(offset_y), scale_factor);
    canvas_top - px(grid_top)
}

/// Horizontal origin of lane 0, snapped so every lane lands on a whole pixel.
pub(crate) fn snapped_lane_origin(left: gpui_kit::Pixels, scale_factor: f32) -> gpui_kit::Pixels {
    px(snap_physical_pixels(
        f32::from(left) + LANE_INSET_LEFT + LANE_INSET_RIGHT,
        scale_factor,
    ))
}

pub(crate) fn history_row_bounds(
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

pub(crate) fn visible_row_range(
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

pub(crate) fn scrolled_graph_offset(
    current: gpui_kit::Pixels,
    delta: gpui_kit::Pixels,
    max_offset: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    (current + delta).clamp(-max_offset.max(px(0.0)), px(0.0))
}

pub(crate) fn commit_at_position(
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

pub(crate) fn column_left_offset(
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

pub(crate) fn column_text_left_for(
    viewport: Bounds<gpui_kit::Pixels>,
    visible_columns: &[CommitGraphColumn],
    column_widths: [f32; 6],
    column: CommitGraphColumn,
) -> Option<gpui_kit::Pixels> {
    Some(viewport.left() + column_left_offset(visible_columns, column_widths, column)?)
}

pub(crate) fn graph_scrollbar_track(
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
pub(crate) fn column_text_left(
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
