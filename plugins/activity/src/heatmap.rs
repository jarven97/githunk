use std::rc::Rc;
use std::sync::Arc;

use chrono::{Datelike, NaiveDate};
use gpui_kit::component::{ActiveTheme, ThemeColor, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Corners, Element, ElementId, GlobalElementId, Hitbox, Hsla,
    InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point,
    SharedString, Size, TextAlign, TextRun, Window, deferred, div, fill, point, px, rems, size,
};

use crate::model::{
    ActivityMetric, ActivityWeekStart, HeatmapCell, HeatmapCellKind, HeatmapGrid, HeatmapLevel,
};
use crate::types::ActivityLabels;

gpui_kit::actions!(
    activity_heatmap,
    [
        HeatmapLeft,
        HeatmapRight,
        HeatmapUp,
        HeatmapDown,
        HeatmapHome,
        HeatmapEnd,
        HeatmapSelect,
        HeatmapClear,
    ]
);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeatmapHoverInfo {
    pub week_ix: usize,
    pub day_ix: usize,
    pub anchor: Point<Pixels>,
}

#[derive(Clone, Copy)]
struct HeatmapPalette {
    empty: Hsla,
    empty_border: Hsla,
    levels: [Hsla; 4],
    future: Hsla,
    label: Hsla,
    ring: Hsla,
    hover_border: Hsla,
}

impl HeatmapPalette {
    fn from_theme(colors: &ThemeColor, is_dark: bool) -> Self {
        Self {
            empty: colors.muted.opacity(if is_dark { 0.48 } else { 0.72 }),
            empty_border: colors.border.opacity(0.65),
            levels: [
                colors.success.opacity(if is_dark { 0.30 } else { 0.24 }),
                colors.success.opacity(if is_dark { 0.50 } else { 0.45 }),
                colors.success.opacity(if is_dark { 0.74 } else { 0.70 }),
                colors.success.opacity(0.96),
            ],
            future: colors.muted.opacity(0.18),
            label: colors.muted_foreground,
            ring: colors.ring,
            hover_border: colors.foreground.opacity(0.55),
        }
    }

    fn cell_fill(&self, level: HeatmapLevel, kind: HeatmapCellKind) -> Option<Hsla> {
        match kind {
            HeatmapCellKind::OutOfRange => None,
            HeatmapCellKind::Future => Some(self.future),
            HeatmapCellKind::InRange => Some(match level {
                HeatmapLevel::Zero => self.empty,
                HeatmapLevel::Low => self.levels[0],
                HeatmapLevel::Medium => self.levels[1],
                HeatmapLevel::High => self.levels[2],
                HeatmapLevel::Max => self.levels[3],
            }),
        }
    }
}

pub type HeatmapHoverFn = Rc<dyn Fn(Option<HeatmapHoverInfo>, &mut Window, &mut App)>;
pub type HeatmapSelectFn = Rc<dyn Fn(Option<NaiveDate>, &mut Window, &mut App)>;

#[derive(Clone, Copy)]
pub struct HeatmapGeometry {
    cell: Pixels,
    gap: Pixels,
    gutter_w: Pixels,
    header_h: Pixels,
    label_font_size: Pixels,
}

impl HeatmapGeometry {
    fn from_rem(rem: Pixels) -> Self {
        let r = f32::from(rem);
        let cell = (r * 0.75).round().max(10.0);
        let gap = (r * 0.1875).round().max(2.0);
        let gutter_w = (r * 2.25).round();
        let header_h = (r * 1.25).round();
        let label_font_size = px((r * 0.6875).round().max(9.0));
        Self {
            cell: px(cell),
            gap: px(gap),
            gutter_w: px(gutter_w),
            header_h: px(header_h),
            label_font_size,
        }
    }

    fn grid_size(&self, week_count: usize) -> Size<Pixels> {
        let cols = week_count.max(1) as f32;
        let width =
            self.gutter_w + px(cols * f32::from(self.cell) + (cols - 1.0) * f32::from(self.gap));
        let height = self.header_h + px(7.0 * f32::from(self.cell) + 6.0 * f32::from(self.gap));
        size(width, height)
    }

