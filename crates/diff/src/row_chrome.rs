use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use crate::document::{
    DiffFileStatus, DiffSelection, DiffTextAnchor, ExpandDirection, ProjectedDiff,
};
use crate::highlight::PreparedDiffHighlighters;
use crate::indent_guides::RowGuides;
use crate::labels::DiffLabels;
use crate::overlay::{
    DiffDecoration, DiffGutterLane, FileHeaderActionRenderFn, GutterMarkerRenderFn,
    InlineWidgetRenderFn, LineTrailingRenderFn,
};
use crate::types::{
    DiffInlineSlotAnchor, DiffLinePosition, DiffLineRange, DiffMode, DiffSide, DiffTextPosition,
    InlineSlotLayout, LineKind,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, FontWeight, Hsla, MouseButton, Pixels, SharedString,
    Window, div, px, relative, rems,
};

use super::state::NativeDiffState;

pub type HunkActionRenderFn = Rc<dyn Fn(usize, usize, &mut Window, &mut App) -> Option<AnyElement>>;
pub type ExpandContextCallback = Rc<dyn Fn(usize, usize, ExpandDirection, &mut Window, &mut App)>;
pub type FileViewedCallback = Rc<dyn Fn(String, bool, &mut Window, &mut App)>;
pub type LineClickCallback = Rc<dyn Fn(&DiffLinePosition, &mut Window, &mut App)>;
pub type LineHoverCallback = Rc<dyn Fn(Option<&DiffLinePosition>, &mut Window, &mut App)>;
pub type TextHoverCallback = Rc<dyn Fn(Option<&DiffTextPosition>, &mut Window, &mut App)>;
pub type SplitRatioChangeCallback = Rc<dyn Fn(f32, bool, &mut Window, &mut App)>;
pub type GutterAddCommentCallback = Rc<dyn Fn(DiffLineRange, &mut Window, &mut App)>;

pub(crate) type LineKey = (usize, DiffSide, usize);
pub(crate) type SearchByLineMap = HashMap<LineKey, Vec<(Range<usize>, Option<Hsla>, bool)>>;

pub(crate) const ANNOTATION_GUTTER_WIDTH: Pixels = px(20.0);

#[derive(Clone)]
pub(crate) struct NativeDiffRowContext {
    pub state: Entity<NativeDiffState>,
    pub row_height: Pixels,
    pub font_family: SharedString,
    pub font_size: Pixels,
    pub space_width: Pixels,
    pub labels: DiffLabels,
    pub colors: ThemeColor,
    pub mode: DiffMode,
    pub horizontal_scroll_x: Pixels,
    pub split_ratio: f32,
    pub line_num_w: Pixels,
    pub unified_line_num_w: Pixels,
    pub annotation_gutter_w: Pixels,
    pub line_num_pad_x: Pixels,
    pub is_gutter_dragging: bool,
    pub is_text_dragging: bool,
    pub inline_slot_layout: InlineSlotLayout,
    pub viewport_width: Pixels,
    pub expansion_lines: usize,
    pub show_add_comment_gutter: bool,
    pub hovered_line: Option<DiffLinePosition>,
    pub selection: Option<DiffSelection>,
    pub text_caret: Option<DiffTextAnchor>,
    pub caret_visible: bool,
    pub cursor: Option<DiffLinePosition>,
    pub marker_set: Rc<HashSet<DiffLinePosition>>,
    pub render_gutter_marker: Option<GutterMarkerRenderFn>,
    pub gutter_lanes: Rc<Vec<DiffGutterLane>>,
    pub render_inline_widget: Option<InlineWidgetRenderFn>,
    pub render_file_header_action: Option<FileHeaderActionRenderFn>,
    pub render_line_trailing: Option<LineTrailingRenderFn>,
    pub render_hunk_actions: Option<HunkActionRenderFn>,
    pub on_expand_context: Option<ExpandContextCallback>,
    pub on_file_viewed_toggle: Option<FileViewedCallback>,
    pub on_line_click: Option<LineClickCallback>,
    pub on_line_hover: Option<LineHoverCallback>,
    pub on_text_hover: Option<TextHoverCallback>,
    pub decorations: Rc<Vec<DiffDecoration>>,
    pub search_by_line: Rc<SearchByLineMap>,
    pub highlighters: PreparedDiffHighlighters,
    pub shaped_line_cache: Rc<std::cell::RefCell<crate::code_cell::ShapedLineCache>>,
    pub projected: Arc<ProjectedDiff>,
    pub active_guide_block: Option<(usize, DiffSide, usize, Range<usize>)>,
}

