use std::path::Path;

use githunk_plugin_api::DiffSpanHighlight;
use gpui_kit::component::ThemeColor;
use gpui_kit::component::input::EditorState;
use gpui_kit::{AnyElement, App, Entity, FocusHandle, SharedString};

pub use gpui_diff::{
    CONFLICT_RESULT_RIGHT_INSET, ConflictActionCallback, ConflictEditorLabels, ConflictHunk,
    ConflictHunkChoice, ConflictHunkChoiceCallback, ConflictHunkSideCallback,
    ConflictLineClickCallback, ConflictLineContextMenuCallback, ConflictPaneScroll,
    ConflictSegment, ConflictSide, ConflictStages, ConflictViewMode, ConflictWordSelectCallback,
    ConflictWorkspaceCallbacks, ThreeWayConflictModel, changed_relative_to_base,
    clear_conflict_editor_caches, configure_conflict_result_scrollbar,
    conflict_inline_row_index_for_hunk, conflict_row_index_for_hunk, conflict_row_index_for_line,
    conflict_side_line_numbers, step_sorted_line_numbers,
};

pub struct ConflictWorkspaceProps<'a> {
    pub path: Option<&'a Path>,
    pub mode: ConflictViewMode,
    pub show_base: bool,
    pub inline_editing: bool,
    pub busy: bool,
    pub model: &'a ThreeWayConflictModel,
    pub result_textarea: &'a Entity<EditorState>,
    pub cursor: Option<(ConflictSide, usize)>,
    pub focus_handle: Option<&'a FocusHandle>,
    pub current_scroll: &'a ConflictPaneScroll,
    pub incoming_scroll: &'a ConflictPaneScroll,
    pub span_highlights: &'a [DiffSpanHighlight],
    pub search_overlays: Vec<AnyElement>,
}

pub fn conflict_editor_labels() -> ConflictEditorLabels {
    ConflictEditorLabels {
        pane_current: SharedString::from(crate::t!("conflict.pane_current").to_string()),
        pane_incoming: SharedString::from(crate::t!("conflict.pane_incoming").to_string()),
        pane_result: SharedString::from(crate::t!("conflict.pane_result").to_string()),
        accept_current: SharedString::from(crate::t!("conflict.accept_current").to_string()),
        accept_incoming: SharedString::from(crate::t!("conflict.accept_incoming").to_string()),
        accepted_current: SharedString::from(crate::t!("conflict.accepted_current").to_string()),
        accepted_incoming: SharedString::from(crate::t!("conflict.accepted_incoming").to_string()),
        both_current_first: SharedString::from(
            crate::t!("conflict.both_current_first").to_string(),
        ),
        both_incoming_first: SharedString::from(
            crate::t!("conflict.both_incoming_first").to_string(),
        ),
        base_ancestor: SharedString::from(crate::t!("conflict.base_ancestor").to_string()),
        base_empty: SharedString::from(crate::t!("conflict.base_empty").to_string()),
        empty_side: SharedString::from(crate::t!("conflict.empty_side").to_string()),
        undo: SharedString::from(crate::t!("conflict.undo").to_string()),
        edit_inline: SharedString::from(crate::t!("conflict.edit_inline").to_string()),
        manual_edited: SharedString::from(crate::t!("conflict.manual_edited").to_string()),
        back_to_hunks: SharedString::from(crate::t!("conflict.back_to_hunks").to_string()),
        sync_from_choices: SharedString::from(crate::t!("conflict.sync_from_choices").to_string()),
    }
}

pub fn render_conflict_workspace(
    props: ConflictWorkspaceProps<'_>,
    callbacks: ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let labels = conflict_editor_labels();
    gpui_diff::render_conflict_workspace(
        gpui_diff::ConflictWorkspaceProps {
            path: props.path,
            mode: props.mode,
            show_base: props.show_base,
            inline_editing: props.inline_editing,
            busy: props.busy,
            model: props.model,
            result_textarea: props.result_textarea,
            cursor: props.cursor,
            focus_handle: props.focus_handle,
            current_scroll: props.current_scroll,
            incoming_scroll: props.incoming_scroll,
            span_highlights: props.span_highlights,
            search_overlays: props.search_overlays,
            font_size: crate::app::current_code_diff_font_size(cx),
            ui_zoom: crate::app::current_ui_zoom(cx),
            labels: &labels,
        },
        callbacks,
        colors,
        cx,
    )
}
