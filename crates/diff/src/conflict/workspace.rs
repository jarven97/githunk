use gpui_kit::component::ThemeColor;
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, ScrollHandle, SharedString, div, px};
use std::rc::Rc;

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
    pub(super) render_line_trailing: Option<&'a ConflictLineTrailingRenderFn>,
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
        props.render_line_trailing.clone(),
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
        props.render_line_trailing.clone(),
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
                    props.render_line_trailing.clone(),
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
