use crate::viewport::{CODE_VIEW_PADDING_Y, render_viewport_height_observer};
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
    shared_caret: Rc<std::cell::RefCell<ConflictCaretState>>,
    shared_selection: Rc<std::cell::RefCell<ConflictSelectionState>>,
    shared_folds: Rc<std::cell::RefCell<HashSet<(ConflictSide, usize)>>>,
    focus_handle: Option<gpui_kit::FocusHandle>,
    span_highlights: &[DiffSpanHighlight],
    font_size: Pixels,
    labels: &ConflictEditorLabels,
    render_line_trailing: Option<ConflictLineTrailingRenderFn>,
    callbacks: &ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let row_height = (font_size * 1.6).max(px(18.0));
    let labels = labels.clone();

    let (current_hl, current_ranges, max_curr_line) = side_highlighter_for_async(
        path,
        ConflictSide::Current,
        model,
        callbacks.on_request_redraw.clone(),
        cx,
    );
    let (incoming_hl, incoming_ranges, max_inc_line) = side_highlighter_for_async(
        path,
        ConflictSide::Incoming,
        model,
        callbacks.on_request_redraw.clone(),
        cx,
    );
    let (base_hl, base_ranges) = if show_base {
        base_highlighter_for_async(path, model, callbacks.on_request_redraw.clone(), cx)
    } else {
        (None, Arc::new(HashMap::new()))
    };
    let (current_indent, current_folds) = side_indent_meta_for(ConflictSide::Current, model);
    let (incoming_indent, incoming_folds) = side_indent_meta_for(ConflictSide::Incoming, model);
    let (curr_folded, inc_folded): (HashSet<usize>, HashSet<usize>) = {
        let set = shared_folds.borrow();
        let mut c = HashSet::new();
        let mut inc = HashSet::new();
        for &(s, ln) in set.iter() {
            match s {
                ConflictSide::Current => {
                    c.insert(ln);
                }
                ConflictSide::Incoming => {
                    inc.insert(ln);
                }
            }
        }
        (c, inc)
    };
    let current_hidden = current_folds.hidden_lines(&curr_folded);
    let incoming_hidden = incoming_folds.hidden_lines(&inc_folded);
    let active_current_block = cursor.and_then(|(side, line)| {
        (side == ConflictSide::Current)
            .then(|| current_indent.active_block_for_line(line))
            .flatten()
    });
    let active_incoming_block = cursor.and_then(|(side, line)| {
        (side == ConflictSide::Incoming)
            .then(|| incoming_indent.active_block_for_line(line))
            .flatten()
    });
    let (display_rows, max_line_chars, _, inline_overview_markers) = inline_display_rows_for(
        show_base,
        model,
        &current_ranges,
        &incoming_ranges,
        &base_ranges,
        &current_hidden,
        &incoming_hidden,
    );
    shared_selection
        .borrow_mut()
        .sync_inline_rows(model.id, &display_rows);
    let total_rows = display_rows.len();
    let max_line_no = max_curr_line.max(max_inc_line);
    let char_width = f32::from(font_size) * 0.62;
    let line_number_width = crate::viewport::line_number_column_width(max_line_no, font_size);
    let content_min_width = px((f32::from(line_number_width)
        + f32::from(crate::viewport::FOLD_LANE_WIDTH)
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
    let horizontal_for_rows = scroll.horizontal.clone();
    let ongoing_scroll_for_canvas = Rc::clone(&scroll.ongoing_scroll);
    let gutter_hovered_for_canvas = Rc::clone(&scroll.gutter_hovered);
    let gutter_hovered_for_rows = Rc::clone(&scroll.gutter_hovered);
    let horizontal_for_canvas = scroll.horizontal.clone();
    let on_redraw_for_canvas = callbacks.on_request_redraw.clone();
    let on_redraw_for_hover = callbacks.on_request_redraw.clone();
    let on_redraw_for_exit = callbacks.on_request_redraw.clone();
    let pane_origin_x = Rc::new(std::cell::Cell::new(px(0.0)));
    let pane_origin_for_canvas = Rc::clone(&pane_origin_x);
    let on_redraw_for_caret = callbacks.on_request_redraw.clone();
    let on_redraw_for_rows = callbacks.on_request_redraw.clone();
    let shared_caret_for_rows = Rc::clone(&shared_caret);
    let shared_selection_for_rows = Rc::clone(&shared_selection);
    let shared_folds_for_rows = Rc::clone(&shared_folds);
    let focus_for_rows = focus_handle;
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
            div()
                .id("conflict-pane-inline-scroll")
                .debug_selector(|| "conflict-pane-inline-scroll".into())
                .size_full()
                .overflow_x_hidden()
                .track_scroll(&horizontal_scroll)
                .child(
                    gpui_kit::uniform_list(
                        "conflict-pane-inline-list",
                        total_rows,
                        move |range, window, cx| {
                            let focused = focus_for_rows
                                .as_ref()
                                .map(|fh| fh.is_focused(window))
                                .unwrap_or(false);
                            ConflictCaretState::sync_focus_and_cursor(
                                &shared_caret_for_rows,
                                focused,
                                focus_for_rows.as_ref(),
                                window,
                                cursor,
                                on_redraw_for_caret.as_ref(),
                                cx,
                            );
                            let (caret_position, caret_visible) = {
                                let st = shared_caret_for_rows.borrow();
                                (st.position(), focused && st.visible())
                            };
                            let (colors, mono_font_family, highlight_theme) = {
                                let theme = cx.theme();
                                (
                                    theme.colors,
                                    theme.mono_font_family.clone(),
                                    theme.highlight_theme.clone(),
                                )
                            };
                            let scroll_x = (-horizontal_for_rows.offset().x).max(px(0.0));
                            let space_width = window
                                .text_system()
                                .shape_line(
                                    gpui_kit::SharedString::from(" "),
                                    font_size,
                                    &[gpui_kit::TextRun {
                                        len: 1,
                                        font: gpui_kit::Font {
                                            family: mono_font_family.clone(),
                                            ..Default::default()
                                        },
                                        color: colors.foreground,
                                        background_color: None,
                                        underline: None,
                                        strikethrough: None,
                                    }],
                                    None,
                                )
                                .width;
                            let current_style = CodeLineStyle {
                                font_family: mono_font_family.clone(),
                                font_size,
                                row_height,
                                line_number_width,
                                space_width,
                                indent_tab_size: current_indent.tab_size,
                                fold_ranges: Some(current_folds.as_ref()),
                                folded_lines: Rc::clone(&shared_folds_for_rows),
                                gutter_hovered: gutter_hovered_for_rows.get(),
                                pane_origin_x: Rc::clone(&pane_origin_x),
                                horizontal_scroll: horizontal_for_rows.clone(),
                                highlighter: current_hl.as_deref(),
                                highlight_theme: highlight_theme.as_ref(),
                                colors,
                                caret_state: Rc::clone(&shared_caret_for_rows),
                                caret_position,
                                caret_visible,
                                selection_pane: ConflictSelectionPane::Inline,
                                selection: Rc::clone(&shared_selection_for_rows),
                                focus_handle: focus_for_rows.as_ref(),
                                on_redraw: on_redraw_for_rows.as_ref(),
                                render_line_trailing: render_line_trailing.as_ref(),
                            };
                            let incoming_style = CodeLineStyle {
                                font_family: mono_font_family.clone(),
                                font_size,
                                row_height,
                                line_number_width,
                                space_width,
                                indent_tab_size: incoming_indent.tab_size,
                                fold_ranges: Some(incoming_folds.as_ref()),
                                folded_lines: Rc::clone(&shared_folds_for_rows),
                                gutter_hovered: gutter_hovered_for_rows.get(),
                                pane_origin_x: Rc::clone(&pane_origin_x),
                                horizontal_scroll: horizontal_for_rows.clone(),
                                highlighter: incoming_hl.as_deref(),
                                highlight_theme: highlight_theme.as_ref(),
                                colors,
                                caret_state: Rc::clone(&shared_caret_for_rows),
                                caret_position,
                                caret_visible,
                                selection_pane: ConflictSelectionPane::Inline,
                                selection: Rc::clone(&shared_selection_for_rows),
                                focus_handle: focus_for_rows.as_ref(),
                                on_redraw: on_redraw_for_rows.as_ref(),
                                render_line_trailing: render_line_trailing.as_ref(),
                            };
                            let base_style = CodeLineStyle {
                                font_family: mono_font_family.clone(),
                                font_size,
                                row_height,
                                line_number_width,
                                space_width,
                                indent_tab_size: current_indent.tab_size,
                                fold_ranges: None,
                                folded_lines: Rc::clone(&shared_folds_for_rows),
                                gutter_hovered: false,
                                pane_origin_x: Rc::clone(&pane_origin_x),
                                horizontal_scroll: horizontal_for_rows.clone(),
                                highlighter: base_hl.as_deref(),
                                highlight_theme: highlight_theme.as_ref(),
                                colors,
                                caret_state: Rc::clone(&shared_caret_for_rows),
                                caret_position: None,
                                caret_visible: false,
                                selection_pane: ConflictSelectionPane::Inline,
                                selection: Rc::clone(&shared_selection_for_rows),
                                focus_handle: None,
                                on_redraw: None,
                                render_line_trailing: None,
                            };
                            let active_curr_ref =
                                active_current_block.as_ref().map(|(lvl, rng)| (*lvl, rng));
                            let active_inc_ref =
                                active_incoming_block.as_ref().map(|(lvl, rng)| (*lvl, rng));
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
                                            current_indent
                                                .guides_for_line(*line_no, active_curr_ref),
                                            cursor == Some((ConflictSide::Current, *line_no)),
                                            None,
                                            None,
                                            current_search.get(line_no).map(Vec::as_slice),
                                            Some(&on_click_line),
                                            Some(&on_select_word),
                                            on_line_context_menu.as_ref(),
                                            &current_style,
                                            window,
                                            cx,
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
                                            current_indent
                                                .guides_for_line(*line_no, active_curr_ref),
                                            cursor == Some((ConflictSide::Current, *line_no)),
                                            Some(colors.success.opacity(0.11)),
                                            Some(colors.success),
                                            current_search.get(line_no).map(Vec::as_slice),
                                            Some(&on_click_line),
                                            Some(&on_select_word),
                                            on_line_context_menu.as_ref(),
                                            &current_style,
                                            window,
                                            cx,
                                        ),
                                        InlineDisplayRow::BaseLine {
                                            line_no,
                                            text,
                                            byte_range,
                                        } => render_code_line(
                                            ("conflict-inline-base", ix),
                                            ConflictSide::Current,
                                            *line_no,
                                            None,
                                            text,
                                            byte_range.as_ref(),
                                            crate::indent_guides::RowGuides::default(),
                                            false,
                                            Some(colors.muted.opacity(0.28)),
                                            Some(colors.muted_foreground.opacity(0.5)),
                                            None,
                                            None,
                                            None,
                                            None,
                                            &base_style,
                                            window,
                                            cx,
                                        ),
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
                                            incoming_indent
                                                .guides_for_line(*line_no, active_inc_ref),
                                            cursor == Some((ConflictSide::Incoming, *line_no)),
                                            Some(colors.info.opacity(0.11)),
                                            Some(colors.info),
                                            incoming_search.get(line_no).map(Vec::as_slice),
                                            Some(&on_click_line),
                                            Some(&on_select_word),
                                            on_line_context_menu.as_ref(),
                                            &incoming_style,
                                            window,
                                            cx,
                                        ),
                                        InlineDisplayRow::ResolvedLine {
                                            hunk_index,
                                            side,
                                            line_no,
                                            text,
                                            byte_range,
                                        } => {
                                            let (style, search_map, guides) = match side {
                                                ConflictSide::Current => (
                                                    &current_style,
                                                    &current_search,
                                                    current_indent
                                                        .guides_for_line(*line_no, active_curr_ref),
                                                ),
                                                ConflictSide::Incoming => (
                                                    &incoming_style,
                                                    &incoming_search,
                                                    incoming_indent
                                                        .guides_for_line(*line_no, active_inc_ref),
                                                ),
                                            };
                                            render_code_line(
                                                ("conflict-inline-resolved", ix),
                                                *side,
                                                *line_no,
                                                Some(*hunk_index),
                                                text,
                                                byte_range.as_ref(),
                                                guides,
                                                cursor == Some((*side, *line_no)),
                                                Some(colors.success.opacity(0.06)),
                                                Some(colors.success.opacity(0.6)),
                                                search_map.get(line_no).map(Vec::as_slice),
                                                Some(&on_click_line),
                                                Some(&on_select_word),
                                                on_line_context_menu.as_ref(),
                                                style,
                                                window,
                                                cx,
                                            )
                                        }
                                        InlineDisplayRow::EmptyNote { is_base } => div()
                                            .h(row_height)
                                            .w_full()
                                            .pl(scroll_x
                                                + line_number_width
                                                + crate::viewport::FOLD_LANE_WIDTH
                                                + crate::viewport::CONFLICT_CODE_LEFT_PAD)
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
                    .py(CODE_VIEW_PADDING_Y)
                    .track_scroll(&vertical_scroll),
                ),
        )
        .child(
            gpui_kit::canvas(
                |bounds, window, _| window.insert_hitbox(bounds, gpui_kit::HitboxBehavior::Normal),
                move |bounds, hitbox, window, _| {
                    pane_origin_for_canvas.set(bounds.origin.x);
                    let ongoing_scroll = Rc::clone(&ongoing_scroll_for_canvas);
                    let h_scroll = horizontal_for_canvas.clone();
                    let h_scroll_hover = horizontal_for_canvas.clone();
                    let on_redraw = on_redraw_for_canvas.clone();
                    let on_redraw_hover = on_redraw_for_hover.clone();
                    let on_redraw_exit = on_redraw_for_exit.clone();
                    let gutter_hovered = Rc::clone(&gutter_hovered_for_canvas);
                    let gutter_hovered_exit = Rc::clone(&gutter_hovered_for_canvas);
                    let hitbox_id = hitbox.id;
                    let hitbox_hover = hitbox.clone();
                    window.on_mouse_event(
                        move |event: &gpui_kit::ScrollEvent, phase, window, cx| {
                            use gpui_kit::base::OngoingScrollExt as _;
                            if phase != gpui_kit::DispatchPhase::Bubble
                                || !hitbox_id.should_handle_scroll(window)
                            {
                                return;
                            }
                            let mut delta = event.delta.pixel_delta(row_height);
                            if event.modifiers.shift && delta.x == px(0.0) && delta.y != px(0.0) {
                                delta = gpui_kit::point(delta.y, px(0.0));
                            }
                            if event.delta.precise() {
                                ongoing_scroll
                                    .borrow_mut()
                                    .lock_axis(&mut delta, event.touch_phase);
                            }
                            let abs_x = f32::from(delta.x).abs();
                            let abs_y = f32::from(delta.y).abs();
                            if abs_x > abs_y {
                                let max_x = h_scroll.max_offset().x;
                                if max_x > px(0.5) {
                                    let current = h_scroll.offset();
                                    let next_x = (current.x + delta.x).clamp(-max_x, px(0.0));
                                    if next_x != current.x {
                                        h_scroll.set_offset(gpui_kit::point(next_x, current.y));
                                        if let Some(cb) = on_redraw.as_ref() {
                                            cb(cx);
                                        } else {
                                            window.refresh();
                                        }
                                    }
                                }
                                cx.stop_propagation();
                            }
                        },
                    );
                    window.on_mouse_event(
                        move |event: &gpui_kit::MouseMoveEvent, phase, window, cx| {
                            if phase != gpui_kit::DispatchPhase::Bubble {
                                return;
                            }
                            let scroll_x = (-h_scroll_hover.offset().x).max(px(0.0));
                            let gutter_right = bounds.origin.x
                                + line_number_width
                                + crate::viewport::FOLD_LANE_WIDTH
                                - scroll_x;
                            let next = hitbox_hover.is_hovered(window)
                                && event.position.x >= bounds.origin.x
                                && event.position.x <= gutter_right;
                            if next != gutter_hovered.get() {
                                gutter_hovered.set(next);
                                if let Some(cb) = on_redraw_hover.as_ref() {
                                    cb(cx);
                                } else {
                                    window.refresh();
                                }
                            }
                        },
                    );
                    window.on_mouse_event(
                        move |_: &gpui_kit::MouseExitEvent, phase, window, cx| {
                            if phase == gpui_kit::DispatchPhase::Capture
                                && gutter_hovered_exit.replace(false)
                            {
                                if let Some(cb) = on_redraw_exit.as_ref() {
                                    cb(cx);
                                } else {
                                    window.refresh();
                                }
                            }
                        },
                    );
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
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
    result_search_overlay: Option<AnyElement>,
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
                                .py(CODE_VIEW_PADDING_Y)
                                .appearance(false)
                                .bordered(false)
                                .h_full()
                                .w_full()
                                .flex_1()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(font_size)
                                .line_height((font_size * 1.6).max(px(18.0)))
                                .gutter_style(crate::viewport::editor_gutter_style(
                                    theme.mono_font_family.clone(),
                                    font_size,
                                    &colors,
                                )),
                        ),
                )
                .children(result_search_overlay)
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
