use std::ops::Range;

use crate::document::{DiffDocumentFile, DiffSelection, SplitCell};
use crate::types::{DiffLinePosition, DiffSide, LineKind};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ElementId, MouseButton, Pixels, SharedString, Window, div, px, relative,
};

use super::code_cell::render_code_viewport;
use super::highlight::build_line_styled_text;
pub(crate) use super::row_chrome::NativeDiffRowContext;
pub use super::row_chrome::{
    ExpandContextCallback, FileViewedCallback, GutterAddCommentCallback, HunkActionRenderFn,
    LineClickCallback, LineHoverCallback, SplitRatioChangeCallback, TextHoverCallback,
};
use super::row_chrome::{
    line_bg_and_sign, line_decoration_bg, line_guides, render_annotation_gutter_cell,
    render_gutter_controls, word_highlight_bg,
};

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_unified_line(
    _row_key: &str,
    file_ix: usize,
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
    let line_num_id = match primary_side {
        DiffSide::Original => ("line-old", primary_line.saturating_sub(1)),
        DiffSide::Modified => ("line", primary_line.saturating_sub(1)),
    };
    let _ = seq_ix;
    let (base_bg, sign, sign_color) = line_bg_and_sign(kind, &ctx.colors);
    let bg = line_decoration_bg(&pos, &ctx.decorations).or(base_bg);
    let lookup_key = (file_ix, primary_side, primary_line);
    let syntax_spans = ctx.highlighters.styles_for_line_async(
        file_ix,
        file,
        primary_side,
        primary_line,
        text,
        &ctx.state,
        cx,
    );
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
    let shared_text = if text.is_empty() {
        SharedString::from("")
    } else {
        SharedString::from(text.to_owned())
    };
    let styled = build_line_styled_text(
        shared_text.clone(),
        syntax_spans.as_deref().unwrap_or(&[]),
        word_highlights,
        search_spans,
        sel_range,
        word_highlight_bg(kind, &ctx.colors),
        &ctx.colors,
    );
    let (guides, tab_size) = line_guides(ctx, file_ix, primary_side, primary_line);

    let gutter_controls = render_gutter_controls(&pos, ctx, window, cx);
    let annotation_gutter = render_annotation_gutter_cell(&pos, ctx, cx);
    let is_line_selected =
        matches!(ctx.selection.as_ref(), Some(DiffSelection::Lines(r)) if r.contains(&pos));
    let state_hover = ctx.state.clone();
    let pos_hover = pos.clone();
    let state_move = ctx.state.clone();
    let pos_move = pos.clone();
    let on_line_hover = ctx.on_line_hover.clone();
    let state_ln_down = ctx.state.clone();
    let pos_ln_down = pos.clone();
    let is_cursor = ctx.cursor.as_ref() == Some(&pos);
    let cursor_border_color = ctx.colors.foreground.opacity(0.11);
    let line_num_color = if is_line_selected {
        ctx.colors.primary
    } else if is_cursor || has_sel {
        ctx.colors.foreground
    } else {
        ctx.colors.muted_foreground
    };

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
        .when(is_line_selected, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(ctx.colors.primary.opacity(0.14)),
            )
        })
        .when(!is_line_selected && is_cursor, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_t_1()
                    .border_b_1()
                    .border_color(cursor_border_color),
            )
        })
        .on_hover({
            let notify_hover = ctx.show_add_comment_gutter;
            move |hovered, window, cx| {
                if *hovered {
                    state_hover.update(cx, |s, cx| {
                        if s.is_gutter_dragging() {
                            s.update_gutter_drag(pos_hover.clone(), cx);
                        }
                        if s.is_line_number_dragging() {
                            s.update_line_number_drag(pos_hover.clone(), cx);
                        }
                        s.set_hovered_line_quiet(Some(pos_hover.clone()), notify_hover, cx);
                    });
                    if let Some(cb) = on_line_hover.as_ref() {
                        cb(Some(&pos_hover), window, cx);
                    }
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
        .children(annotation_gutter)
        .child(
            div()
                .id(line_num_id)
                .test_support()
                .w(ctx.unified_line_num_w * 2.0)
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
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
                        .w(ctx.unified_line_num_w)
                        .pl(ctx.line_num_pad_x)
                        .pr(ctx.line_num_pad_x * 0.5)
                        .text_right()
                        .text_size(ctx.font_size)
                        .font_family(ctx.font_family.clone())
                        .text_color(line_num_color)
                        .child(old_line.map_or_else(String::new, |n| n.to_string())),
                )
                .child(
                    div()
                        .w(ctx.unified_line_num_w)
                        .pl(ctx.line_num_pad_x * 0.5)
                        .pr(ctx.line_num_pad_x)
                        .text_right()
                        .text_size(ctx.font_size)
                        .font_family(ctx.font_family.clone())
                        .text_color(line_num_color)
                        .child(new_line.map_or_else(String::new, |n| n.to_string())),
                ),
        )
        .child(
            div()
                .w(px(14.0))
                .flex_shrink_0()
                .text_center()
                .text_size(ctx.font_size)
                .font_family(ctx.font_family.clone())
                .text_color(sign_color)
                .child(sign),
        )
        .child(render_code_viewport(
            shared_text,
            styled,
            pos,
            ctx.horizontal_scroll_x,
            has_sel,
            is_cursor,
            guides,
            tab_size,
            ctx,
            window,
            cx,
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_split_line(
    row_key: &str,
    file_ix: usize,
    file: &DiffDocumentFile,
    left: Option<&SplitCell>,
    right: Option<&SplitCell>,
    ctx: &NativeDiffRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let left_el = render_split_cell(
        file_ix,
        file,
        DiffSide::Original,
        left,
        ctx.horizontal_scroll_x,
        ctx,
        window,
        cx,
    );
    let right_el = render_split_cell(
        file_ix,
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

#[allow(clippy::too_many_arguments)]
fn render_split_cell(
    file_ix: usize,
    file: &DiffDocumentFile,
    side: DiffSide,
    cell: Option<&SplitCell>,
    scroll_x: Pixels,
    ctx: &NativeDiffRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(cell) = cell else {
        let state_spacer = ctx.state.clone();
        return div()
            .size_full()
            .bg(ctx.colors.muted.opacity(0.32))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if !state_spacer.read(cx).is_editable() {
                    return;
                }
                cx.stop_propagation();
                state_spacer.update(cx, |s, cx| {
                    s.focus_editable_side(side, None, None, cx);
                });
                let fh = state_spacer.read(cx).focus_handle().clone();
                fh.focus(window, cx);
            })
            .into_any_element();
    };
    let pos = DiffLinePosition::new(file.path.as_str(), side, cell.line_no);
    let (base_bg, sign, sign_color) = line_bg_and_sign(cell.kind, &ctx.colors);
    let bg = line_decoration_bg(&pos, &ctx.decorations).or(base_bg);
    let lookup_key = (file_ix, side, cell.line_no);
    let syntax_spans = ctx.highlighters.styles_for_line_async(
        file_ix,
        file,
        side,
        cell.line_no,
        cell.text.as_ref(),
        &ctx.state,
        cx,
    );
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
    let shared_text = if cell.text.is_empty() {
        SharedString::from("")
    } else {
        SharedString::from(cell.text.as_ref().to_owned())
    };
    let styled = build_line_styled_text(
        shared_text.clone(),
        syntax_spans.as_deref().unwrap_or(&[]),
        &cell.word_highlights,
        search_spans,
        sel_range,
        word_highlight_bg(cell.kind, &ctx.colors),
        &ctx.colors,
    );
    let (guides, tab_size) = line_guides(ctx, file_ix, side, cell.line_no);

    let gutter_controls = render_gutter_controls(&pos, ctx, window, cx);
    let annotation_gutter = render_annotation_gutter_cell(&pos, ctx, cx);
    let is_line_selected =
        matches!(ctx.selection.as_ref(), Some(DiffSelection::Lines(r)) if r.contains(&pos));
    let state_hover = ctx.state.clone();
    let pos_hover = pos.clone();
    let state_move = ctx.state.clone();
    let pos_move = pos.clone();
    let on_line_hover = ctx.on_line_hover.clone();
    let state_ln_down = ctx.state.clone();
    let pos_ln_down = pos.clone();
    let is_cursor = ctx.cursor.as_ref() == Some(&pos);
    let cursor_border_color = ctx.colors.foreground.opacity(0.11);
    let line_num_color = if is_line_selected {
        ctx.colors.primary
    } else if is_cursor || has_sel {
        ctx.colors.foreground
    } else {
        ctx.colors.muted_foreground
    };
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
        .when(is_line_selected, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(ctx.colors.primary.opacity(0.14)),
            )
        })
        .when(!is_line_selected && is_cursor, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_t_1()
                    .border_b_1()
                    .border_color(cursor_border_color),
            )
        })
        .on_hover({
            let notify_hover = ctx.show_add_comment_gutter;
            move |hovered, window, cx| {
                if *hovered {
                    state_hover.update(cx, |s, cx| {
                        if s.is_gutter_dragging() {
                            s.update_gutter_drag(pos_hover.clone(), cx);
                        }
                        if s.is_line_number_dragging() {
                            s.update_line_number_drag(pos_hover.clone(), cx);
                        }
                        s.set_hovered_line_quiet(Some(pos_hover.clone()), notify_hover, cx);
                    });
                    if let Some(cb) = on_line_hover.as_ref() {
                        cb(Some(&pos_hover), window, cx);
                    }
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
        .children(annotation_gutter)
        .child(
            div()
                .id(line_id)
                .test_support()
                .w(ctx.line_num_w)
                .h_full()
                .flex_shrink_0()
                .px(ctx.line_num_pad_x)
                .flex()
                .items_center()
                .justify_end()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    state_ln_down.update(cx, |s, cx| {
                        s.begin_line_number_drag(pos_ln_down.clone(), cx);
                        s.set_cursor(Some(pos_ln_down.clone()), cx);
                    });
                    let fh = state_ln_down.read(cx).focus_handle().clone();
                    fh.focus(window, cx);
                })
                .text_size(ctx.font_size)
                .font_family(ctx.font_family.clone())
                .text_color(line_num_color)
                .child(cell.line_no.to_string()),
        )
        .child(
            div()
                .w(px(14.0))
                .flex_shrink_0()
                .text_center()
                .text_size(ctx.font_size)
                .font_family(ctx.font_family.clone())
                .text_color(sign_color)
                .child(sign),
        )
        .child(render_code_viewport(
            shared_text,
            styled,
            pos,
            scroll_x,
            has_sel,
            is_cursor,
            guides,
            tab_size,
            ctx,
            window,
            cx,
        ))
        .into_any_element()
}
