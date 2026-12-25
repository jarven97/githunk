use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ThemeColor;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, MouseButton, SharedString, UniformListScrollHandle, div, px, relative};
use std::ops::Range;
use std::rc::Rc;

use super::*;

pub(super) struct ConflictOverviewMarker {
    start_row: usize,
    end_row: usize,
    resolved: bool,
}

pub(super) fn extract_side_overview_markers(
    rows: &[SideDisplayRow],
    hunk_choices: &[ConflictHunkChoice],
) -> Vec<ConflictOverviewMarker> {
    let mut markers = Vec::new();
    let mut current: Option<ConflictOverviewMarker> = None;
    for (ix, row) in rows.iter().enumerate() {
        match row {
            SideDisplayRow::HunkHeader { hunk_index, .. } => {
                if let Some(m) = current.take() {
                    markers.push(m);
                }
                let resolved = hunk_choices
                    .get(*hunk_index)
                    .is_some_and(|c| c.is_resolved());
                current = Some(ConflictOverviewMarker {
                    start_row: ix,
                    end_row: ix + 1,
                    resolved,
                });
            }
            SideDisplayRow::BaseHeader
            | SideDisplayRow::BaseEmpty
            | SideDisplayRow::BaseLine { .. }
            | SideDisplayRow::HunkEmpty { .. }
            | SideDisplayRow::HunkLine { .. } => {
                if let Some(m) = current.as_mut() {
                    m.end_row = ix + 1;
                }
            }
            SideDisplayRow::CommonLine { .. } => {
                if let Some(m) = current.take() {
                    markers.push(m);
                }
            }
        }
    }
    if let Some(m) = current.take() {
        markers.push(m);
    }
    markers
}

pub(super) fn extract_inline_overview_markers(
    rows: &[InlineDisplayRow],
) -> Vec<ConflictOverviewMarker> {
    let mut markers = Vec::new();
    let mut current: Option<ConflictOverviewMarker> = None;
    for (ix, row) in rows.iter().enumerate() {
        match row {
            InlineDisplayRow::HunkHeader { choice, .. } => {
                if let Some(m) = current.take() {
                    markers.push(m);
                }
                current = Some(ConflictOverviewMarker {
                    start_row: ix,
                    end_row: ix + 1,
                    resolved: choice.is_resolved(),
                });
            }
            InlineDisplayRow::CommonLine { .. } => {
                if let Some(m) = current.take() {
                    markers.push(m);
                }
            }
            InlineDisplayRow::SectionLabel { .. }
            | InlineDisplayRow::CurrentLine { .. }
            | InlineDisplayRow::BaseLine { .. }
            | InlineDisplayRow::IncomingLine { .. }
            | InlineDisplayRow::ResolvedLine { .. }
            | InlineDisplayRow::EmptyNote { .. } => {
                if let Some(m) = current.as_mut() {
                    m.end_row = ix + 1;
                }
            }
        }
    }
    if let Some(m) = current.take() {
        markers.push(m);
    }
    markers
}

pub(super) fn render_conflict_overview_strip(
    selector: &'static str,
    total_rows: usize,
    markers: &[ConflictOverviewMarker],
    scroll_handle: UniformListScrollHandle,
    colors: ThemeColor,
) -> Option<AnyElement> {
    if total_rows == 0 || markers.is_empty() {
        return None;
    }
    let denom = total_rows as f32;
    Some(
        div()
            .debug_selector(move || selector.into())
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(4.0))
            .w(px(6.0))
            .children(markers.iter().map(|marker| {
                let top_frac = (marker.start_row as f32 / denom).clamp(0.0, 1.0);
                let height_frac = (marker.end_row.saturating_sub(marker.start_row).max(1) as f32
                    / denom)
                    .clamp(0.0, (1.0 - top_frac).max(0.0));
                let color = if marker.resolved {
                    colors.success
                } else {
                    colors.warning
                };
                let scroll = scroll_handle.clone();
                let jump_row = marker.start_row;
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(relative(top_frac))
                    .h(relative(height_frac))
                    .min_h(px(3.0))
                    .rounded_xs()
                    .bg(color.opacity(crate::overview::DIFF_OVERVIEW_MARKER_OPACITY))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        scroll.scroll_to_item(jump_row, gpui_kit::ScrollStrategy::Center);
                    })
            }))
            .into_any_element(),
    )
}