pub(crate) fn line_guides(
    ctx: &NativeDiffRowContext,
    file_ix: usize,
    side: DiffSide,
    line_no: usize,
) -> (RowGuides, usize) {
    let Some(meta) = ctx.projected.side_indents.get(&(file_ix, side)) else {
        return (RowGuides::default(), 4);
    };
    let active = ctx
        .active_guide_block
        .as_ref()
        .and_then(|(f_ix, s, level, range)| {
            (*f_ix == file_ix && *s == side).then_some((*level, range))
        });
    (meta.guides_for_line(line_no, active), meta.tab_size)
}

pub(crate) fn line_decoration_bg(
    pos: &DiffLinePosition,
    decorations: &[DiffDecoration],
) -> Option<Hsla> {
    decorations
        .iter()
        .rev()
        .find(|d| d.range().contains(pos))
        .and_then(DiffDecoration::background)
}

fn status_badge_meta(status: DiffFileStatus, colors: &ThemeColor) -> (&'static str, Hsla) {
    match status {
        DiffFileStatus::Added => ("A", colors.success),
        DiffFileStatus::Modified => ("M", colors.warning),
        DiffFileStatus::Deleted => ("D", colors.danger),
        DiffFileStatus::Renamed => ("R", colors.info),
        DiffFileStatus::Copied => ("C", colors.info),
        DiffFileStatus::Conflicted => ("U", colors.danger),
        DiffFileStatus::Unchanged => ("·", colors.muted_foreground),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_file_header(
    row_key: &str,
    path: &str,
    old_path: Option<&str>,
    status: DiffFileStatus,
    added: u32,
    removed: u32,
    viewed: bool,
    collapsed: bool,
    show_top_border: bool,
    ctx: &NativeDiffRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = ctx.colors;
    let (badge, badge_color) = status_badge_meta(status, &colors);
    let label = if let Some(old) = old_path {
        format!("{old} → {path}")
    } else {
        path.to_owned()
    };
    let state_toggle = ctx.state.clone();
    let path_toggle = path.to_owned();
    let state_viewed = ctx.state.clone();
    let path_viewed = path.to_owned();
    let on_viewed = ctx.on_file_viewed_toggle.clone();
    let extra_actions = ctx
        .render_file_header_action
        .as_ref()
        .and_then(|f| f(path, window, cx));

    div()
        .id(ElementId::Name(format!("nd-fh:{row_key}").into()))
        .debug_selector(|| "file-header".into())
        .w_full()
        .h(crate::viewport::FILE_HEADER_ROW_HEIGHT)
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .bg(colors.background)
        .border_b_1()
        .when(show_top_border, |el| el.border_t_1())
        .border_color(colors.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .flex_1()
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    state_toggle.update(cx, |s, cx| {
                        s.toggle_file_collapsed(&path_toggle, cx);
                    });
                })
                .child(
                    Icon::new(if collapsed {
                        AssetIconName::ChevronRight
                    } else {
                        AssetIconName::ChevronDown
                    })
                    .size_3p5()
                    .text_color(colors.muted_foreground),
                )
                .child(Tag::new().text_color(badge_color).child(badge))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_family(ctx.font_family.clone())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(label),
                )
                .when(added > 0, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_family(ctx.font_family.clone())
                            .text_color(colors.success)
                            .child(format!("+{added}")),
                    )
                })
                .when(removed > 0, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_family(ctx.font_family.clone())
                            .text_color(colors.danger)
                            .child(format!("-{removed}")),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .children(extra_actions)
                .child(
                    div()
                        .id(ElementId::Name(format!("nd-viewed:{path}").into()))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            let next = !viewed;
                            state_viewed.update(cx, |s, cx| {
                                if s.document()
                                    .file(&path_viewed)
                                    .is_some_and(|f| f.viewed != next)
                                {
                                    s.toggle_file_viewed(&path_viewed, cx);
                                }
                            });
                            if let Some(cb) = on_viewed.as_ref() {
                                cb(path_viewed.clone(), next, window, cx);
                            }
                        })
                        .child(
                            div()
                                .size(px(14.0))
                                .flex_shrink_0()
                                .rounded_sm()
                                .border_1()
                                .border_color(if viewed {
                                    colors.primary
                                } else {
                                    colors.border
                                })
                                .bg(if viewed {
                                    colors.primary
                                } else {
                                    colors.background
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(viewed, |box_el| {
                                    box_el.child(
                                        Icon::new(AssetIconName::Check)
                                            .size(px(10.0))
                                            .text_color(colors.primary_foreground),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .line_height(rems(1.0))
                                .text_color(if viewed {
                                    colors.foreground
                                } else {
                                    colors.muted_foreground
                                })
                                .child(ctx.labels.viewed.clone()),
                        ),
                ),
        )
        .into_any_element()
}

pub(crate) fn render_hunk_header(
    row_key: &str,
    file_ix: usize,
    hunk_ix: usize,
    header: &str,
    ctx: &NativeDiffRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let actions = ctx
        .render_hunk_actions
        .as_ref()
        .and_then(|f| f(file_ix, hunk_ix, window, cx));
    div()
        .id(ElementId::Name(format!("nd-hh:{row_key}").into()))
        .w_full()
        .h(ctx.row_height)
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .bg(ctx.colors.background)
        .border_b_1()
        .border_color(ctx.colors.border.opacity(0.5))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .size_full()
                .px_3()
                .bg(ctx.colors.info.opacity(0.08))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_family(ctx.font_family.clone())
                        .text_color(ctx.colors.muted_foreground)
                        .child(header.to_owned()),
                )
                .children(actions),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_collapsed_context(
    row_key: &str,
    file_ix: usize,
    gap_ix: usize,
    hunk_fold: Option<(usize, usize, usize)>,
    hidden_lines: usize,
    can_expand_up: bool,
    can_expand_down: bool,
    ctx: &NativeDiffRowContext,
) -> AnyElement {
    let step = hidden_lines.min(ctx.expansion_lines.max(1));
    let make_btn = |id_suffix: &str, label: String, direction: ExpandDirection| {
        let state = ctx.state.clone();
        let on_expand = ctx.on_expand_context.clone();
        Button::new(ElementId::Name(
            format!("nd-exp:{row_key}:{id_suffix}").into(),
        ))
        .label(label)
        .ghost()
        .xsmall()
        .on_click(move |_, window, cx| {
            if let Some((hunk_ix, fold_start, total_foldable)) = hunk_fold {
                state.update(cx, |s, cx| {
                    s.expand_in_hunk_fold(
                        file_ix,
                        hunk_ix,
                        fold_start,
                        total_foldable,
                        direction,
                        cx,
                    );
                });
            } else if let Some(cb) = on_expand.as_ref() {
                cb(file_ix, gap_ix, direction, window, cx);
            } else {
                state.update(cx, |s, cx| {
                    s.expand_context(file_ix, gap_ix, direction, cx);
                });
            }
        })
    };

    div()
        .id(ElementId::Name(format!("nd-gap:{row_key}").into()))
        .debug_selector(|| "diff-collapsed-context".into())
        .w_full()
        .h(ctx.row_height)
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .bg(ctx.colors.background)
        .border_b_1()
        .border_color(ctx.colors.border.opacity(0.4))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .size_full()
                .px_3()
                .bg(ctx.colors.muted.opacity(0.45))
                .when(can_expand_up, |row| {
                    row.child(make_btn(
                        "up",
                        (ctx.labels.expand_up)(step).to_string(),
                        ExpandDirection::Up(step),
                    ))
                })
                .child(make_btn(
                    "all",
                    (ctx.labels.expand_all)(hidden_lines).to_string(),
                    ExpandDirection::All,
                ))
                .when(can_expand_down, |row| {
                    row.child(make_btn(
                        "down",
                        (ctx.labels.expand_down)(step).to_string(),
                        ExpandDirection::Down(step),
                    ))
                }),
        )
        .into_any_element()
}

pub(crate) fn render_notice_row(
    row_key: &str,
    is_binary: bool,
    is_large: bool,
    ctx: &NativeDiffRowContext,
) -> AnyElement {
    let msg = if is_binary {
        ctx.labels.binary_file.to_string()
    } else if is_large {
        ctx.labels.large_file.to_string()
    } else {
        String::new()
    };
    div()
        .id(ElementId::Name(format!("nd-notice:{row_key}").into()))
        .debug_selector(|| "diff-notice-row".into())
        .w_full()
        .bg(ctx.colors.background)
        .px_4()
        .py_3()
        .text_xs()
        .text_color(ctx.colors.muted_foreground)
        .child(msg)
        .into_any_element()
}

pub(crate) fn render_inline_widget_row(
    row_key: &str,
    anchor: &DiffInlineSlotAnchor,
    ctx: &NativeDiffRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let body = ctx
        .render_inline_widget
        .as_ref()
        .and_then(|f| f(anchor, window, cx));

    if ctx.mode == DiffMode::Split
        && ctx.inline_slot_layout == InlineSlotLayout::SideAligned
        && let Some(pos) = anchor.position()
    {
        let pane_w = match pos.side() {
            DiffSide::Original => ctx.viewport_width * ctx.split_ratio,
            DiffSide::Modified => ctx.viewport_width * (1.0 - ctx.split_ratio),
        };
        if ctx.viewport_width <= px(1.0) || pane_w >= px(340.0) {
            let side = pos.side();
            let selector = format!("diff-inline-slot-{}", side.as_str());
            let card_el = div()
                .debug_selector(move || selector.clone())
                .px_2()
                .py_1()
                .min_w_0()
                .children(body)
                .into_any_element();
            let empty_el = div().min_w_0().into_any_element();
            let (left_el, right_el) = match side {
                DiffSide::Original => (card_el, empty_el),
                DiffSide::Modified => (empty_el, card_el),
            };
            return div()
                .id(ElementId::Name(format!("nd-inline:{row_key}").into()))
                .w_full()
                .flex()
                .items_stretch()
                .border_b_1()
                .border_color(ctx.colors.border.opacity(0.6))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().w(relative(ctx.split_ratio)).min_w_0().child(left_el))
                .child(div().w(px(1.0)).flex_shrink_0())
                .child(div().flex_1().min_w_0().child(right_el))
                .into_any_element();
        }
    }

    div()
        .id(ElementId::Name(format!("nd-inline:{row_key}").into()))
        .debug_selector(|| "diff-inline-slot-full".into())
        .w_full()
        .px_3()
        .py_1()
        .bg(ctx.colors.background)
        .border_b_1()
        .border_color(ctx.colors.border.opacity(0.6))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(body)
        .into_any_element()
}

