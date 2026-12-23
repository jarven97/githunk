use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::document::{
    DiffDocumentFile, DiffFileStatus, DiffSelection, DiffTextAnchor, ExpandDirection, SplitCell,
};
use crate::labels::DiffLabels;
use crate::overlay::{
    DiffDecoration, DiffGutterLane, FileHeaderActionRenderFn, GutterMarkerRenderFn,
    InlineWidgetRenderFn,
};
use crate::types::{
    DiffInlineSlotAnchor, DiffLinePosition, DiffLineRange, DiffMode, DiffSide, DiffTextPosition,
    InlineSlotLayout, LineKind,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, FontWeight, HighlightStyle, Hsla, MouseButton, Pixels,
    SharedString, Window, div, px, relative, rems,
};

use super::code_cell::render_code_viewport;
use super::highlight::build_line_styled_text;
use super::state::NativeDiffState;

pub type HunkActionRenderFn = Rc<dyn Fn(usize, usize, &mut Window, &mut App) -> Option<AnyElement>>;
pub type ExpandContextCallback = Rc<dyn Fn(usize, usize, ExpandDirection, &mut Window, &mut App)>;
pub type FileViewedCallback = Rc<dyn Fn(String, bool, &mut Window, &mut App)>;
pub type LineClickCallback = Rc<dyn Fn(&DiffLinePosition, &mut Window, &mut App)>;
pub type LineHoverCallback = Rc<dyn Fn(Option<&DiffLinePosition>, &mut Window, &mut App)>;
pub type TextHoverCallback = Rc<dyn Fn(Option<&DiffTextPosition>, &mut Window, &mut App)>;
pub type SplitRatioChangeCallback = Rc<dyn Fn(f32, bool, &mut Window, &mut App)>;
pub type GutterAddCommentCallback = Rc<dyn Fn(DiffLineRange, &mut Window, &mut App)>;

pub(crate) type LineKey = (String, DiffSide, usize);
pub(crate) type SearchByLineMap = HashMap<LineKey, Vec<(Range<usize>, Option<Hsla>, bool)>>;
pub(crate) type SyntaxByLineMap = HashMap<LineKey, Vec<(Range<usize>, HighlightStyle)>>;

#[derive(Clone)]
pub(crate) struct NativeDiffRowContext {
    pub state: Entity<NativeDiffState>,
    pub row_height: Pixels,
    pub font_family: SharedString,
    pub font_size: Pixels,
    pub labels: DiffLabels,
    pub colors: ThemeColor,
    pub mode: DiffMode,
    pub horizontal_scroll_x: Pixels,
    pub split_ratio: f32,
    pub line_num_w: Pixels,
    pub show_marker_lane: bool,
    pub inline_slot_layout: InlineSlotLayout,
    pub viewport_width: Pixels,
    pub expansion_lines: usize,
    pub show_add_comment_gutter: bool,
    pub hovered_line: Option<DiffLinePosition>,
    pub selection: Option<DiffSelection>,
    pub text_caret: Option<DiffTextAnchor>,
    pub cursor: Option<DiffLinePosition>,
    pub marker_set: Rc<HashSet<DiffLinePosition>>,
    pub render_gutter_marker: Option<GutterMarkerRenderFn>,
    pub gutter_lanes: Rc<Vec<DiffGutterLane>>,
    pub render_inline_widget: Option<InlineWidgetRenderFn>,
    pub render_file_header_action: Option<FileHeaderActionRenderFn>,
    pub render_hunk_actions: Option<HunkActionRenderFn>,
    pub on_expand_context: Option<ExpandContextCallback>,
    pub on_file_viewed_toggle: Option<FileViewedCallback>,
    pub on_line_click: Option<LineClickCallback>,
    pub on_line_hover: Option<LineHoverCallback>,
    pub on_text_hover: Option<TextHoverCallback>,
    pub decorations: Rc<Vec<DiffDecoration>>,
    pub search_by_line: Rc<SearchByLineMap>,
    pub syntax_by_file_line: Rc<SyntaxByLineMap>,
}

