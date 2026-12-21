mod blame;
mod conflict_bar;
mod content;
mod file_history;
mod header;
mod hunk_bar;
mod interaction;
mod markdown;
mod overview;
mod review_popover;
mod submodule;
mod types;
mod viewport;

#[cfg(test)]
mod tests;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::diff::DiffMode;
use gpui_kit::prelude::*;
use gpui_kit::{App, div};

#[cfg(test)]
use self::markdown::render_markdown_preview;
#[cfg(test)]
use self::submodule::render_submodule_diff;
#[cfg(test)]
use crate::ui::image_viewer::{ImageViewCallbacks, ImageViewState, render_image_diff_view};
#[cfg(test)]
use githunk_core::{ImageDiff, SubmoduleDiff};
#[cfg(test)]
use gpui_kit::component::diff::{DiffLinePosition, DiffSide};
#[cfg(test)]
use gpui_kit::px;
#[cfg(test)]
use std::rc::Rc;
#[cfg(test)]
use std::sync::Arc;

pub use self::blame::{
    clear_blame_render_cache, render_blame_annotation, render_idea_blame_container,
    render_idea_blame_view,
};
pub use self::file_history::render_file_history_panel;
pub use self::interaction::{
    compute_horizontal_auto_scroll_delta, compute_vertical_auto_scroll_delta, selection_auto_scroll,
};
pub use self::markdown::cached_shared_markdown;
pub use self::overview::{
    DIFF_OVERVIEW_MARKER_OPACITY, compute_overview_marker_fractions, first_diff_change_position,
};
pub use self::review_popover::{
    ReviewGutterMarkerKind, build_review_decorations, build_review_gutter_markers,
    classify_review_gutter_marker, review_view_popover_header_label,
};
pub use self::types::{
    BeginLineCommentCallback, BlameAnnotatePreviousCallback, BlameCloseDetailCallback,
    BlameOpenCommitCallback, BlameRowContextMenuCallback, BlameToggleLineCallback, BlameViewLayer,
    CancelReviewCommentCallback, CodePointerCallbacks, ConflictApplyAllCallback,
    ConflictModeCallback, ConflictStepCallback, ConflictViewLayer, CopyAnnotationCallback,
    DeleteAnnotationCallback, DiffClickCallback, DiffCodeContextMenuCallback,
    DiffCodeHoverExitCallback, DiffCodeMouseDownCallback, DiffCodeMouseUpCallback,
    DiffInlineModeCallback, DiffLineClickCallback, DiffLineHoverCallback, DiffModeCallback,
    DiffPatchCallback, DiffSaveResolvedCallback, DiffSelectHunkCallback, DiffSplitRatioCallback,
    DiffStateCallback, DiffSubmoduleCallback, DiffSubmoduleConflictCallback, DiffTextHoverCallback,
    DiffViewerCallbacks, DiffViewerProps, EditAnnotationCallback, FileHistoryRevisionCallback,
    FileHistorySelectionCallback, FileHistoryViewLayer, JumpSnippetCallback, RemoveSnippetCallback,
    ReviewAnnotationData, ReviewDiffLayer, ReviewPopoverComposerData, ReviewSnippetChipData,
    SaveReviewCommentCallback, SetReviewCategoryCallback, SetReviewSeverityCallback,
    SplitEmptySide, StartAppendSnippetCallback, ToggleResolvedAnnotationCallback,
    ToggleReviewPopoverCallback, split_empty_side,
};
pub use self::viewport::{
    BottomSpacerBounds, DIFF_BOTTOM_SCROLL_SPACE_FALLBACK, DIFF_BOTTOM_SPACER_ID,
    bottom_spacer_annotation, bottom_spacer_border_mask_x_range, bottom_spacer_height_for,
    bottom_spacer_opposite_pane_x_range, bottom_spacer_rows_for, compute_bottom_spacer_height,
    compute_bottom_spacer_rows, diff_row_height, new_bottom_spacer_bounds, render_bottom_spacer,
    render_bottom_spacer_border_mask, render_viewport_height_observer,
    split_bottom_spacer_empty_opposite_side, split_divider_seam_x,
};

pub(super) struct DiffViewFlags {
    pub(super) mode: DiffMode,
    pub(super) has_markdown: bool,
    pub(super) has_image: bool,
    pub(super) is_submodule_conflict: bool,
    pub(super) is_conflict_view: bool,
    pub(super) conflict_mode: crate::settings::ConflictViewMode,
    pub(super) showing_structured_conflict: bool,
    pub(super) showing_markdown_preview: bool,
    pub(super) showing_image_visual: bool,
    pub(super) showing_text_diff: bool,
    pub(super) showing_blame_view: bool,
}

impl DiffViewFlags {
    fn from_props(props: &DiffViewerProps, cx: &App) -> Self {
        let mode = props.diff_state.read(cx).mode();
        let has_markdown = props.markdown_preview.is_some() || props.markdown_before.is_some();
        let has_image = props.image.is_some();
        let is_submodule = props.submodule.is_some();
        let is_submodule_conflict =
            props.is_worktree && props.change_is_conflict && props.has_diff && is_submodule;
        let is_conflict_view = props.is_worktree
            && props.change_is_conflict
            && props.has_diff
            && !is_submodule
            && !has_image;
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
        let showing_markdown_preview =
            props.has_diff && has_markdown && props.markdown_preview_active && !is_conflict_view;
        let showing_image_visual = props.has_diff && has_image;
        let showing_text_diff = props.has_diff
            && !is_submodule
            && !showing_markdown_preview
            && !showing_image_visual
            && !showing_structured_conflict;
        let showing_blame_view =
            showing_text_diff && props.blame.as_ref().is_some_and(|b| b.enabled);

        Self {
            mode,
            has_markdown,
            has_image,
            is_submodule_conflict,
            is_conflict_view,
            conflict_mode,
            showing_structured_conflict,
            showing_markdown_preview,
            showing_image_visual,
            showing_text_diff,
            showing_blame_view,
        }
    }
}

pub fn clear_diff_viewer_caches() {
    clear_blame_render_cache();
    overview::clear_overview_caches();
    markdown::clear_markdown_caches();
}

pub fn render_diff(
    props: DiffViewerProps,
    callbacks: DiffViewerCallbacks,
    cx: &App,
) -> impl IntoElement {
    let flags = DiffViewFlags::from_props(&props, cx);
    let colors = cx.theme().colors;

    let header = header::render_diff_header(&props, &callbacks, &flags, colors, cx);
    let conflict_bar = conflict_bar::render_conflict_bar(&props, &callbacks, &flags, colors, cx);
    let submodule_conflict_bar =
        conflict_bar::render_submodule_conflict_bar(&props, &callbacks, &flags, colors);
    let hunk_bar = (props.is_worktree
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
        .map(|h| render_file_history_panel(h, colors));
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