pub(crate) fn line_bg_and_sign(
    kind: LineKind,
    colors: &ThemeColor,
) -> (Option<Hsla>, &'static str, Hsla) {
    match kind {
        LineKind::Added => (Some(colors.success.opacity(0.11)), "+", colors.success),
        LineKind::Removed => (Some(colors.danger.opacity(0.11)), "-", colors.danger),
        LineKind::Context => (None, " ", colors.muted_foreground),
    }
}

pub(crate) fn word_highlight_bg(kind: LineKind, colors: &ThemeColor) -> Option<Hsla> {
    match kind {
        LineKind::Added => Some(colors.success.opacity(0.32)),
        LineKind::Removed => Some(colors.danger.opacity(0.32)),
        LineKind::Context => None,
    }
}

pub(crate) fn render_gutter_controls(
    pos: &DiffLinePosition,
    ctx: &NativeDiffRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut lane_cells = Vec::with_capacity(ctx.gutter_lanes.len());
    for lane in ctx.gutter_lanes.iter() {
        let cell = (lane.render_cell)(pos, ctx.row_height, window, cx);
        lane_cells.push(
            div()
                .w(lane.width)
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .children(cell),
        );
    }

    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .h_full()
        .children(lane_cells)
        .into_any_element()
}

/// Renders the dedicated leading annotation gutter cell to the LEFT of line
/// numbers so comment bubbles and brackets never overlap the `+/-` sign column.
pub(crate) fn render_annotation_gutter_cell(
    pos: &DiffLinePosition,
    ctx: &NativeDiffRowContext,
    cx: &mut App,
) -> Option<AnyElement> {
    if ctx.annotation_gutter_w <= px(0.0) {
        return None;
    }
    let is_hovered = ctx.hovered_line.as_ref() == Some(pos);
    let has_marker = ctx.marker_set.contains(pos);
    let marker_el = if has_marker {
        ctx.render_gutter_marker
            .as_ref()
            .and_then(|f| f(pos, ctx.row_height, cx))
    } else {
        None
    };
    let show_plus = ctx.show_add_comment_gutter
        && is_hovered
        && !has_marker
        && !ctx.is_gutter_dragging
        && !ctx.is_text_dragging;

    let state_down = ctx.state.clone();
    let pos_down = pos.clone();
    Some(
        div()
            .w(ctx.annotation_gutter_w)
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .when_some(marker_el, |slot, el| slot.child(el))
            .when(show_plus, |slot| {
                slot.child(
                    div()
                        .id(ElementId::Name(
                            format!(
                                "nd-plus:{}:{}:{}",
                                pos.path(),
                                pos.side().as_str(),
                                pos.line()
                            )
                            .into(),
                        ))
                        .size(rems(1.0))
                        .rounded_xs()
                        .bg(ctx.colors.primary)
                        .text_color(ctx.colors.primary_foreground)
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                            cx.stop_propagation();
                            let shift = event.modifiers.shift;
                            state_down.update(cx, |s, cx| {
                                if shift {
                                    let anchor = s
                                        .selected_lines()
                                        .filter(|r| {
                                            r.path() == pos_down.path()
                                                && r.side() == pos_down.side()
                                        })
                                        .map(|r| {
                                            DiffLinePosition::new(
                                                r.path(),
                                                r.side(),
                                                r.start().min(r.end()),
                                            )
                                        })
                                        .or_else(|| {
                                            s.cursor()
                                                .filter(|c| {
                                                    c.path() == pos_down.path()
                                                        && c.side() == pos_down.side()
                                                })
                                                .cloned()
                                        });
                                    if let Some(anchor) = anchor {
                                        s.begin_gutter_drag_range(anchor, pos_down.clone(), cx);
                                        return;
                                    }
                                }
                                s.begin_gutter_drag(pos_down.clone(), cx);
                            });
                        })
                        .child(Icon::new(AssetIconName::Plus).size_3()),
                )
            })
            .into_any_element(),
    )
}