    fn cell_bounds(&self, origin: Point<Pixels>, week_ix: usize, day_ix: usize) -> Bounds<Pixels> {
        let step = f32::from(self.cell) + f32::from(self.gap);
        let x = (f32::from(origin.x) + f32::from(self.gutter_w) + week_ix as f32 * step).round();
        let y = (f32::from(origin.y) + f32::from(self.header_h) + day_ix as f32 * step).round();
        Bounds::new(point(px(x), px(y)), size(self.cell, self.cell))
    }

    fn hit_test(
        &self,
        origin: Point<Pixels>,
        pos: Point<Pixels>,
        week_count: usize,
    ) -> Option<(usize, usize)> {
        let rel_x = f32::from(pos.x) - (f32::from(origin.x) + f32::from(self.gutter_w));
        let rel_y = f32::from(pos.y) - (f32::from(origin.y) + f32::from(self.header_h));
        if rel_x < 0.0 || rel_y < 0.0 {
            return None;
        }
        let step = f32::from(self.cell) + f32::from(self.gap);
        let week_ix = (rel_x / step).floor() as usize;
        let day_ix = (rel_y / step).floor() as usize;
        if week_ix >= week_count || day_ix >= 7 {
            return None;
        }
        let in_cell_x = rel_x - week_ix as f32 * step;
        let in_cell_y = rel_y - day_ix as f32 * step;
        if in_cell_x <= f32::from(self.cell) && in_cell_y <= f32::from(self.cell) {
            Some((week_ix, day_ix))
        } else {
            None
        }
    }
}

pub struct ActivityHeatmap {
    id: ElementId,
    grid: Arc<HeatmapGrid>,
    selected_date: Option<NaiveDate>,
    focused_cell: Option<(usize, usize)>,
    hovered_cell: Option<(usize, usize)>,
    month_names: [SharedString; 12],
    weekday_short: [SharedString; 7],
    on_hover: HeatmapHoverFn,
    on_select: HeatmapSelectFn,
}

impl ActivityHeatmap {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<ElementId>,
        grid: Arc<HeatmapGrid>,
        selected_date: Option<NaiveDate>,
        focused_cell: Option<(usize, usize)>,
        hovered_cell: Option<(usize, usize)>,
        month_names: [SharedString; 12],
        weekday_short: [SharedString; 7],
        on_hover: HeatmapHoverFn,
        on_select: HeatmapSelectFn,
    ) -> Self {
        Self {
            id: id.into(),
            grid,
            selected_date,
            focused_cell,
            hovered_cell,
            month_names,
            weekday_short,
            on_hover,
            on_select,
        }
    }
}

pub struct HeatmapPrepaintState {
    hitbox: Hitbox,
    geometry: HeatmapGeometry,
}

