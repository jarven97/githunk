use crate::settings::ConflictViewMode;
use githunk_core::DiffSide;
use githunk_plugin_api::DiffSpanHighlight;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Disableable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, ScrollHandle, SharedString, div, px};
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use super::*;

pub(super) struct CodeLineStyle<'a> {
    pub(super) font_family: SharedString,
    pub(super) font_size: Pixels,
    pub(super) row_height: Pixels,
    pub(super) line_number_width: Pixels,
    pub(super) pane_origin_x: Rc<std::cell::Cell<Pixels>>,
    pub(super) horizontal_scroll: ScrollHandle,
    pub(super) highlighter: Option<&'a gpui_kit::component::highlighter::SyntaxHighlighter>,
    pub(super) highlight_theme: &'a gpui_kit::component::highlighter::HighlightTheme,
    pub(super) colors: ThemeColor,
}

pub fn render_conflict_workspace(
    props: ConflictWorkspaceProps<'_>,
    callbacks: ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let current_cursor = props
        .cursor
        .and_then(|(side, line)| (side == ConflictSide::Current).then_some(line));
    let incoming_cursor = props
        .cursor
        .and_then(|(side, line)| (side == ConflictSide::Incoming).then_some(line));
    let current_pane = render_side_pane(
        props.path,
        ConflictSide::Current,
        props.mode,
        props.show_base,
        props.busy,
        props.model,
        current_cursor,
        props.current_scroll,
        props.span_highlights,
        &callbacks,
        colors,
        cx,
    );
    let incoming_pane = render_side_pane(
        props.path,
        ConflictSide::Incoming,
        props.mode,
        props.show_base,
        props.busy,
        props.model,
        incoming_cursor,
        props.incoming_scroll,
        props.span_highlights,
        &callbacks,
        colors,
        cx,
    );
    let result_pane = render_result_pane(
        props.mode,
        props.busy,
        props.model,
        props.result_textarea,
        &callbacks,
        colors,
        cx,
    );

    let zoom = crate::app::current_ui_zoom(cx);
    let workspace = match props.mode {
        ConflictViewMode::TwoPlusOne => div()
            .debug_selector(|| "conflict-workspace-2plus1".into())
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .overflow_hidden()
            .bg(colors.background)
            .when_some(props.focus_handle, |el, handle| {
                el.track_focus(handle).key_context("CodeCursorView")
            })
            .child(
                v_resizable("conflict-2plus1-v")
                    .child(
                        resizable_panel()
                            .size_range(px(120.0 * zoom)..px(4000.0))
                            .child(
                                h_resizable("conflict-2plus1-top-h")
                                    .child(
                                        resizable_panel()
                                            .size_range(px(160.0 * zoom)..px(4000.0))
                                            .child(current_pane),
                                    )
                                    .child(
                                        resizable_panel()
                                            .size_range(px(160.0 * zoom)..px(4000.0))
                                            .child(incoming_pane),
                                    ),
                            ),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(120.0 * zoom)..px(4000.0))
                            .child(result_pane),
                    ),
            )
            .children(props.search_overlays),
        ConflictViewMode::ThreeColumn => div()
            .debug_selector(|| "conflict-workspace-3col".into())
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .overflow_hidden()
            .bg(colors.background)
            .when_some(props.focus_handle, |el, handle| {
                el.track_focus(handle).key_context("CodeCursorView")
            })
            .child(
                h_resizable("conflict-3col-h")
                    .child(
                        resizable_panel()
                            .size_range(px(160.0 * zoom)..px(4000.0))
                            .child(current_pane),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(180.0 * zoom)..px(4000.0))
                            .child(result_pane),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(160.0 * zoom)..px(4000.0))
                            .child(incoming_pane),
                    ),
            )
            .children(props.search_overlays),
        ConflictViewMode::Inline => {
            let inline_body = if props.inline_editing {
                result_pane
            } else {
                render_inline_pane(
                    props.path,
                    props.show_base,
                    props.busy,
                    props.model,
                    props.cursor,
                    props.current_scroll,
                    props.span_highlights,
                    &callbacks,
                    colors,
                    cx,
                )
            };
            div()
                .debug_selector(|| "conflict-workspace-inline".into())
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .size_full()
                .overflow_hidden()
                .bg(colors.background)
                .flex()
                .flex_col()
                .when_some(props.focus_handle, |el, handle| {
                    el.track_focus(handle).key_context("CodeCursorView")
                })
                .child(inline_body)
                .children(props.search_overlays)
        }
    };
    workspace.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_side_pane(
    path: Option<&Path>,
    side: ConflictSide,
    mode: ConflictViewMode,
    show_base: bool,
    busy: bool,
    model: &ThreeWayConflictModel,
    cursor_line: Option<usize>,
    scroll: &ConflictPaneScroll,
    span_highlights: &[DiffSpanHighlight],
    callbacks: &ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let (pane_id, title, accent, diff_side) = match side {
        ConflictSide::Current => (
            "conflict-pane-current",
            crate::t!("conflict.pane_current").to_string(),
            colors.info,
            DiffSide::Original,
        ),
        ConflictSide::Incoming => (
            "conflict-pane-incoming",
            crate::t!("conflict.pane_incoming").to_string(),
            colors.success,
            DiffSide::Modified,
        ),
    };
    let zoom = crate::app::current_ui_zoom(cx);
    let font_size = crate::app::current_code_diff_font_size(cx);
    let row_height = font_size * 1.6;
    let (highlighter, line_ranges, max_line_no) = side_highlighter_for(path, side, model);
    let (display_rows, max_line_chars, _, _) =
        side_display_rows_for(side, show_base, model, &line_ranges);
    let line_digits = max_line_no.max(1).ilog10() as usize + 1;
    let line_number_width = font_size * 0.72 * line_digits as f32 + px(16.0 * zoom);
    let content_width =
        (line_number_width + px(48.0 * zoom) + font_size * 0.64 * max_line_chars as f32)
            .max(px(360.0 * zoom));

    type SideLineSpans = Vec<(Range<usize>, Option<gpui_kit::Hsla>)>;
    let mut spans_by_line: HashMap<usize, SideLineSpans> = HashMap::new();
    for h in span_highlights {
        if h.position().side() == diff_side {
            spans_by_line
                .entry(h.position().line())
                .or_default()
                .push((h.span().clone(), h.background()));
        }
    }
    let matched_spans = Arc::new(spans_by_line);

    let hunk_choices: Arc<Vec<ConflictHunkChoice>> = Arc::new(
        model
            .segments
            .iter()
            .filter_map(|seg| match seg {
                ConflictSegment::Conflict(hunk) => Some(hunk.choice),
                ConflictSegment::Common { .. } => None,
            })
            .collect(),
    );
    let active_hunk = model.active_hunk;
    let side_overview_markers = extract_side_overview_markers(&display_rows, &hunk_choices);
    let row_count = display_rows.len();
    let spacer_rows = crate::ui::diff_viewer::bottom_spacer_rows_for("conflict-side");
    let total_rows = row_count + spacer_rows;

    let vertical_scroll = scroll.vertical.clone();
    let horizontal_scroll = scroll.horizontal.clone();
    let horizontal_for_rows = scroll.horizontal.clone();
    let pane_origin_x = Rc::new(std::cell::Cell::new(px(0.0)));
    let pane_origin_for_canvas = Rc::clone(&pane_origin_x);
    let on_toggle = callbacks.on_toggle_side.clone();
    let on_set_choice = callbacks.on_set_choice.clone();
    let on_click_line = callbacks.on_click_line.clone();
    let on_select_word = callbacks.on_select_word.clone();
    let on_line_context_menu = callbacks.on_line_context_menu.clone();

    div()
        .debug_selector(move || pane_id.into())
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .h_7()
                .flex_shrink_0()
                .px_2p5()
                .bg(colors.sidebar)
                .border_b_1()
                .border_color(colors.border)
                .flex()
                .items_center()
                .gap_1p5()
                .text_xs()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(accent)
                .child(div().size(px(7.0)).rounded_full().bg(accent))
                .child(title),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .child(crate::ui::diff_viewer::render_viewport_height_observer(
                    "conflict-side",
                    callbacks.on_request_redraw.clone(),
                ))
                .child(
                    gpui_kit::canvas(
                        |_, _, _| {},
                        move |bounds, _, _, _| {
                            pane_origin_for_canvas.set(bounds.origin.x);
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .child(
                    div()
                        .id(format!("{pane_id}-scroll"))
                        .debug_selector(move || format!("{pane_id}-scroll"))
                        .size_full()
                        .overflow_x_hidden()
                        .track_scroll(&horizontal_scroll)
                        .on_scroll({
                            let horizontal_scroll = horizontal_scroll.clone();
                            let vertical_scroll = vertical_scroll.clone();
                            let on_request_redraw = callbacks.on_request_redraw.clone();
                            move |event, window, cx| {
                                let delta = event.delta.pixel_delta(px(16.0));
                                if delta.x != px(0.0) {
                                    if delta.y == px(0.0) {
                                        let inner = vertical_scroll.0.borrow();
                                        let v_off = inner.base_handle.offset();
                                        let max_y = inner.base_handle.max_offset().y;
                                        inner.base_handle.set_offset(gpui_kit::point(
                                            v_off.x,
                                            (v_off.y - delta.x).clamp(-max_y, px(0.0)),
                                        ));
                                    }
                                    let max_x = horizontal_scroll.max_offset().x;
                                    let current = horizontal_scroll.offset();
                                    let next_x = (current.x + delta.x).clamp(-max_x, px(0.0));
                                    if next_x != current.x {
                                        horizontal_scroll
                                            .set_offset(gpui_kit::point(next_x, current.y));
                                        if let Some(cb) = on_request_redraw.as_ref() {
                                            cb(cx);
                                        } else {
                                            window.refresh();
                                        }
                                    }
                                }
                            }
                        })
                        .child(
                            gpui_kit::uniform_list(
                                format!("{pane_id}-list"),
                                total_rows,
                                move |range, _, cx| {
                                    let theme = cx.theme();
                                    let colors = theme.colors;
                                    let scroll_x =
                                        (-horizontal_for_rows.offset().x).max(px(0.0));
                                    let line_style = CodeLineStyle {
                                        font_family: theme.mono_font_family.clone(),
                                        font_size,
                                        row_height,
                                        line_number_width,
                                        pane_origin_x: Rc::clone(&pane_origin_x),
                                        horizontal_scroll: horizontal_for_rows.clone(),
                                        highlighter: highlighter.as_deref(),
                                        highlight_theme: theme.highlight_theme.as_ref(),
                                        colors,
                                    };
                                    range
                                        .map(|ix| {
                                            if ix >= row_count {
                                                return div()
                                                    .id((pane_id, ix.wrapping_add(500_000)))
                                                    .h(row_height)
                                                    .w_full()
                                                    .into_any_element();
                                            }
                                            match &display_rows[ix] {
                                                SideDisplayRow::CommonLine {
                                                    line_no,
                                                    text,
                                                    byte_range,
                                                } => render_code_line(
                                                    (pane_id, ix),
                                                    side,
                                                    *line_no,
                                                    None,
                                                    text,
                                                    byte_range.as_ref(),
                                                    cursor_line == Some(*line_no),
                                                    None,
                                                    None,
                                                    matched_spans
                                                        .get(line_no)
                                                        .map(Vec::as_slice),
                                                    Some(&on_click_line),
                                                    Some(&on_select_word),
                                                    on_line_context_menu.as_ref(),
                                                    &line_style,
                                                ),
                                                SideDisplayRow::HunkHeader {
                                                    hunk_index,
                                                    side_label,
                                                } => {
                                                    let hunk_ix = *hunk_index;
                                                    let choice = hunk_choices
                                                        .get(hunk_ix)
                                                        .copied()
                                                        .unwrap_or_default();
                                                    let is_active = active_hunk == Some(hunk_ix);
                                                    let included = match side {
                                                        ConflictSide::Current => {
                                                            choice.includes_current()
                                                        }
                                                        ConflictSide::Incoming => {
                                                            choice.includes_incoming()
                                                        }
                                                    };
                                                    let accept_label = match (mode, side, included) {
                                                        (
                                                            ConflictViewMode::ThreeColumn,
                                                            ConflictSide::Current,
                                                            false,
                                                        ) => format!(
                                                            "{} >>",
                                                            crate::t!("conflict.accept_current")
                                                        ),
                                                        (
                                                            ConflictViewMode::ThreeColumn,
                                                            ConflictSide::Incoming,
                                                            false,
                                                        ) => format!(
                                                            "<< {}",
                                                            crate::t!("conflict.accept_incoming")
                                                        ),
                                                        (_, ConflictSide::Current, true) => {
                                                            crate::t!("conflict.accepted_current")
                                                                .to_string()
                                                        }
                                                        (_, ConflictSide::Incoming, true) => {
                                                            crate::t!("conflict.accepted_incoming")
                                                                .to_string()
                                                        }
                                                        (_, ConflictSide::Current, false) => {
                                                            crate::t!("conflict.accept_current")
                                                                .to_string()
                                                        }
                                                        (_, ConflictSide::Incoming, false) => {
                                                            crate::t!("conflict.accept_incoming")
                                                                .to_string()
                                                        }
                                                    };
                                                    let on_toggle_btn = on_toggle.clone();
                                                    let on_both_ci = on_set_choice.clone();
                                                    let on_both_ic = on_set_choice.clone();
                                                    div()
                                                        .id((pane_id, ix))
                                                        .w_full()
                                                        .h(row_height)
                                                        .overflow_hidden()
                                                        .border_t_1()
                                                        .border_b_1()
                                                        .border_color(if is_active {
                                                            accent
                                                        } else if choice.is_resolved() {
                                                            colors.border
                                                        } else {
                                                            colors.warning.opacity(0.65)
                                                        })
                                                        .bg(if is_active {
                                                            accent.opacity(0.18)
                                                        } else {
                                                            colors.sidebar.opacity(0.75)
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .child(
                                                            div()
                                                                .pl(scroll_x + px(8.0))
                                                                .pr_2()
                                                                .flex()
                                                                .items_center()
                                                                .gap_1p5()
                                                                .text_xs()
                                                                .whitespace_nowrap()
                                                                .child(
                                                                    div()
                                                                        .flex_shrink_0()
                                                                        .font_weight(
                                                                            gpui_kit::FontWeight::SEMIBOLD,
                                                                        )
                                                                        .text_color(
                                                                            if choice.is_resolved() {
                                                                                accent
                                                                            } else {
                                                                                colors.warning
                                                                            },
                                                                        )
                                                                        .child(format!(
                                                                            "#{} · {side_label}",
                                                                            hunk_ix + 1
                                                                        )),
                                                                )
                                                                .child(
                                                                    Button::new(format!(
                                                                        "{pane_id}-toggle-{hunk_ix}"
                                                                    ))
                                                                    .debug_selector(move || {
                                                                        format!(
                                                                            "{pane_id}-toggle-{hunk_ix}"
                                                                        )
                                                                    })
                                                                    .label(accept_label)
                                                                    .when(included, |b| b.primary())
                                                                    .when(!included, |b| {
                                                                        b.secondary()
                                                                    })
                                                                    .compact()
                                                                    .disabled(busy)
                                                                    .on_click(
                                                                        move |_, window, cx| {
                                                                            on_toggle_btn(
                                                                                hunk_ix, side,
                                                                                window, cx,
                                                                            );
                                                                        },
                                                                    ),
                                                                )
                                                                .when(
                                                                    side == ConflictSide::Current,
                                                                    |hdr| {
                                                                        hdr.child(
                                                                            Button::new(format!(
                                                                                "{pane_id}-both-ci-{hunk_ix}"
                                                                            ))
                                                                            .label(
                                                                                crate::t!("conflict.both_current_first")
                                                                                    .to_string(),
                                                                            )
                                                                            .when(
                                                                                choice == ConflictHunkChoice::BothCurrentFirst,
                                                                                |b| b.secondary(),
                                                                            )
                                                                            .when(
                                                                                choice != ConflictHunkChoice::BothCurrentFirst,
                                                                                |b| b.ghost(),
                                                                            )
                                                                            .compact()
                                                                            .disabled(busy)
                                                                            .on_click(move |_, window, cx| {
                                                                                on_both_ci(
                                                                                    hunk_ix,
                                                                                    ConflictHunkChoice::BothCurrentFirst,
                                                                                    window,
                                                                                    cx,
                                                                                );
                                                                            }),
                                                                        )
                                                                    },
                                                                )
                                                                .when(
                                                                    side == ConflictSide::Incoming,
                                                                    |hdr| {
                                                                        hdr.child(
                                                                            Button::new(format!(
                                                                                "{pane_id}-both-ic-{hunk_ix}"
                                                                            ))
                                                                            .label(
                                                                                crate::t!("conflict.both_incoming_first")
                                                                                    .to_string(),
                                                                            )
                                                                            .when(
                                                                                choice == ConflictHunkChoice::BothIncomingFirst,
                                                                                |b| b.secondary(),
                                                                            )
                                                                            .when(
                                                                                choice != ConflictHunkChoice::BothIncomingFirst,
                                                                                |b| b.ghost(),
                                                                            )
                                                                            .compact()
                                                                            .disabled(busy)
                                                                            .on_click(move |_, window, cx| {
                                                                                on_both_ic(
                                                                                    hunk_ix,
                                                                                    ConflictHunkChoice::BothIncomingFirst,
                                                                                    window,
                                                                                    cx,
                                                                                );
                                                                            }),
                                                                        )
                                                                    },
                                                                ),
                                                        )
                                                        .into_any_element()
                                                }
                                                SideDisplayRow::BaseHeader => div()
                                                    .id((pane_id, ix))
                                                    .w_full()
                                                    .h(row_height)
                                                    .px_2()
                                                    .bg(colors.muted.opacity(0.35))
                                                    .flex()
                                                    .items_center()
                                                    .text_xs()
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!("conflict.base_ancestor")
                                                            .to_string(),
                                                    )
                                                    .into_any_element(),
                                                SideDisplayRow::BaseEmpty => div()
                                                    .id((pane_id, ix))
                                                    .w_full()
                                                    .h(row_height)
                                                    .px_2()
                                                    .bg(colors.muted.opacity(0.25))
                                                    .flex()
                                                    .items_center()
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!("conflict.base_empty")
                                                            .to_string(),
                                                    )
                                                    .into_any_element(),
                                                SideDisplayRow::BaseLine { line_no, text } => render_code_line(
                                                    (pane_id, ix),
                                                    side,
                                                    *line_no,
                                                    None,
                                                    text,
                                                    None,
                                                    false,
                                                    Some(colors.muted.opacity(0.22)),
                                                    Some(colors.muted_foreground),
                                                    None,
                                                    None,
                                                    None,
                                                    None,
                                                    &line_style,
                                                ),
                                                SideDisplayRow::HunkEmpty { hunk_index } => {
                                                    let choice = hunk_choices
                                                        .get(*hunk_index)
                                                        .copied()
                                                        .unwrap_or_default();
                                                    let included = match side {
                                                        ConflictSide::Current => {
                                                            choice.includes_current()
                                                        }
                                                        ConflictSide::Incoming => {
                                                            choice.includes_incoming()
                                                        }
                                                    };
                                                    div()
                                                        .id((pane_id, ix))
                                                        .w_full()
                                                        .h(row_height)
                                                        .px_2()
                                                        .bg(if included {
                                                            accent.opacity(0.10)
                                                        } else {
                                                            colors.sidebar.opacity(0.35)
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .text_xs()
                                                        .text_color(colors.muted_foreground)
                                                        .child(
                                                            crate::t!("conflict.empty_side")
                                                                .to_string(),
                                                        )
                                                        .into_any_element()
                                                }
                                                SideDisplayRow::HunkLine {
                                                    hunk_index,
                                                    line_no,
                                                    text,
                                                    byte_range,
                                                    changed_from_base,
                                                } => {
                                                    let choice = hunk_choices
                                                        .get(*hunk_index)
                                                        .copied()
                                                        .unwrap_or_default();
                                                    let included = match side {
                                                        ConflictSide::Current => {
                                                            choice.includes_current()
                                                        }
                                                        ConflictSide::Incoming => {
                                                            choice.includes_incoming()
                                                        }
                                                    };
                                                    let line_bg = if *changed_from_base {
                                                        Some(accent.opacity(0.20))
                                                    } else if included {
                                                        Some(accent.opacity(0.10))
                                                    } else {
                                                        Some(colors.sidebar.opacity(0.35))
                                                    };
                                                    let marker = if *changed_from_base || included {
                                                        Some(accent)
                                                    } else {
                                                        Some(colors.warning.opacity(0.55))
                                                    };
                                                    render_code_line(
                                                        (pane_id, ix),
                                                        side,
                                                        *line_no,
                                                        Some(*hunk_index),
                                                        text,
                                                        byte_range.as_ref(),
                                                        cursor_line == Some(*line_no),
                                                        line_bg,
                                                        marker,
                                                        matched_spans
                                                            .get(line_no)
                                                            .map(Vec::as_slice),
                                                        Some(&on_click_line),
                                                        Some(&on_select_word),
                                                        on_line_context_menu.as_ref(),
                                                        &line_style,
                                                    )
                                                }
                                            }
                                        })
                                        .collect()
                                },
                            )
                            .min_w_full()
                            .w(content_width)
                            .h_full()
                            .track_scroll(&vertical_scroll),
                        ),
                )
                .children(render_conflict_overview_strip(
                    if side == ConflictSide::Current {
                        "conflict-overview-ruler-current"
                    } else {
                        "conflict-overview-ruler-incoming"
                    },
                    total_rows,
                    &side_overview_markers,
                    vertical_scroll.clone(),
                    colors,
                ))
                .vertical_scrollbar(&vertical_scroll)
                .horizontal_scrollbar(&horizontal_scroll),
        )
        .into_any_element()
}