pub(super) fn extract_word_at_offset(text: &str, byte_offset: usize) -> Option<(usize, String)> {
    if text.is_empty() {
        return None;
    }
    let clamped = byte_offset.min(text.len());
    let mut anchor = clamped;
    while anchor > 0 && !text.is_char_boundary(anchor) {
        anchor -= 1;
    }
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let mut cursor = None;
    if anchor < text.len()
        && let Some(ch) = text[anchor..].chars().next()
        && is_word(ch)
    {
        cursor = Some(anchor);
    } else if anchor > 0
        && let Some((prev_ix, ch)) = text[..anchor].char_indices().next_back()
        && is_word(ch)
    {
        cursor = Some(prev_ix);
    }
    let idx = cursor?;
    let mut start = idx;
    for (i, ch) in text[..idx].char_indices().rev() {
        if is_word(ch) {
            start = i;
        } else {
            break;
        }
    }
    let mut end = idx;
    for (i, ch) in text[idx..].char_indices() {
        if is_word(ch) {
            end = idx + i + ch.len_utf8();
        } else {
            break;
        }
    }
    let word = &text[start..end];
    (!word.is_empty()).then(|| (start, word.to_owned()))
}

pub(super) fn line_syntax_highlights(
    text: &str,
    byte_range: Option<&Range<usize>>,
    highlighter: Option<&gpui_kit::component::highlighter::SyntaxHighlighter>,
    highlight_theme: &gpui_kit::component::highlighter::HighlightTheme,
) -> Vec<(Range<usize>, gpui_kit::HighlightStyle)> {
    let (Some(hl), Some(range)) = (highlighter, byte_range) else {
        return Vec::new();
    };
    if text.is_empty() {
        return Vec::new();
    }
    let line_start = range.start;
    let content_len = text.len();
    hl.styles(range, highlight_theme)
        .into_iter()
        .filter_map(|(r, style)| {
            let start = r.start.saturating_sub(line_start);
            let end = r.end.saturating_sub(line_start);
            (start < end
                && end <= content_len
                && text.is_char_boundary(start)
                && text.is_char_boundary(end))
            .then_some((start..end, style))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_code_line(
    row_id: (&'static str, usize),
    side: ConflictSide,
    line_no: usize,
    hunk_index: Option<usize>,
    text: &SharedString,
    byte_range: Option<&Range<usize>>,
    guides: crate::indent_guides::RowGuides,
    is_cursor: bool,
    bg: Option<gpui_kit::Hsla>,
    accent_bar: Option<gpui_kit::Hsla>,
    search_spans: Option<&[(Range<usize>, Option<gpui_kit::Hsla>)]>,
    on_click_line: Option<&ConflictLineClickCallback>,
    on_select_word: Option<&ConflictWordSelectCallback>,
    on_line_context_menu: Option<&ConflictLineContextMenuCallback>,
    style: &CodeLineStyle<'_>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> AnyElement {
    let syntax_spans = line_syntax_highlights(
        text.as_str(),
        byte_range,
        style.highlighter,
        style.highlight_theme,
    );
    let row_ix = row_id.1;
    let sel_pane = style.selection_pane;
    let sel_range =
        style
            .selection
            .borrow()
            .selected_byte_range_for_row(sel_pane, row_ix, text.len());
    let has_sel = sel_range.as_ref().is_some_and(|r| !r.is_empty());
    let search_tuples: Vec<(Range<usize>, Option<gpui_kit::Hsla>, bool)> = search_spans
        .map(|spans| {
            spans
                .iter()
                .map(|(span, span_bg)| (span.clone(), *span_bg, false))
                .collect()
        })
        .unwrap_or_default();
    let code_el: AnyElement = crate::highlight::build_line_styled_text(
        text.as_str(),
        &syntax_spans,
        &[],
        &search_tuples,
        sel_range,
        None,
        &style.colors,
    )
    .into_any_element();

    let left_pad = crate::viewport::CONFLICT_CODE_LEFT_PAD;
    let indent_step = style.space_width * style.indent_tab_size as f32;
    let guide_els: Vec<AnyElement> = if indent_step > px(0.0) {
        (0..guides.count)
            .map(|level| {
                let is_active = guides.active == Some(level);
                let color = if is_active {
                    style.colors.muted_foreground.opacity(0.6)
                } else {
                    style.colors.border.opacity(0.85)
                };
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(left_pad + indent_step * level as f32)
                    .w(px(1.0))
                    .bg(color)
                    .into_any_element()
            })
            .collect()
    } else {
        Vec::new()
    };

    let caret_el = if style.caret_visible
        && !has_sel
        && let Some((c_side, c_line, c_byte)) = style.caret_position
        && c_side == side
        && c_line == line_no
    {
        let caret_x = if text.is_empty() || c_byte == 0 {
            px(0.0)
        } else {
            let mut clamped = c_byte.min(text.len());
            while clamped > 0 && !text.is_char_boundary(clamped) {
                clamped -= 1;
            }
            if clamped == 0 {
                px(0.0)
            } else {
                gpui_kit::Window::text_system(window)
                    .shape_line(
                        text.clone(),
                        style.font_size,
                        &[gpui_kit::TextRun {
                            len: text.len(),
                            font: gpui_kit::Font {
                                family: style.font_family.clone(),
                                ..Default::default()
                            },
                            color: style.colors.foreground,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    )
                    .x_for_index(clamped)
            }
        };
        Some(
            div()
                .debug_selector(|| "conflict-text-caret".into())
                .absolute()
                .left(left_pad + caret_x)
                .top(px(1.0))
                .bottom(px(1.0))
                .w(px(1.0))
                .bg(style.colors.foreground),
        )
    } else {
        None
    };

    let fold_ranges = style.fold_ranges;
    let is_foldable = fold_ranges.is_some_and(|f| f.is_foldable(line_no));
    let is_folded = is_foldable && style.folded_lines.borrow().contains(&(side, line_no));
    let show_fold_chevron = is_foldable && (is_folded || style.gutter_hovered);
    let fold_lane_el: AnyElement = if show_fold_chevron {
        let folded_lines = Rc::clone(&style.folded_lines);
        let on_redraw = style.on_redraw.cloned();
        let tooltip = if is_folded {
            crate::t!("diff.unfold_block").to_string()
        } else {
            crate::t!("diff.fold_block").to_string()
        };
        div()
            .id((row_id.0, row_id.1.wrapping_add(3_000_000)))
            .debug_selector(|| "conflict-fold-toggle".into())
            .w(crate::viewport::FOLD_LANE_WIDTH)
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(style.colors.muted_foreground)
            .hover(|el| el.text_color(style.colors.foreground))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                {
                    let mut set = folded_lines.borrow_mut();
                    let key = (side, line_no);
                    if !set.remove(&key) {
                        set.insert(key);
                    }
                }
                if let Some(cb) = on_redraw.as_ref() {
                    cb(cx);
                } else {
                    window.refresh();
                }
            })
            .child(
                gpui_kit::component::Icon::new(if is_folded {
                    gpui_kit::assets::IconName::ChevronRight
                } else {
                    gpui_kit::assets::IconName::ChevronDown
                })
                .size_3(),
            )
            .into_any_element()
    } else {
        div()
            .w(crate::viewport::FOLD_LANE_WIDTH)
            .h_full()
            .flex_shrink_0()
            .into_any_element()
    };
    let fold_pill_el = is_folded.then(|| {
        let folded_lines = Rc::clone(&style.folded_lines);
        let on_redraw = style.on_redraw.cloned();
        let tip = crate::t!("diff.unfold_block").to_string();
        div()
            .id((row_id.0, row_id.1.wrapping_add(4_000_000)))
            .debug_selector(|| "conflict-fold-placeholder".into())
            .ml_1p5()
            .px_1p5()
            .rounded_xs()
            .bg(style.colors.muted)
            .text_color(style.colors.muted_foreground)
            .hover(|el| el.text_color(style.colors.foreground))
            .text_xs()
            .cursor_pointer()
            .flex_shrink_0()
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                folded_lines.borrow_mut().remove(&(side, line_no));
                if let Some(cb) = on_redraw.as_ref() {
                    cb(cx);
                } else {
                    window.refresh();
                }
            })
            .child("···")
    });

    let code_text = div()
        .id((row_id.0, row_id.1.wrapping_add(1_000_000)))
        .relative()
        .flex_1()
        .h_full()
        .flex()
        .items_center()
        .pl(left_pad)
        .pr_1p5()
        .whitespace_nowrap()
        .text_color(style.colors.foreground)
        .children(guide_els)
        .cursor_text()
        .on_mouse_down(MouseButton::Left, {
            let text_for_click = text.clone();
            let font_family = style.font_family.clone();
            let font_size = style.font_size;
            let text_color = style.colors.foreground;
            let on_click = on_click_line.cloned();
            let on_word = on_select_word.cloned();
            let pane_origin_x = Rc::clone(&style.pane_origin_x);
            let horizontal_scroll = style.horizontal_scroll.clone();
            let caret_state = Rc::clone(&style.caret_state);
            let selection = Rc::clone(&style.selection);
            let focus_handle = style.focus_handle.cloned();
            let on_redraw = style.on_redraw.cloned();
            let gutter_offset =
                style.line_number_width + crate::viewport::FOLD_LANE_WIDTH + left_pad;
            move |event, window, cx| {
                let scroll_x = (-horizontal_scroll.offset().x).max(px(0.0));
                let local_x = (event.position.x - pane_origin_x.get() + scroll_x - gutter_offset)
                    .max(px(0.0));
                let byte_ix = if text_for_click.is_empty() {
                    0
                } else {
                    let shaped = window.text_system().shape_line(
                        text_for_click.clone(),
                        font_size,
                        &[gpui_kit::TextRun {
                            len: text_for_click.len(),
                            font: gpui_kit::Font {
                                family: font_family.clone(),
                                ..Default::default()
                            },
                            color: text_color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    );
                    shaped.closest_index_for_x(local_x)
                };
                if let Some(fh) = focus_handle.as_ref() {
                    fh.focus(window, cx);
                }
                let focused = focus_handle
                    .as_ref()
                    .map(|fh| fh.is_focused(window))
                    .unwrap_or(false);
                if event.click_count >= 3 {
                    selection
                        .borrow_mut()
                        .begin_line_drag(sel_pane, row_ix, text_for_click.len());
                    ConflictCaretState::place(
                        &caret_state,
                        side,
                        line_no,
                        byte_ix,
                        focused,
                        focus_handle.as_ref(),
                        window,
                        cx,
                        on_redraw.as_ref(),
                    );
                    cx.stop_propagation();
                    return;
                }
                if event.click_count == 2 {
                    let wr = crate::document::word_range(text_for_click.as_str(), byte_ix)
                        .unwrap_or(0..text_for_click.len());
                    selection.borrow_mut().begin_word_drag(sel_pane, row_ix, wr);
                    ConflictCaretState::place(
                        &caret_state,
                        side,
                        line_no,
                        byte_ix,
                        focused,
                        focus_handle.as_ref(),
                        window,
                        cx,
                        on_redraw.as_ref(),
                    );
                    if let Some(cb) = on_click.as_ref() {
                        cb(side, line_no, window, cx);
                    }
                    if let Some(word_cb) = on_word.as_ref()
                        && !text_for_click.is_empty()
                        && let Some((word_start, word)) =
                            extract_word_at_offset(text_for_click.as_str(), byte_ix)
                    {
                        word_cb(side, line_no, word_start, word, window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                selection.borrow_mut().begin_char_drag(
                    sel_pane,
                    row_ix,
                    byte_ix,
                    event.modifiers.shift,
                );
                ConflictCaretState::place(
                    &caret_state,
                    side,
                    line_no,
                    byte_ix,
                    focused,
                    focus_handle.as_ref(),
                    window,
                    cx,
                    on_redraw.as_ref(),
                );
                if !event.modifiers.shift {
                    if let Some(cb) = on_click.as_ref() {
                        cb(side, line_no, window, cx);
                    }
                    if let Some(word_cb) = on_word.as_ref()
                        && !text_for_click.is_empty()
                        && let Some((word_start, word)) =
                            extract_word_at_offset(text_for_click.as_str(), byte_ix)
                    {
                        word_cb(side, line_no, word_start, word, window, cx);
                    }
                }
            }
        })
        .on_mouse_move({
            let text_for_move = text.clone();
            let font_family = style.font_family.clone();
            let font_size = style.font_size;
            let text_color = style.colors.foreground;
            let pane_origin_x = Rc::clone(&style.pane_origin_x);
            let horizontal_scroll = style.horizontal_scroll.clone();
            let selection = Rc::clone(&style.selection);
            let on_redraw = style.on_redraw.cloned();
            let gutter_offset =
                style.line_number_width + crate::viewport::FOLD_LANE_WIDTH + left_pad;
            move |event, window, cx| {
                if event.pressed_button != Some(MouseButton::Left)
                    || !selection.borrow().is_dragging()
                {
                    return;
                }
                let scroll_x = (-horizontal_scroll.offset().x).max(px(0.0));
                let local_x = (event.position.x - pane_origin_x.get() + scroll_x - gutter_offset)
                    .max(px(0.0));
                let byte_ix = if text_for_move.is_empty() {
                    0
                } else {
                    let shaped = window.text_system().shape_line(
                        text_for_move.clone(),
                        font_size,
                        &[gpui_kit::TextRun {
                            len: text_for_move.len(),
                            font: gpui_kit::Font {
                                family: font_family.clone(),
                                ..Default::default()
                            },
                            color: text_color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    );
                    shaped.closest_index_for_x(local_x)
                };
                if selection.borrow_mut().update_drag(
                    sel_pane,
                    row_ix,
                    byte_ix,
                    text_for_move.as_str(),
                ) {
                    if let Some(cb) = on_redraw.as_ref() {
                        cb(cx);
                    } else {
                        window.refresh();
                    }
                }
            }
        })
        .child(code_el)
        .children(fold_pill_el)
        .when(is_cursor, |el| {
            let trailing = style
                .render_line_trailing
                .and_then(|f| f(side, line_no, style.row_height, window, cx));
            el.when_some(trailing, |el, trailing_el| {
                el.child(div().pl_8().flex_shrink_0().child(trailing_el))
            })
        })
        .children(caret_el);

    let effective_bar = accent_bar;
    let cursor_border_color = style.colors.foreground.opacity(0.11);

    let line_text_for_menu = text.to_string();
    let row = div()
        .id(row_id)
        .test_support()
        .when(is_cursor, |row| {
            row.debug_selector(|| "conflict-cursor-row".into())
        })
        .relative()
        .w_full()
        .h(style.row_height)
        .flex_shrink_0()
        .flex()
        .items_center()
        .when_some(bg, |row, bg| row.bg(bg))
        .when(is_cursor, |row| {
            row.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_t_1()
                    .border_b_1()
                    .border_color(cursor_border_color),
            )
        })
        .font_family(style.font_family.clone())
        .text_size(style.font_size)
        .line_height(style.row_height)
        .child(
            div()
                .id((row_id.0, row_id.1.wrapping_add(2_000_000)))
                .w(style.line_number_width)
                .h_full()
                .flex_shrink_0()
                .px(crate::viewport::LINE_NUMBER_PAD_X)
                .flex()
                .items_center()
                .justify_end()
                .text_color(if is_cursor {
                    style.colors.foreground
                } else {
                    style.colors.muted_foreground
                })
                .when_some(on_click_line.cloned(), |el, cb| {
                    let selection = Rc::clone(&style.selection);
                    let on_redraw = style.on_redraw.cloned();
                    el.cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            if selection.borrow_mut().clear_if_non_empty() {
                                if let Some(redraw) = on_redraw.as_ref() {
                                    redraw(cx);
                                } else {
                                    window.refresh();
                                }
                            }
                            cb(side, line_no, window, cx);
                        })
                })
                .child(line_no.to_string()),
        )
        .child(fold_lane_el)
        .child(code_text)
        .when_some(effective_bar, |row, color| {
            row.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(3.0))
                    .bg(color),
            )
        });
    if let Some(build_menu) = on_line_context_menu.cloned() {
        use gpui_kit::component::menu::ContextMenuExt as _;
        let line_text = line_text_for_menu;
        row.context_menu(move |menu, window, cx| {
            build_menu(
                side,
                line_no,
                line_text.clone(),
                hunk_index,
                menu,
                window,
                cx,
            )
        })
        .occlude(true)
        .into_any_element()
    } else {
        row.into_any_element()
    }
}
