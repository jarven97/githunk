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
                    .bg(color.opacity(crate::ui::diff_viewer::DIFF_OVERVIEW_MARKER_OPACITY))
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
    is_cursor: bool,
    bg: Option<gpui_kit::Hsla>,
    accent_bar: Option<gpui_kit::Hsla>,
    search_spans: Option<&[(Range<usize>, Option<gpui_kit::Hsla>)]>,
    on_click_line: Option<&ConflictLineClickCallback>,
    on_select_word: Option<&ConflictWordSelectCallback>,
    on_line_context_menu: Option<&ConflictLineContextMenuCallback>,
    style: &CodeLineStyle<'_>,
) -> AnyElement {
    let mut highlights = line_syntax_highlights(
        text.as_str(),
        byte_range,
        style.highlighter,
        style.highlight_theme,
    );
    if let Some(spans) = search_spans {
        let content_len = text.len();
        for (span, span_bg) in spans {
            let start = span.start.min(content_len);
            let end = span.end.min(content_len);
            if start < end && text.is_char_boundary(start) && text.is_char_boundary(end) {
                highlights.push((
                    start..end,
                    gpui_kit::HighlightStyle {
                        background_color: Some(
                            span_bg.unwrap_or_else(|| style.colors.warning.opacity(0.45)),
                        ),
                        ..Default::default()
                    },
                ));
            }
        }
    }

    let code_el: AnyElement = if text.is_empty() {
        " ".into_any_element()
    } else if highlights.is_empty() {
        text.clone().into_any_element()
    } else {
        gpui_kit::StyledText::new(text.clone())
            .with_highlights(highlights)
            .into_any_element()
    };

    let code_text = div()
        .id((row_id.0, row_id.1.wrapping_add(1_000_000)))
        .flex_1()
        .px_1p5()
        .whitespace_nowrap()
        .text_color(style.colors.foreground)
        .when(on_click_line.is_some() || on_select_word.is_some(), |d| {
            let text_for_click = text.clone();
            let font_family = style.font_family.clone();
            let font_size = style.font_size;
            let text_color = style.colors.foreground;
            let on_click = on_click_line.cloned();
            let on_word = on_select_word.cloned();
            let pane_origin_x = Rc::clone(&style.pane_origin_x);
            let horizontal_scroll = style.horizontal_scroll.clone();
            let gutter_offset = style.line_number_width + px(3.0) + px(6.0);
            d.cursor_text()
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    if let Some(cb) = on_click.as_ref() {
                        cb(side, line_no, window, cx);
                    }
                    if let Some(word_cb) = on_word.as_ref()
                        && !text_for_click.is_empty()
                    {
                        let scroll_x = (-horizontal_scroll.offset().x).max(px(0.0));
                        let local_x = (event.position.x - pane_origin_x.get() + scroll_x
                            - gutter_offset)
                            .max(px(0.0));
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
                        let byte_ix = shaped.closest_index_for_x(local_x);
                        if let Some((word_start, word)) =
                            extract_word_at_offset(text_for_click.as_str(), byte_ix)
                        {
                            word_cb(side, line_no, word_start, word, window, cx);
                        }
                    }
                })
        })
        .child(code_el);

    let effective_bar = if is_cursor {
        Some(style.colors.primary)
    } else {
        accent_bar
    };
    let active_line_bg = style.highlight_theme.style.editor_active_line;
    let effective_bg = if is_cursor && bg.is_none() {
        active_line_bg
    } else {
        bg
    };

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
        .when_some(effective_bg, |row, bg| row.bg(bg))
        .when(is_cursor && bg.is_some(), |row| {
            row.when_some(active_line_bg, |row, active_bg| {
                row.child(div().absolute().inset_0().bg(active_bg.opacity(0.45)))
            })
        })
        .font_family(style.font_family.clone())
        .text_size(style.font_size)
        .line_height(style.row_height)
        .child(
            div()
                .w(px(3.0))
                .h(style.row_height)
                .flex_shrink_0()
                .when_some(effective_bar, |bar, color| bar.bg(color)),
        )
        .child(
            div()
                .id((row_id.0, row_id.1.wrapping_add(2_000_000)))
                .w(style.line_number_width)
                .flex_shrink_0()
                .pr_2()
                .text_right()
                .text_color(if is_cursor {
                    style.colors.primary
                } else {
                    style.colors.muted_foreground.opacity(0.75)
                })
                .when_some(on_click_line.cloned(), |el, cb| {
                    el.cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cb(side, line_no, window, cx);
                        })
                })
                .child(line_no.to_string()),
        )
        .child(code_text);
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
