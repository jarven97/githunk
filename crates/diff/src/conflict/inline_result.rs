use crate::viewport::render_viewport_height_observer;
use crate::{DiffSide, DiffSpanHighlight};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, div, px};
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_inline_pane(
    path: Option<&Path>,
    show_base: bool,
    busy: bool,
    model: &ThreeWayConflictModel,
    cursor: Option<(ConflictSide, usize)>,
    scroll: &ConflictPaneScroll,
    span_highlights: &[DiffSpanHighlight],
    font_size: Pixels,
    labels: &ConflictEditorLabels,
    callbacks: &ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    _cx: &App,
) -> AnyElement {
    let row_height = px((f32::from(font_size) * 1.65).round().max(20.0));
    let labels = labels.clone();

    let (current_hl, current_ranges, max_curr_line) =
        side_highlighter_for(path, ConflictSide::Current, model);
    let (incoming_hl, incoming_ranges, max_inc_line) =
        side_highlighter_for(path, ConflictSide::Incoming, model);
    let (display_rows, max_line_chars, _, inline_overview_markers) =
        inline_display_rows_for(show_base, model, &current_ranges, &incoming_ranges);
    let total_rows = display_rows.len();
    let max_line_no = max_curr_line.max(max_inc_line);
    let digits = max_line_no.max(1).to_string().len().max(2);
    let char_width = f32::from(font_size) * 0.62;
    let line_number_width = px((digits as f32 * char_width + 18.0).ceil());
    let content_min_width = px((f32::from(line_number_width)
        + max_line_chars as f32 * char_width
        + 48.0)
        .ceil()
        .max(320.0));

    type SearchSpanList = Vec<(Range<usize>, Option<gpui_kit::Hsla>)>;
    let mut current_search: HashMap<usize, SearchSpanList> = HashMap::new();
    let mut incoming_search: HashMap<usize, SearchSpanList> = HashMap::new();
    for h in span_highlights {
        match h.position().side() {
            DiffSide::Original => {
                current_search
                    .entry(h.position().line())
                    .or_default()
                    .push((h.span().clone(), h.background()));
            }
            DiffSide::Modified => {
                incoming_search
                    .entry(h.position().line())
                    .or_default()
                    .push((h.span().clone(), h.background()));
            }
        }
    }
    let current_search = Arc::new(current_search);
    let incoming_search = Arc::new(incoming_search);

    let vertical_scroll = scroll.vertical.clone();
    let horizontal_scroll = scroll.horizontal.clone();
    let horizontal_for_rows = horizontal_scroll.clone();
    let pane_origin_x = Rc::new(std::cell::Cell::new(px(0.0)));
    let pane_origin_for_canvas = Rc::clone(&pane_origin_x);
    let active_hunk = model.active_hunk;
    let on_set_choice = callbacks.on_set_choice.clone();
    let on_toggle_inline_editing = callbacks.on_toggle_inline_editing.clone();
    let on_click_line = callbacks.on_click_line.clone();
    let on_select_word = callbacks.on_select_word.clone();
    let on_line_context_menu = callbacks.on_line_context_menu.clone();

    div()
        .debug_selector(|| "conflict-pane-inline".into())
        .relative()
        .flex_1()
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .child(render_viewport_height_observer(
            "conflict-inline",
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
                .id("conflict-pane-inline-scroll")
                .debug_selector(|| "conflict-pane-inline-scroll".into())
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
                                horizontal_scroll.set_offset(gpui_kit::point(next_x, current.y));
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
                        "conflict-pane-inline-list",
                        total_rows,
                        move |range, _, cx| {
                            let theme = cx.theme();
                            let colors = theme.colors;
                            let scroll_x = (-horizontal_for_rows.offset().x).max(px(0.0));
                            let current_style = CodeLineStyle {
                                font_family: theme.mono_font_family.clone(),
                                font_size,
                                row_height,
                                line_number_width,
                                pane_origin_x: Rc::clone(&pane_origin_x),
                                horizontal_scroll: horizontal_for_rows.clone(),
                                highlighter: current_hl.as_deref(),
                                highlight_theme: theme.highlight_theme.as_ref(),
                                colors,
                            };
                            let incoming_style = CodeLineStyle {
                                font_family: theme.mono_font_family.clone(),
                                font_size,
                                row_height,
                                line_number_width,
                                pane_origin_x: Rc::clone(&pane_origin_x),
                                horizontal_scroll: horizontal_for_rows.clone(),
                                highlighter: incoming_hl.as_deref(),
                                highlight_theme: theme.highlight_theme.as_ref(),
                                colors,
                            };
                            range
                                .map(|ix| {
                                    let el = match &display_rows[ix] {
                                        InlineDisplayRow::CommonLine {
                                            line_no,
                                            text,
                                            byte_range,
                                        } => render_code_line(
                                            ("conflict-inline-common", ix),
                                            ConflictSide::Current,
                                            *line_no,
                                            None,
                                            text,
                                            byte_range.as_ref(),
                                            cursor == Some((ConflictSide::Current, *line_no)),
                                            None,
                                            None,
                                            current_search.get(line_no).map(Vec::as_slice),
                                            Some(&on_click_line),
                                            Some(&on_select_word),
                                            on_line_context_menu.as_ref(),
                                            &current_style,
                                        ),
                                        InlineDisplayRow::HunkHeader {
                                            hunk_index,
                                            current_label,
                                            incoming_label,
                                            choice,
                                        } => {
                                            let h_ix = *hunk_index;
                                            let is_active = active_hunk == Some(h_ix);
                                            let resolved = choice.is_resolved();
                                            let header_bg = if resolved {
                                                colors.success.opacity(0.10)
                                            } else if is_active {
                                                colors.warning.opacity(0.16)
                                            } else {
                                                colors.warning.opacity(0.10)
                                            };
                                            let choose_btn = |id: &'static str,
                                                              label: String,
                                                              target: ConflictHunkChoice,
                                                              selected: bool| {
                                                let on_set = on_set_choice.clone();
                                                Button::new((id, h_ix))
                                                    .label(label)
                                                    .compact()
                                                    .when(selected, |b| b.secondary())
                                                    .when(!selected, |b| b.ghost())
                                                    .disabled(busy)
                                                    .on_click(move |_, window, cx| {
                                                        on_set(h_ix, target, window, cx);
                                                    })
                                            };
                                            let on_edit = on_toggle_inline_editing.clone();
                                            let status_badge = match choice {
                                                ConflictHunkChoice::Unresolved => None,
                                                ConflictHunkChoice::Current => {
                                                    Some(labels.accepted_current.clone())
                                                }
                                                ConflictHunkChoice::Incoming => {
                                                    Some(labels.accepted_incoming.clone())
                                                }
                                                ConflictHunkChoice::BothCurrentFirst => {
                                                    Some(labels.both_current_first.clone())
                                                }
                                                ConflictHunkChoice::BothIncomingFirst => {
                                                    Some(labels.both_incoming_first.clone())
                                                }
                                            };
                                            div()
                                                .h(row_height)
                                                .w_full()
                                                .pl(scroll_x + px(8.0))
                                                .pr_2()
                                                .bg(header_bg)
                                                .border_t_1()
                                                .border_b_1()
                                                .border_color(if resolved {
                                                    colors.success.opacity(0.35)
                                                } else {
                                                    colors.warning.opacity(0.35)
                                                })
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .child(
                                                    div()
                                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                        .text_color(if resolved {
                                                            colors.success
                                                        } else {
                                                            colors.warning
                                                        })
                                                        .child(format!("#{} ", h_ix + 1)),
                                                )
                                                .when_some(status_badge, |row, badge| {
                                                    row.child(
                                                        div()
                                                            .px_1p5()
                                                            .rounded_xs()
                                                            .bg(colors.success.opacity(0.15))
                                                            .text_color(colors.success)
                                                            .child(badge),
                                                    )
                                                })
                                                .when(!resolved, |row| {
                                                    row.child(
                                                        div()
                                                            .text_color(colors.muted_foreground)
                                                            .child(format!(
                                                                "{current_label} ↔ {incoming_label}"
                                                            )),
                                                    )
                                                })
                                                .child(choose_btn(
                                                    "inline-accept-current",
                                                    labels.accept_current.to_string(),
                                                    ConflictHunkChoice::Current,
                                                    *choice == ConflictHunkChoice::Current,
                                                ))
                                                .child(choose_btn(
                                                    "inline-accept-incoming",
                                                    labels.accept_incoming.to_string(),
                                                    ConflictHunkChoice::Incoming,
                                                    *choice == ConflictHunkChoice::Incoming,
                                                ))
                                                .child(choose_btn(
                                                    "inline-accept-both-ci",
                                                    labels.both_current_first.to_string(),
                                                    ConflictHunkChoice::BothCurrentFirst,
                                                    *choice == ConflictHunkChoice::BothCurrentFirst,
                                                ))
                                                .when(resolved, |row| {
                                                    row.child(choose_btn(
                                                        "inline-undo-hunk",
                                                        labels.undo.to_string(),
                                                        ConflictHunkChoice::Unresolved,
                                                        false,
                                                    ))
                                                })
                                                .child(
                                                    Button::new(("inline-edit-hunk", h_ix))
                                                        .label(labels.edit_inline.to_string())
                                                        .ghost()
                                                        .compact()
                                                        .disabled(busy)
                                                        .on_click(move |event, window, cx| {
                                                            on_edit(event, window, cx);
                                                        }),
                                                )
                                                .into_any_element()
                                        }
                                        InlineDisplayRow::SectionLabel { side, branch_label } => {
                                            let accent = match side {
                                                Some(ConflictSide::Current) => colors.success,
                                                Some(ConflictSide::Incoming) => colors.info,
                                                None => colors.muted_foreground,
                                            };
                                            let text = match (side, branch_label) {
                                                (Some(ConflictSide::Current), Some(branch)) => {
                                                    SharedString::from(format!(
                                                        "{} ({branch})",
                                                        labels.pane_current
                                                    ))
                                                }
                                                (Some(ConflictSide::Incoming), Some(branch)) => {
                                                    SharedString::from(format!(
                                                        "{} ({branch})",
                                                        labels.pane_incoming
                                                    ))
                                                }
                                                (Some(ConflictSide::Current), None) => {
                                                    labels.pane_current.clone()
                                                }
                                                (Some(ConflictSide::Incoming), None) => {
                                                    labels.pane_incoming.clone()
                                                }
                                                (None, _) => labels.base_ancestor.clone(),
                                            };
                                            div()
                                                .h(row_height)
                                                .w_full()
                                                .pl(scroll_x + px(12.0))
                                                .pr_2()
                                                .bg(accent.opacity(0.08))
                                                .flex()
                                                .items_center()
                                                .text_xs()
                                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                .text_color(accent)
                                                .child(text)
                                                .into_any_element()
                                        }
                                        InlineDisplayRow::CurrentLine {
                                            hunk_index,
                                            line_no,
                                            text,
                                            byte_range,
                                        } => render_code_line(
                                            ("conflict-inline-current", ix),
                                            ConflictSide::Current,
                                            *line_no,
                                            Some(*hunk_index),
                                            text,
                                            byte_range.as_ref(),
                                            cursor == Some((ConflictSide::Current, *line_no)),
                                            Some(colors.success.opacity(0.11)),
                                            Some(colors.success),
                                            current_search.get(line_no).map(Vec::as_slice),
                                            Some(&on_click_line),
                                            Some(&on_select_word),
                                            on_line_context_menu.as_ref(),
                                            &current_style,
                                        ),
                                        InlineDisplayRow::BaseLine { line_no, text } => {
                                            render_code_line(
                                                ("conflict-inline-base", ix),
                                                ConflictSide::Current,
                                                *line_no,
                                                None,
                                                text,
                                                None,
                                                false,
                                                Some(colors.muted.opacity(0.28)),
                                                Some(colors.muted_foreground.opacity(0.5)),
                                                None,
                                                None,
                                                None,
                                                None,
                                                &current_style,
                                            )
                                        }
                                        InlineDisplayRow::IncomingLine {
                                            hunk_index,
                                            line_no,
                                            text,
                                            byte_range,
                                        } => render_code_line(
                                            ("conflict-inline-incoming", ix),
                                            ConflictSide::Incoming,
                                            *line_no,
                                            Some(*hunk_index),
                                            text,
                                            byte_range.as_ref(),
                                            cursor == Some((ConflictSide::Incoming, *line_no)),
                                            Some(colors.info.opacity(0.11)),
                                            Some(colors.info),
                                            incoming_search.get(line_no).map(Vec::as_slice),
                                            Some(&on_click_line),
                                            Some(&on_select_word),
                                            on_line_context_menu.as_ref(),
                                            &incoming_style,
                                        ),
                                        InlineDisplayRow::ResolvedLine {
                                            hunk_index,
                                            side,
                                            line_no,
                                            text,
                                            byte_range,
                                        } => {
                                            let (style, search_map) = match side {
                                                ConflictSide::Current => {
                                                    (&current_style, &current_search)
                                                }
                                                ConflictSide::Incoming => {
                                                    (&incoming_style, &incoming_search)
                                                }
                                            };
                                            render_code_line(
                                                ("conflict-inline-resolved", ix),
                                                *side,
                                                *line_no,
                                                Some(*hunk_index),
                                                text,
                                                byte_range.as_ref(),
                                                cursor == Some((*side, *line_no)),
                                                Some(colors.success.opacity(0.06)),
                                                Some(colors.success.opacity(0.6)),
                                                search_map.get(line_no).map(Vec::as_slice),
                                                Some(&on_click_line),
                                                Some(&on_select_word),
                                                on_line_context_menu.as_ref(),
                                                style,
                                            )
                                        }
                                        InlineDisplayRow::EmptyNote { is_base } => div()
                                            .h(row_height)
                                            .w_full()
                                            .pl(scroll_x + line_number_width + px(8.0))
                                            .flex()
                                            .items_center()
                                            .text_xs()
                                            .italic()
                                            .text_color(colors.muted_foreground)
                                            .child(if *is_base {
                                                labels.base_empty.clone()
                                            } else {
                                                labels.empty_side.clone()
                                            })
                                            .into_any_element(),
                                    };
                                    div().min_w(content_min_width).w_full().child(el)
                                })
                                .collect::<Vec<_>>()
                        },
                    )
                    .size_full()
                    .track_scroll(&vertical_scroll),
                ),
        )
        .children(render_conflict_overview_strip(
            "conflict-overview-ruler-inline",
            total_rows,
            &inline_overview_markers,
            vertical_scroll.clone(),
            colors,
        ))
        .vertical_scrollbar(&vertical_scroll)
        .horizontal_scrollbar(&horizontal_scroll)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_result_pane(
    mode: ConflictViewMode,
    busy: bool,
    model: &ThreeWayConflictModel,
    result_textarea: &Entity<EditorState>,
    font_size: Pixels,
    labels: &ConflictEditorLabels,
    callbacks: &ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let ready = model.is_ready_to_save();
    let is_manual = model.manual_override.is_some();
    let on_sync = callbacks.on_sync_result_from_choices.clone();
    let on_back_to_hunks = callbacks.on_toggle_inline_editing.clone();
    let status_color = if ready {
        colors.success
    } else {
        colors.warning
    };

    div()
        .debug_selector(|| "conflict-pane-result".into())
        .flex_1()
        .min_h_0()
        .min_w_0()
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
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(status_color)
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Icon::new(if ready {
                                AssetIconName::Check
                            } else {
                                AssetIconName::Pencil
                            })
                            .size_3()
                            .text_color(status_color),
                        )
                        .child(labels.pane_result.clone()),
                )
                .when(is_manual, |hdr| {
                    hdr.child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_xs()
                            .bg(colors.info.opacity(0.15))
                            .text_color(colors.info)
                            .child(labels.manual_edited.clone()),
                    )
                })
                .child(div().flex_1())
                .when(mode == ConflictViewMode::Inline, |hdr| {
                    hdr.child(
                        Button::new("conflict-inline-back-to-hunks")
                            .label(labels.back_to_hunks.to_string())
                            .ghost()
                            .compact()
                            .disabled(busy)
                            .on_click(move |event, window, cx| {
                                on_back_to_hunks(event, window, cx);
                            }),
                    )
                })
                .when(is_manual, |hdr| {
                    hdr.child(
                        Button::new("conflict-sync-from-choices")
                            .label(labels.sync_from_choices.to_string())
                            .ghost()
                            .compact()
                            .disabled(busy)
                            .on_click(move |event, window, cx| on_sync(event, window, cx)),
                    )
                }),
        )
        .child({
            let theme = cx.theme();
            div()
                .relative()
                .flex_1()
                .size_full()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .right(-CONFLICT_RESULT_RIGHT_INSET)
                        .flex()
                        .flex_col()
                        .child(
                            Editor::new(result_textarea)
                                .xsmall()
                                .appearance(false)
                                .bordered(false)
                                .h_full()
                                .w_full()
                                .flex_1()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(font_size),
                        ),
                )
        })
        .into_any_element()
}