fn line_decoration_bg(pos: &DiffLinePosition, decorations: &[DiffDecoration]) -> Option<Hsla> {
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
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_1p5()
        .bg(colors.background)
        .border_b_1()
        .border_t_1()
        .border_color(colors.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .flex_1()
                .bg(colors.muted.opacity(0.6))
                .cursor_pointer()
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
                    Checkbox::new(ElementId::Name(format!("nd-viewed:{path}").into()))
                        .checked(viewed)
                        .label(ctx.labels.viewed.clone())
                        .on_click(move |checked, window, cx| {
                            let next = *checked;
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
                        }),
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

fn line_bg_and_sign(kind: LineKind, colors: &ThemeColor) -> (Option<Hsla>, &'static str, Hsla) {
    match kind {
        LineKind::Added => (Some(colors.success.opacity(0.11)), "+", colors.success),
        LineKind::Removed => (Some(colors.danger.opacity(0.11)), "-", colors.danger),
        LineKind::Context => (None, " ", colors.muted_foreground),
    }
}

fn word_highlight_bg(kind: LineKind, colors: &ThemeColor) -> Option<Hsla> {
    match kind {
        LineKind::Added => Some(colors.success.opacity(0.28)),
        LineKind::Removed => Some(colors.danger.opacity(0.28)),
        LineKind::Context => None,
    }
}

fn render_gutter_controls(
    pos: &DiffLinePosition,
    ctx: &NativeDiffRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let is_hovered = ctx.hovered_line.as_ref() == Some(pos);
    let has_marker = ctx.marker_set.contains(pos);
    let marker_el = if has_marker {
        ctx.render_gutter_marker
            .as_ref()
            .and_then(|f| f(pos, ctx.row_height, cx))
    } else {
        None
    };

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

    let state_down = ctx.state.clone();
    let pos_down = pos.clone();
    let show_plus = ctx.show_add_comment_gutter && is_hovered && !has_marker;

    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .h_full()
        .children(lane_cells)
        .when(ctx.show_marker_lane, |g| {
            g.child(
                div()
                    .w(ctx.row_height)
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(has_marker, |slot| slot.children(marker_el))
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
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    cx.stop_propagation();
                                    state_down.update(cx, |s, cx| {
                                        s.begin_gutter_drag(pos_down.clone(), cx);
                                    });
                                })
                                .child(Icon::new(AssetIconName::Plus).size_3()),
                        )
                    }),
            )
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_unified_line(
    _row_key: &str,
    seq_ix: usize,
    file: &DiffDocumentFile,
    kind: LineKind,
    old_line: Option<usize>,
    new_line: Option<usize>,
    text: &str,
    word_highlights: &[Range<usize>],
    ctx: &NativeDiffRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let primary_side = match kind {
        LineKind::Removed => DiffSide::Original,
        LineKind::Added | LineKind::Context => DiffSide::Modified,
    };
    let primary_line = match primary_side {
        DiffSide::Original => old_line.or(new_line).unwrap_or(1),
        DiffSide::Modified => new_line.or(old_line).unwrap_or(1),
    };
    let pos = DiffLinePosition::new(file.path.as_str(), primary_side, primary_line);
    let (base_bg, sign, sign_color) = line_bg_and_sign(kind, &ctx.colors);
    let bg = line_decoration_bg(&pos, &ctx.decorations).or(base_bg);
    let lookup_key = (file.path.clone(), primary_side, primary_line);
    let syntax_spans = ctx
        .syntax_by_file_line
        .get(&lookup_key)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let search_spans = ctx
        .search_by_line
        .get(&lookup_key)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let sel_range = ctx
        .selection
        .as_ref()
        .and_then(|sel| sel.selected_byte_range_for_line(&pos, text.len()));
    let has_sel = sel_range.is_some();
    let styled = build_line_styled_text(
        text,
        syntax_spans,
        word_highlights,
        search_spans,
        sel_range,
        word_highlight_bg(kind, &ctx.colors),
        &ctx.colors,
    );

    let gutter_controls = render_gutter_controls(&pos, ctx, window, cx);
    let state_hover = ctx.state.clone();
    let pos_hover = pos.clone();
    let state_move = ctx.state.clone();
    let pos_move = pos.clone();
    let on_line_hover = ctx.on_line_hover.clone();
    let state_ln_down = ctx.state.clone();
    let pos_ln_down = pos.clone();
    let is_cursor = ctx.cursor.as_ref() == Some(&pos);

    let row_id = if let Some(n) = new_line {
        ("new", n.saturating_sub(1))
    } else {
        ("old", old_line.unwrap_or(1).saturating_sub(1))
    };

    div()
        .id(row_id)
        .test_support()
        .relative()
        .w_full()
        .h(ctx.row_height)
        .flex()
        .items_center()
        .when_some(bg, |d, c| d.bg(c))
        .when(is_cursor && bg.is_none(), |d| {
            d.bg(ctx.colors.primary.opacity(0.06))
        })
        .on_hover(move |hovered, window, cx| {
            if *hovered {
                state_hover.update(cx, |s, cx| {
                    if s.is_gutter_dragging() {
                        s.update_gutter_drag(pos_hover.clone(), cx);
                    }
                    if s.is_line_number_dragging() {
                        s.update_line_number_drag(pos_hover.clone(), cx);
                    }
                    s.set_hovered_line(Some(pos_hover.clone()), cx);
                });
                if let Some(cb) = on_line_hover.as_ref() {
                    cb(Some(&pos_hover), window, cx);
                }
            }
        })
        .on_mouse_move(move |event, _, cx| {
            if event.pressed_button == Some(MouseButton::Left) {
                state_move.update(cx, |s, cx| {
                    if s.is_gutter_dragging() {
                        s.update_gutter_drag(pos_move.clone(), cx);
                    }
                    if s.is_line_number_dragging() {
                        s.update_line_number_drag(pos_move.clone(), cx);
                    }
                });
            }
        })
        .child(gutter_controls)
        .child(
            div()
                .id(("line", seq_ix))
                .test_support()
                .w(ctx.line_num_w * 2.0)
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    state_ln_down.update(cx, |s, cx| {
                        s.begin_line_number_drag(pos_ln_down.clone(), cx);
                        s.set_cursor(Some(pos_ln_down.clone()), cx);
                    });
                    let fh = state_ln_down.read(cx).focus_handle().clone();
                    fh.focus(window, cx);
                })
                .child(
                    div()
                        .w(ctx.line_num_w)
                        .pr_1()
                        .text_right()
                        .text_xs()
                        .font_family(ctx.font_family.clone())
                        .text_color(ctx.colors.muted_foreground)
                        .child(old_line.map_or_else(String::new, |n| n.to_string())),
                )
                .child(
                    div()
                        .w(ctx.line_num_w)
                        .pr_1()
                        .text_right()
                        .text_xs()
                        .font_family(ctx.font_family.clone())
                        .text_color(ctx.colors.muted_foreground)
                        .child(new_line.map_or_else(String::new, |n| n.to_string())),
                ),
        )
        .child(
            div()
                .w(px(14.0))
                .flex_shrink_0()
                .text_center()
                .text_xs()
                .font_family(ctx.font_family.clone())
                .text_color(sign_color)
                .child(sign),
        )
        .child(render_code_viewport(
            text,
            styled,
            pos,
            ctx.horizontal_scroll_x,
            has_sel,
            ctx,
            window,
        ))
        .when(is_cursor, |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(2.0))
                    .bg(ctx.colors.primary),
            )
        })
        .into_any_element()
}

