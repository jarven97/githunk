mod blame;
mod blame_cache;
mod conflict_bar;
mod content;
mod file_history;
pub(crate) mod header;
mod hunk_bar;
pub mod inline_blame;
mod submodule;
mod types;

#[cfg(test)]
mod tests;

use githunk_diff::DiffMode;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{App, div};

#[cfg(test)]
use self::submodule::render_submodule_diff;
#[cfg(test)]
use githunk_core::SubmoduleDiff;
#[cfg(test)]
use githunk_diff::{DiffLinePosition, DiffSide};
#[cfg(test)]
use gpui_kit::px;
#[cfg(test)]
use std::rc::Rc;
#[cfg(test)]
use std::sync::Arc;

pub use self::blame::{
    build_blame_gutter_lane, clear_blame_render_cache, render_blame_annotation,
    render_idea_blame_container, render_idea_blame_view,
};
pub use self::file_history::render_file_history_panel;
pub use self::hunk_bar::render_hunk_action_bar;
pub use self::inline_blame::{
    InlineBlameCallbacks, InlineBlameData, InlineBlameDetail, InlineBlameDiffKind,
    InlineBlameDiffLine, extract_mini_diff_snippet, format_blame_datetime, format_relative_time,
    render_inline_blame_trailing,
};
pub use self::types::{
    BlameAnnotatePreviousCallback, BlameCloseDetailCallback, BlameOpenCommitCallback,
    BlameRowContextMenuCallback, BlameToggleLineCallback, BlameViewLayer, CodePointerCallbacks,
    ConflictApplyAllCallback, ConflictModeCallback, ConflictStepCallback, ConflictViewLayer,
    DiffClickCallback, DiffCodeContextMenuCallback, DiffCodeHoverExitCallback,
    DiffCodeMouseDownCallback, DiffCodeMouseUpCallback, DiffEncodingCallback,
    DiffInlineModeCallback,
    DiffLineClickCallback, DiffLineHoverCallback, DiffModeCallback, DiffPatchCallback,
    DiffSaveResolvedCallback, DiffSelectHunkCallback, DiffSplitRatioCallback, DiffStateCallback,
    DiffSubmoduleCallback, DiffSubmoduleConflictCallback, DiffTextHoverCallback,
    DiffViewerCallbacks, DiffViewerProps, FileHistoryRevisionCallback,
    FileHistorySelectionCallback, FileHistoryViewLayer,
};
pub use githunk_diff::{
    DIFF_BOTTOM_SCROLL_SPACE_FALLBACK, bottom_spacer_height_for, bottom_spacer_rows_for,
    compute_bottom_spacer_height, compute_bottom_spacer_rows, diff_row_height,
    render_viewport_height_observer,
};
pub use githunk_diff::{
    DIFF_OVERVIEW_MARKER_OPACITY, cached_shared_markdown, compute_overview_marker_fractions,
};
pub use githunk_diff::{
    compute_horizontal_auto_scroll_delta, compute_vertical_auto_scroll_delta, selection_auto_scroll,
};
pub use githunk_plugin_api::DiffOverlayLayer;

pub(super) struct DiffViewFlags {
    pub(super) mode: DiffMode,
    pub(super) is_submodule_conflict: bool,
    pub(super) is_conflict_view: bool,
    pub(super) conflict_mode: crate::settings::ConflictViewMode,
    pub(super) showing_structured_conflict: bool,
    pub(super) showing_custom_renderer: bool,
    pub(super) showing_text_diff: bool,
    pub(super) showing_blame_view: bool,
}

impl DiffViewFlags {
    fn from_props(props: &DiffViewerProps, cx: &App) -> Self {
        let mode = props.diff_state.read(cx).mode();
        let is_submodule = props.submodule.is_some();
        let is_submodule_conflict =
            props.is_working_tree && props.change_is_conflict && props.has_diff && is_submodule;
        let is_conflict_view = props.is_working_tree
            && props.change_is_conflict
            && props.has_diff
            && !is_submodule
            && !(props.custom_renderer_view.is_some()
                && !props.custom_renderer_supports_source_toggle);
        let conflict_mode = props
            .conflict
            .as_ref()
            .map(|c| c.mode)
            .unwrap_or(crate::settings::ConflictViewMode::Inline);
        let showing_structured_conflict = is_conflict_view
            && props
                .conflict
                .as_ref()
                .and_then(|c| c.model.as_ref())
                .is_some();
        let showing_custom_renderer = props.has_diff
            && props.custom_renderer_view.is_some()
            && props.custom_renderer_active
            && !is_conflict_view;
        let showing_text_diff = props.has_diff
            && !is_submodule
            && !showing_custom_renderer
            && !showing_structured_conflict;
        let showing_blame_view =
            showing_text_diff && props.blame.as_ref().is_some_and(|b| b.enabled);

        Self {
            mode,
            is_submodule_conflict,
            is_conflict_view,
            conflict_mode,
            showing_structured_conflict,
            showing_custom_renderer,
            showing_text_diff,
            showing_blame_view,
        }
    }
}

pub fn clear_diff_viewer_caches() {
    clear_blame_render_cache();
    hunk_bar::clear_parsed_patch_cache();
    githunk_diff::clear_markdown_caches();
    githunk_diff::clear_native_diff_highlight_cache();
}

pub fn render_diff(
    mut props: DiffViewerProps,
    callbacks: DiffViewerCallbacks,
    cx: &App,
) -> impl IntoElement {
    let flags = DiffViewFlags::from_props(&props, cx);
    let colors = cx.theme().colors;
    let toolbar_extras = std::mem::take(&mut props.custom_renderer_toolbar_extras);

    let header = header::render_diff_header(&props, &callbacks, &flags, toolbar_extras, colors, cx);
    let conflict_bar = conflict_bar::render_conflict_bar(&props, &callbacks, &flags, colors, cx);
    let submodule_conflict_bar =
        conflict_bar::render_submodule_conflict_bar(&props, &callbacks, &flags, colors);
    let hunk_bar = (props.is_working_tree
        && !props.multi_file
        && props.has_change
        && !flags.is_conflict_view
        && flags.showing_text_diff
        && !flags.showing_blame_view)
        .then(|| {
            hunk_bar::render_hunk_action_bar(
                props.patch.as_deref().map(String::as_str),
                props.selected_path.as_deref(),
                props.active_hunk_index,
                props.change_is_staged,
                props.busy,
                &props.diff_state,
                props.selected_range.as_ref(),
                &callbacks.on_select_hunk,
                &callbacks.on_stage_patch,
                &callbacks.on_unstage_patch,
                &callbacks.on_discard_patch,
                colors,
                cx,
            )
        })
        .flatten();
    let history_panel = props
        .file_history
        .as_ref()
        .filter(|h| h.open)
        .map(|h| render_file_history_panel(h, colors, cx.theme().mono_font_family.clone()));
    let content = content::render_diff_content(props, callbacks, &flags, colors, cx);

    div()
        .flex_1()
        .size_full()
        .min_w_0()
        .bg(colors.background)
        .text_color(colors.foreground)
        .flex()
        .flex_col()
        .debug_selector(|| "diff-view".into())
        .child(header)
        .children(conflict_bar)
        .children(submodule_conflict_bar)
        .children(hunk_bar)
        .child(
            div()
                .flex_1()
                .w_full()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_row()
                .child(content)
                .children(history_panel),
        )
}