/// Right-side padding (`Size::XSmall.input_px()`) that `gpui-component`'s `Editor`
/// reserves outside `input_bounds`, causing the active-line quad to stop short of
/// the pane edge. We extend the editor frame right by this amount inside an
/// `overflow_hidden()` wrapper and pull the scrollbar viewport back by the same
/// inset with a transparent track.
pub const CONFLICT_RESULT_RIGHT_INSET: Pixels = px(4.0);

pub fn configure_conflict_result_scrollbar(state: &mut EditorState) {
    #[derive(Clone)]
    struct AdjustedScrollbarHandle(gpui_kit::base::input::EditorScrollbarContext);

    impl gpui_kit::base::ScrollbarHandle for AdjustedScrollbarHandle {
        fn viewport_bounds(&self) -> gpui_kit::Bounds<Pixels> {
            let mut bounds = self.0.viewport_bounds();
            bounds.size.width = (bounds.size.width - CONFLICT_RESULT_RIGHT_INSET).max(px(0.0));
            bounds
        }

        fn content_size(&self) -> gpui_kit::Size<Pixels> {
            let mut content = self.0.content_size();
            content.width = (content.width - CONFLICT_RESULT_RIGHT_INSET).max(px(0.0));
            content
        }

        fn offset(&self) -> gpui_kit::Point<Pixels> {
            self.0.offset()
        }

        fn set_offset(&self, offset: gpui_kit::Point<Pixels>) {
            self.0.set_offset(offset);
        }
    }

    state.set_scrollbar_renderer(Some(Rc::new(|ctx, _, _| {
        use gpui_kit::base::{Scrollbar, ScrollbarAxis};

        let axis = ctx.axis();
        let placement = ctx.placement();
        let handle = AdjustedScrollbarHandle(ctx);
        let scrollbar = match axis {
            ScrollbarAxis::Vertical => Scrollbar::vertical(&handle),
            ScrollbarAxis::Horizontal => Scrollbar::horizontal(&handle),
            ScrollbarAxis::Both => Scrollbar::new(&handle),
        };
        scrollbar
            .placement(placement)
            .styles(|s| s.track(|t| t.bg(gpui_kit::transparent_black())))
            .into_any_element()
    })));
}