pub(crate) fn render_split_line(
    row_key: &str,
    file: &DiffDocumentFile,
    left: Option<&SplitCell>,
    right: Option<&SplitCell>,
    ctx: &NativeDiffRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let left_el = render_split_cell(
        file,
        DiffSide::Original,
        left,
        ctx.horizontal_scroll_x,
        ctx,
        window,
        cx,
    );
    let right_el = render_split_cell(
        file,
        DiffSide::Modified,
        right,
        ctx.horizontal_scroll_x,
        ctx,
        window,
        cx,
    );
    div()
        .id(ElementId::Name(format!("nd-s:{row_key}").into()))
        .w_full()
        .h(ctx.row_height)
        .flex()
        .items_stretch()
        .child(div().w(relative(ctx.split_ratio)).min_w_0().child(left_el))
        .child(div().w(px(1.0)).flex_shrink_0())
        .child(div().flex_1().min_w_0().child(right_el))
        .into_any_element()
}

fn render_split_cell(
    file: &DiffDocumentFile,
    side: DiffSide,
    cell: Option<&SplitCell>,
    scroll_x: Pixels,
    ctx: &NativeDiffRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(cell) = cell else {
        return div()
            .size_full()
            .bg(ctx.colors.muted.opacity(0.32))
            .into_any_element();
    };
    let pos = DiffLinePosition::new(file.path.as_str(), side, cell.line_no);
    let (base_bg, sign, sign_color) = line_bg_and_sign(cell.kind, &ctx.colors);
    let bg = line_decoration_bg(&pos, &ctx.decorations).or(base_bg);
    let lookup_key = (file.path.clone(), side, cell.line_no);
    let syntax_spans = ctx
        .syntax_by_file_line
        .get(&lookup_key)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let search_spans = ctx
        .search_by_line
        .get(&lookup_key)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let sel_range = ctx
        .selection
        .as_ref()
        .and_then(|sel| sel.selected_byte_range_for_line(&pos, cell.text.len()));
    let has_sel = sel_range.is_some();
    let styled = build_line_styled_text(
        cell.text.as_ref(),
        syntax_spans,
        &cell.word_highlights,
        search_spans,
        sel_range,
        word_highlight_bg(cell.kind, &ctx.colors),
        &ctx.colors,
    );

    let gutter_controls = render_gutter_controls(&pos, ctx, window, cx);
    let state_hover = ctx.state.clone();
    let pos_hover = pos.clone();
    let state_move = ctx.state.clone();
    let pos_move = pos.clone();
    let on_line_hover = ctx.on_line_hover.clone();
    let state_ln_down = ctx.state.clone();
    let pos_ln_down = pos.clone();
    let is_cursor = ctx.cursor.as_ref() == Some(&pos);
    let cell_id = match side {
        DiffSide::Original => ("old", cell.line_no.saturating_sub(1)),
        DiffSide::Modified => ("new", cell.line_no.saturating_sub(1)),
    };
    let line_id = match side {
        DiffSide::Original => ("old-line", cell.line_no.saturating_sub(1)),
        DiffSide::Modified => ("line", cell.line_no.saturating_sub(1)),
    };

    div()
        .id(cell_id)
        .test_support()
        .relative()
        .size_full()
        .flex()
        .items_center()
        .min_w_0()
        .when_some(bg, |d, c| d.bg(c))
        .when(is_cursor && bg.is_none(), |d| {
            d.bg(ctx.colors.primary.opacity(0.06))
        })
        .on_hover(move |hovered, window, cx| {
            if *hovered {
                state_hover.update(cx, |s, cx| {
                    if s.is_gutter_dragging() {
                        s.update_gutter_drag(pos_hover.clone(), cx);
                    }
                    if s.is_line_number_dragging() {
                        s.update_line_number_drag(pos_hover.clone(), cx);
                    }
                    s.set_hovered_line(Some(pos_hover.clone()), cx);
                });
                if let Some(cb) = on_line_hover.as_ref() {
                    cb(Some(&pos_hover), window, cx);
                }
            }
        })
        .on_mouse_move(move |event, _, cx| {
            if event.pressed_button == Some(MouseButton::Left) {
                state_move.update(cx, |s, cx| {
                    if s.is_gutter_dragging() {
                        s.update_gutter_drag(pos_move.clone(), cx);
                    }
                    if s.is_line_number_dragging() {
                        s.update_line_number_drag(pos_move.clone(), cx);
                    }
                });
            }
        })
        .child(gutter_controls)
        .child(
            div()
                .id(line_id)
                .test_support()
                .w(ctx.line_num_w)
                .h_full()
                .flex_shrink_0()
                .pr_1()
                .flex()
                .items_center()
                .justify_end()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    state_ln_down.update(cx, |s, cx| {
                        s.begin_line_number_drag(pos_ln_down.clone(), cx);
                        s.set_cursor(Some(pos_ln_down.clone()), cx);
                    });
                    let fh = state_ln_down.read(cx).focus_handle().clone();
                    fh.focus(window, cx);
                })
                .text_xs()
                .font_family(ctx.font_family.clone())
                .text_color(ctx.colors.muted_foreground)
                .child(cell.line_no.to_string()),
        )
        .child(
            div()
                .w(px(14.0))
                .flex_shrink_0()
                .text_center()
                .text_xs()
                .font_family(ctx.font_family.clone())
                .text_color(sign_color)
                .child(sign),
        )
        .child(render_code_viewport(
            cell.text.as_ref(),
            styled,
            pos,
            scroll_x,
            has_sel,
            ctx,
            window,
        ))
        .when(is_cursor, |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(2.0))
                    .bg(ctx.colors.primary),
            )
        })
        .into_any_element()
}