impl Element for ActivityHeatmap {
    type RequestLayoutState = HeatmapGeometry;
    type PrepaintState = HeatmapPrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let geometry = HeatmapGeometry::from_rem(window.rem_size());
        let total = geometry.grid_size(self.grid.weeks.len());
        let mut style = gpui_kit::Style::default();
        style.size.width = total.width.into();
        style.size.height = total.height.into();
        style.flex_shrink = 0.0;
        let layout_id = window.request_layout(style, [], cx);
        (layout_id, geometry)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        geometry: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = window.insert_hitbox(bounds, gpui_kit::HitboxBehavior::Normal);
        HeatmapPrepaintState {
            hitbox,
            geometry: *geometry,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let geometry = prepaint.geometry;
        let colors = cx.theme().colors;
        let is_dark = cx.theme().mode.is_dark();
        let palette = HeatmapPalette::from_theme(&colors, is_dark);

        let font = window.text_style().font();
        for label in &self.grid.month_labels {
            let month_ix = label.month.saturating_sub(1) as usize;
            let text = self
                .month_names
                .get(month_ix)
                .cloned()
                .unwrap_or_else(|| "".into());
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color: palette.label,
                ..Default::default()
            };
            let shaped = window.text_system().shape_line(
                text,
                geometry.label_font_size,
                std::slice::from_ref(&run),
                None,
            );
            let cell_rect = geometry.cell_bounds(bounds.origin, label.week_ix, 0);
            let _ = shaped.paint(
                point(cell_rect.origin.x, bounds.origin.y),
                geometry.header_h,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        // Weekday labels on rows 1, 3, 5 (accounting for week_start)
        for row_ix in [1_usize, 3, 5] {
            let weekday_pos = match self.grid.week_start {
                ActivityWeekStart::Monday => row_ix,
                ActivityWeekStart::Sunday => (row_ix + 6) % 7,
            };
            let text = self
                .weekday_short
                .get(weekday_pos)
                .cloned()
                .unwrap_or_else(|| "".into());
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color: palette.label,
                ..Default::default()
            };
            let shaped = window.text_system().shape_line(
                text,
                geometry.label_font_size,
                std::slice::from_ref(&run),
                None,
            );
            let cell_rect = geometry.cell_bounds(bounds.origin, 0, row_ix);
            let _ = shaped.paint(
                point(bounds.origin.x, cell_rect.origin.y),
                geometry.cell,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        let radius = px((f32::from(geometry.cell) * 0.22).max(2.0));
        for (week_ix, week) in self.grid.weeks.iter().enumerate() {
            for (day_ix, cell) in week.iter().enumerate() {
                let Some(fill_color) = palette.cell_fill(cell.level, cell.kind) else {
                    continue;
                };
                let cell_bounds = geometry.cell_bounds(bounds.origin, week_ix, day_ix);
                let is_selected =
                    self.selected_date == Some(cell.date) && cell.kind == HeatmapCellKind::InRange;
                let is_focused = self.focused_cell == Some((week_ix, day_ix));
                let is_hovered = self.hovered_cell == Some((week_ix, day_ix))
                    && cell.kind == HeatmapCellKind::InRange;

                let mut quad = fill(cell_bounds, fill_color).corner_radii(Corners::all(radius));
                if is_selected || is_focused {
                    quad.border_widths = gpui_kit::Edges::all(px(1.5));
                    quad.border_color = palette.ring;
                } else if is_hovered {
                    quad.border_widths = gpui_kit::Edges::all(px(1.0));
                    quad.border_color = palette.hover_border;
                } else if cell.kind == HeatmapCellKind::InRange && cell.level == HeatmapLevel::Zero
                {
                    quad.border_widths = gpui_kit::Edges::all(px(1.0));
                    quad.border_color = palette.empty_border;
                }
                window.paint_quad(quad);
            }
        }

        let grid = Arc::clone(&self.grid);
        let origin = bounds.origin;
        let hitbox = prepaint.hitbox.clone();
        let prev_hover = self.hovered_cell;
        let on_hover = Rc::clone(&self.on_hover);
        let on_select = Rc::clone(&self.on_select);
        let selected_date = self.selected_date;

        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != gpui_kit::DispatchPhase::Bubble {
                return;
            }
            if !hitbox.is_hovered(window) {
                if prev_hover.is_some() {
                    on_hover(None, window, cx);
                }
                return;
            }
            let hit = geometry
                .hit_test(origin, event.position, grid.weeks.len())
                .filter(|(w, d)| grid.weeks[*w][*d].kind == HeatmapCellKind::InRange);
            if hit != prev_hover {
                let info = hit.map(|(week_ix, day_ix)| {
                    let cell_bounds = geometry.cell_bounds(origin, week_ix, day_ix);
                    HeatmapHoverInfo {
                        week_ix,
                        day_ix,
                        anchor: point(
                            cell_bounds.origin.x + cell_bounds.size.width / 2.0,
                            cell_bounds.origin.y,
                        ),
                    }
                });
                on_hover(info, window, cx);
            }
        });

        let grid_click = Arc::clone(&self.grid);
        let hitbox_click = prepaint.hitbox.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != gpui_kit::DispatchPhase::Bubble || event.button != MouseButton::Left {
                return;
            }
            if !hitbox_click.is_hovered(window) {
                return;
            }
            if let Some((week_ix, day_ix)) =
                geometry.hit_test(origin, event.position, grid_click.weeks.len())
            {
                let cell = &grid_click.weeks[week_ix][day_ix];
                if cell.kind == HeatmapCellKind::InRange {
                    let next = if selected_date == Some(cell.date) {
                        None
                    } else {
                        Some(cell.date)
                    };
                    on_select(next, window, cx);
                }
            }
        });
    }
}