/// Intercepts child `window.request_autoscroll(...)` requests inside `gpui::list`
/// rows and defers scrolling to the next tick via `ListState::scroll_by`.
///
/// Works around GPUI 0.3.0's `Window::transact` not rolling back `window.a11y`
/// when `List::prepaint_items` retries prepaint on an autoscroll `Err(ListOffset)`,
/// which otherwise panics with `Duplicate a11y node id` in debug builds and
/// drops a11y nodes in release builds.
pub(crate) struct ListRowAutoscrollGuard {
    child: AnyElement,
    list_state: gpui_kit::ListState,
    state: gpui_kit::WeakEntity<NativeDiffState>,
}

impl ListRowAutoscrollGuard {
    pub(crate) fn new(
        child: AnyElement,
        list_state: gpui_kit::ListState,
        state: gpui_kit::WeakEntity<NativeDiffState>,
    ) -> Self {
        Self {
            child,
            list_state,
            state,
        }
    }
}

impl gpui_kit::Element for ListRowAutoscrollGuard {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&gpui_kit::GlobalElementId>,
        _inspector_id: Option<&gpui_kit::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui_kit::LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&gpui_kit::GlobalElementId>,
        _inspector_id: Option<&gpui_kit::InspectorElementId>,
        _bounds: gpui_kit::Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.child.prepaint(window, cx);
        let Some(autoscroll_bounds) = window.take_autoscroll() else {
            return;
        };
        let viewport = window.content_mask().bounds;
        if viewport.size.height <= px(0.0) {
            return;
        }
        let delta = if autoscroll_bounds.top() < viewport.top()
            && autoscroll_bounds.bottom() > viewport.bottom()
        {
            px(0.0)
        } else if autoscroll_bounds.top() < viewport.top() {
            autoscroll_bounds.top() - viewport.top()
        } else if autoscroll_bounds.bottom() > viewport.bottom() {
            autoscroll_bounds.bottom() - viewport.bottom()
        } else {
            px(0.0)
        };
        if delta.abs() > px(0.5) {
            let list_state = self.list_state.clone();
            let state = self.state.clone();
            cx.defer(move |cx| {
                let before = list_state.logical_scroll_top();
                list_state.scroll_by(delta);
                if list_state.logical_scroll_top() != before {
                    let _ = state.update(cx, |_, cx| cx.notify());
                }
            });
        }
    }

    fn paint(
        &mut self,
        _id: Option<&gpui_kit::GlobalElementId>,
        _inspector_id: Option<&gpui_kit::InspectorElementId>,
        _bounds: gpui_kit::Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
