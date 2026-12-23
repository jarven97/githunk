use crate::viewport::{bottom_spacer_rows_for, render_viewport_height_observer};
use crate::{DiffSide, DiffSpanHighlight};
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

use super::selection::{ConflictKeyDownCtx, handle_conflict_workspace_key_down};
use super::*;

pub(super) struct CodeLineStyle<'a> {
    pub(super) font_family: SharedString,
    pub(super) font_size: Pixels,
    pub(super) row_height: Pixels,
    pub(super) line_number_width: Pixels,
    pub(super) space_width: Pixels,
    pub(super) indent_tab_size: usize,
    pub(super) fold_ranges: Option<&'a crate::folding::CodeFoldRanges>,
    pub(super) folded_lines: Rc<std::cell::RefCell<HashSet<(ConflictSide, usize)>>>,
    pub(super) gutter_hovered: bool,
    pub(super) pane_origin_x: Rc<std::cell::Cell<Pixels>>,
    pub(super) horizontal_scroll: ScrollHandle,
    pub(super) highlighter: Option<&'a gpui_kit::component::highlighter::SyntaxHighlighter>,
    pub(super) highlight_theme: &'a gpui_kit::component::highlighter::HighlightTheme,
    pub(super) colors: ThemeColor,
    pub(super) caret_state: Rc<std::cell::RefCell<ConflictCaretState>>,
    pub(super) caret_position: Option<(ConflictSide, usize, usize)>,
    pub(super) caret_visible: bool,
    pub(super) selection_pane: ConflictSelectionPane,
    pub(super) selection: Rc<std::cell::RefCell<ConflictSelectionState>>,
    pub(super) focus_handle: Option<&'a gpui_kit::FocusHandle>,
    pub(super) on_redraw: Option<&'a crate::RedrawCallback>,
    pub(super) window: &'a gpui_kit::Window,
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
    let shared_caret = Rc::clone(&props.current_scroll.caret);
    let shared_selection = Rc::clone(&props.current_scroll.selection);
    let shared_folds = Rc::clone(&props.current_scroll.folded_lines);
    let focus_handle = props.focus_handle.cloned();
    let current_pane = render_side_pane(
        props.path,
        ConflictSide::Current,
        props.mode,
        props.show_base,
        props.busy,
        props.model,
        current_cursor,
        props.cursor,
        props.current_scroll,
        Rc::clone(&shared_caret),
        Rc::clone(&shared_selection),
        Rc::clone(&shared_folds),
        focus_handle.clone(),
        props.span_highlights,
        props.font_size,
        props.ui_zoom,
        props.labels,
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
        props.cursor,
        props.incoming_scroll,
        Rc::clone(&shared_caret),
        Rc::clone(&shared_selection),
        Rc::clone(&shared_folds),
        focus_handle.clone(),
        props.span_highlights,
        props.font_size,
        props.ui_zoom,
        props.labels,
        &callbacks,
        colors,
        cx,
    );
    let result_pane = render_result_pane(
        props.mode,
        props.busy,
        props.model,
        props.result_textarea,
        props.result_search_overlay,
        props.font_size,
        props.labels,
        &callbacks,
        colors,
        cx,
    );

    let zoom = props.ui_zoom;
    let sel_up = Rc::clone(&shared_selection);
    let sel_up_out = Rc::clone(&shared_selection);
    let sel_key = Rc::clone(&shared_selection);
    let caret_key = Rc::clone(&shared_caret);
    let fh_key = focus_handle.clone();
    let mode_key = props.mode;
    let cursor_key = props.cursor;
    let redraw_key = callbacks.on_request_redraw.clone();
    let base_root = |selector: &'static str| {
        let sel_up = Rc::clone(&sel_up);
        let sel_up_out = Rc::clone(&sel_up_out);
        let sel_key = Rc::clone(&sel_key);
        let caret_key = Rc::clone(&caret_key);
        let fh_key = fh_key.clone();
        let redraw_key = redraw_key.clone();
        div()
            .debug_selector(move || selector.into())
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
            .on_mouse_up(gpui_kit::MouseButton::Left, move |_, _, _| {
                sel_up.borrow_mut().finish_drag();
            })
            .on_mouse_up_out(gpui_kit::MouseButton::Left, move |_, _, _| {
                sel_up_out.borrow_mut().finish_drag();
            })
            .on_key_down(move |event, window, cx| {
                handle_conflict_workspace_key_down(
                    event,
                    window,
                    cx,
                    ConflictKeyDownCtx {
                        focus_handle: fh_key.as_ref(),
                        mode: mode_key,
                        cursor: cursor_key,
                        caret: &caret_key,
                        selection: &sel_key,
                        on_redraw: redraw_key.as_ref(),
                    },
                );
            })
    };
    let workspace = match props.mode {
        ConflictViewMode::TwoPlusOne => base_root("conflict-workspace-2plus1")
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
        ConflictViewMode::ThreeColumn => base_root("conflict-workspace-3col")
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
                    Rc::clone(&shared_caret),
                    Rc::clone(&shared_selection),
                    Rc::clone(&shared_folds),
                    focus_handle.clone(),
                    props.span_highlights,
                    props.font_size,
                    props.labels,
                    &callbacks,
                    colors,
                    cx,
                )
            };
            base_root("conflict-workspace-inline")
                .flex()
                .flex_col()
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
    workspace_cursor: Option<(ConflictSide, usize)>,
    scroll: &ConflictPaneScroll,
    shared_caret: Rc<std::cell::RefCell<ConflictCaretState>>,
    shared_selection: Rc<std::cell::RefCell<ConflictSelectionState>>,
    shared_folds: Rc<std::cell::RefCell<HashSet<(ConflictSide, usize)>>>,
    focus_handle: Option<gpui_kit::FocusHandle>,
    span_highlights: &[DiffSpanHighlight],
    font_size: Pixels,
    zoom: f32,
    labels: &ConflictEditorLabels,
    callbacks: &ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    _cx: &App,
) -> AnyElement {
    let (pane_id, title, accent, diff_side) = match side {
        ConflictSide::Current => (
            "conflict-pane-current",
            labels.pane_current.clone(),
            colors.info,
            DiffSide::Original,
        ),
        ConflictSide::Incoming => (
            "conflict-pane-incoming",
            labels.pane_incoming.clone(),
            colors.success,
            DiffSide::Modified,
        ),
    };
    let labels = labels.clone();
    let row_height = font_size * 1.6;
    let (highlighter, line_ranges, max_line_no) = side_highlighter_for(path, side, model);
    let (base_hl, base_ranges) = if show_base {
        base_highlighter_for(path, model)
    } else {
        (None, Arc::new(HashMap::new()))
    };
    let (indent_meta, fold_ranges) = side_indent_meta_for(side, model);
    let side_folded: HashSet<usize> = shared_folds
        .borrow()
        .iter()
        .filter_map(|&(s, ln)| (s == side).then_some(ln))
        .collect();
    let hidden_lines = fold_ranges.hidden_lines(&side_folded);
    let active_guide_block = cursor_line.and_then(|ln| indent_meta.active_block_for_line(ln));
    let (display_rows, max_line_chars, _, _) = side_display_rows_for(
        side,
        show_base,
        model,
        &line_ranges,
        &base_ranges,
        &hidden_lines,
    );
    shared_selection
        .borrow_mut()
        .sync_side_rows(side, model.id, &display_rows);
    let selection_pane = match side {
        ConflictSide::Current => ConflictSelectionPane::Current,
        ConflictSide::Incoming => ConflictSelectionPane::Incoming,
    };
    let line_number_width = crate::viewport::line_number_column_width(max_line_no, font_size);
    let content_width = (line_number_width
        + crate::viewport::FOLD_LANE_WIDTH
        + px(48.0 * zoom)
        + font_size * 0.64 * max_line_chars as f32)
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
    let spacer_rows = bottom_spacer_rows_for("conflict-side");
    let total_rows = row_count + spacer_rows;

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
    let focus_for_rows = focus_handle.clone();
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
                .child(render_viewport_height_observer(
                    "conflict-side",
                    callbacks.on_request_redraw.clone(),
                ))
                .child(
                    div()
                        .id(format!("{pane_id}-scroll"))
                        .debug_selector(move || format!("{pane_id}-scroll"))
                        .size_full()
                        .overflow_x_hidden()
                        .track_scroll(&horizontal_scroll)
                        .child(
                            gpui_kit::uniform_list(
                                format!("{pane_id}-list"),
                                total_rows,
                                move |range, window, cx| {
                                    let focused = focus_for_rows
                                        .as_ref()
                                        .map(|fh| fh.is_focused(window))
                                        .unwrap_or(false);
                                    if side == ConflictSide::Current {
                                        ConflictCaretState::sync_focus_and_cursor(
                                            &shared_caret_for_rows,
                                            focused,
                                            focus_for_rows.as_ref(),
                                            window,
                                            workspace_cursor,
                                            on_redraw_for_caret.as_ref(),
                                            cx,
                                        );
                                    }
                                    let (caret_position, caret_visible) = {
                                        let st = shared_caret_for_rows.borrow();
                                        (st.position(), focused && st.visible())
                                    };
                                    let theme = cx.theme();
                                    let colors = theme.colors;
                                    let scroll_x =
                                        (-horizontal_for_rows.offset().x).max(px(0.0));
                                    let space_width = window
                                        .text_system()
                                        .shape_line(
                                            SharedString::from(" "),
                                            font_size,
                                            &[gpui_kit::TextRun {
                                                len: 1,
                                                font: gpui_kit::Font {
                                                    family: theme.mono_font_family.clone(),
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
                                    let line_style = CodeLineStyle {
                                        font_family: theme.mono_font_family.clone(),
                                        font_size,
                                        row_height,
                                        line_number_width,
                                        space_width,
                                        indent_tab_size: indent_meta.tab_size,
                                        fold_ranges: Some(fold_ranges.as_ref()),
                                        folded_lines: Rc::clone(&shared_folds_for_rows),
                                        gutter_hovered: gutter_hovered_for_rows.get(),
                                        pane_origin_x: Rc::clone(&pane_origin_x),
                                        horizontal_scroll: horizontal_for_rows.clone(),
                                        highlighter: highlighter.as_deref(),
                                        highlight_theme: theme.highlight_theme.as_ref(),
                                        colors,
                                        caret_state: Rc::clone(&shared_caret_for_rows),
                                        caret_position,
                                        caret_visible,
                                        selection_pane,
                                        selection: Rc::clone(&shared_selection_for_rows),
                                        focus_handle: focus_for_rows.as_ref(),
                                        on_redraw: on_redraw_for_rows.as_ref(),
                                        window,
                                    };
                                    let base_style = CodeLineStyle {
                                        font_family: theme.mono_font_family.clone(),
                                        font_size,
                                        row_height,
                                        line_number_width,
                                        space_width,
                                        indent_tab_size: indent_meta.tab_size,
                                        fold_ranges: None,
                                        folded_lines: Rc::clone(&shared_folds_for_rows),
                                        gutter_hovered: false,
                                        pane_origin_x: Rc::clone(&pane_origin_x),
                                        horizontal_scroll: horizontal_for_rows.clone(),
                                        highlighter: base_hl.as_deref(),
                                        highlight_theme: theme.highlight_theme.as_ref(),
                                        colors,
                                        caret_state: Rc::clone(&shared_caret_for_rows),
                                        caret_position: None,
                                        caret_visible: false,
                                        selection_pane,
                                        selection: Rc::clone(&shared_selection_for_rows),
                                        focus_handle: None,
                                        on_redraw: None,
                                        window,
                                    };
                                    let active_ref = active_guide_block
                                        .as_ref()
                                        .map(|(lvl, rng)| (*lvl, rng));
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
                                                    indent_meta
                                                        .guides_for_line(*line_no, active_ref),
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
                                                            labels.accept_current
                                                        ),
                                                        (
                                                            ConflictViewMode::ThreeColumn,
                                                            ConflictSide::Incoming,
                                                            false,
                                                        ) => format!(
                                                            "<< {}",
                                                            labels.accept_incoming
                                                        ),
                                                        (_, ConflictSide::Current, true) => {
                                                            labels.accepted_current.to_string()
                                                        }
                                                        (_, ConflictSide::Incoming, true) => {
                                                            labels.accepted_incoming.to_string()
                                                        }
                                                        (_, ConflictSide::Current, false) => {
                                                            labels.accept_current.to_string()
                                                        }
                                                        (_, ConflictSide::Incoming, false) => {
                                                            labels.accept_incoming.to_string()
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
                                                                                labels
                                                                                    .both_current_first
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
                                                                                labels
                                                                                    .both_incoming_first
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
                                                    .child(labels.base_ancestor.clone())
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
                                                    .child(labels.base_empty.clone())
                                                    .into_any_element(),
                                                SideDisplayRow::BaseLine {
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
                                                    crate::indent_guides::RowGuides::default(),
                                                    false,
                                                    Some(colors.muted.opacity(0.22)),
                                                    Some(colors.muted_foreground),
                                                    None,
                                                    None,
                                                    None,
                                                    None,
                                                    &base_style,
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
                                                        .child(labels.empty_side.clone())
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
                                                        indent_meta
                                                            .guides_for_line(*line_no, active_ref),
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
                            .track_scroll(&scroll.vertical),
                        ),
                )
                .child(
                    gpui_kit::canvas(
                        |bounds, window, _| {
                            window.insert_hitbox(bounds, gpui_kit::HitboxBehavior::Normal)
                        },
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
                                    if phase != gpui_kit::DispatchPhase::Capture
                                        || !hitbox_id.should_handle_scroll(window)
                                    {
                                        return;
                                    }
                                    let mut delta = event.delta.pixel_delta(row_height);
                                    if event.modifiers.shift
                                        && delta.x == px(0.0)
                                        && delta.y != px(0.0)
                                    {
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
                                            let next_x =
                                                (current.x + delta.x).clamp(-max_x, px(0.0));
                                            if next_x != current.x {
                                                h_scroll
                                                    .set_offset(gpui_kit::point(next_x, current.y));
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
                    if side == ConflictSide::Current {
                        "conflict-overview-ruler-current"
                    } else {
                        "conflict-overview-ruler-incoming"
                    },
                    total_rows,
                    &side_overview_markers,
                    scroll.vertical.clone(),
                    colors,
                ))
                .vertical_scrollbar(&scroll.vertical)
                .horizontal_scrollbar(&horizontal_scroll),
        )
        .into_any_element()
}