pub fn render_heatmap_legend(
    thresholds: [u64; 3],
    metric: ActivityMetric,
    labels: &ActivityLabels,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let is_dark = cx.theme().mode.is_dark();
    let palette = HeatmapPalette::from_theme(&colors, is_dark);

    let unit = threshold_unit(metric, labels);
    let items = [
        (HeatmapLevel::Zero, format!("0 {unit}")),
        (HeatmapLevel::Low, format!("1..={} {unit}", thresholds[0])),
        (
            HeatmapLevel::Medium,
            format!("{}..={} {unit}", thresholds[0] + 1, thresholds[1]),
        ),
        (
            HeatmapLevel::High,
            format!("{}..={} {unit}", thresholds[1] + 1, thresholds[2]),
        ),
        (HeatmapLevel::Max, format!("> {} {unit}", thresholds[2])),
    ];

    h_flex()
        .items_center()
        .gap_1p5()
        .text_xs()
        .text_color(colors.muted_foreground)
        .child(labels.heatmap_less.clone())
        .children(items.into_iter().map(|(level, tip)| {
            let fill_color = palette
                .cell_fill(level, HeatmapCellKind::InRange)
                .unwrap_or(palette.empty);
            let level_key: usize = match level {
                HeatmapLevel::Zero => 0,
                HeatmapLevel::Low => 1,
                HeatmapLevel::Medium => 2,
                HeatmapLevel::High => 3,
                HeatmapLevel::Max => 4,
            };
            div()
                .id(("activity-legend", level_key))
                .size(rems(0.75))
                .rounded_xs()
                .bg(fill_color)
                .when(level == HeatmapLevel::Zero, |d| {
                    d.border_1().border_color(palette.empty_border)
                })
                .hoverable_tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
        }))
        .child(labels.heatmap_more.clone())
        .into_any_element()
}

fn threshold_unit(metric: ActivityMetric, labels: &ActivityLabels) -> &str {
    match metric {
        ActivityMetric::Commits => labels.heatmap_unit_commits.as_ref(),
        ActivityMetric::Lines => labels.heatmap_unit_lines.as_ref(),
    }
}

pub fn render_heatmap_hover_popover(
    cell: &HeatmapCell,
    anchor: Point<Pixels>,
    window: &Window,
    metric: ActivityMetric,
    labels: &ActivityLabels,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let viewport = window.viewport_size();
    let max_x = (f32::from(viewport.width) - 260.0).max(12.0);
    let left = (f32::from(anchor.x) - 110.0).clamp(12.0, max_x);
    let place_below = f32::from(anchor.y) < 120.0;
    let top = if place_below {
        f32::from(anchor.y) + 20.0
    } else {
        (f32::from(anchor.y) - 96.0).max(12.0)
    };

    let date_label = format!(
        "{:04}-{:02}-{:02}",
        cell.date.year(),
        cell.date.month(),
        cell.date.day()
    );
    let metric_summary = if cell.commit_count == 0 {
        labels.heatmap_no_commits.to_string()
    } else {
        match metric {
            ActivityMetric::Commits => {
                format!(
                    "{} (+{} / -{})",
                    (labels.format_commits_count)(u64::from(cell.commit_count)),
                    cell.insertions,
                    cell.deletions
                )
            }
            ActivityMetric::Lines => {
                format!(
                    "+{} / -{} ({})",
                    cell.insertions,
                    cell.deletions,
                    (labels.format_commits_count)(u64::from(cell.commit_count))
                )
            }
        }
    };

    deferred(
        div()
            .id("activity-heatmap-hover-popover")
            .occlude()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(rems(15.0))
            .p_2p5()
            .rounded_md()
            .bg(colors.popover)
            .text_color(colors.popover_foreground)
            .border_1()
            .border_color(colors.border)
            .shadow_md()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(date_label),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(metric_summary),
                    )
                    .when(!cell.top_breakdown.is_empty(), |col| {
                        col.child(v_flex().gap_0p5().pt_1().children(
                            cell.top_breakdown.iter().map(|(name, count)| {
                                h_flex()
                                    .justify_between()
                                    .gap_2()
                                    .text_xs()
                                    .child(div().truncate().child(name.clone()))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_color(colors.muted_foreground)
                                            .child(count.to_string()),
                                    )
                            }),
                        ))
                    }),
            ),
    )
    .into_any_element()
}
