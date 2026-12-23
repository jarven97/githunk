pub mod auto_scroll;
mod code_cell;
pub mod conflict;
pub mod document;
mod h_scrollbar;
pub mod highlight;
pub mod hover_popover;
pub mod image;
pub mod labels;
pub mod language;
pub mod line_render;
pub mod markdown;
pub mod overlay;
pub mod overview;
pub mod state;
pub mod toolbar;
pub mod types;
pub mod view;
pub mod viewport;

#[cfg(test)]
mod behavior_tests;
#[cfg(test)]
mod tests;

pub use auto_scroll::{
    compute_horizontal_auto_scroll_delta, compute_vertical_auto_scroll_delta, selection_auto_scroll,
};
pub use conflict::{
    CONFLICT_RESULT_RIGHT_INSET, ConflictActionCallback, ConflictEditorLabels, ConflictHunk,
    ConflictHunkChoice, ConflictHunkChoiceCallback, ConflictHunkSideCallback,
    ConflictLineClickCallback, ConflictLineContextMenuCallback, ConflictPaneScroll,
    ConflictSegment, ConflictSide, ConflictStages, ConflictViewMode, ConflictWordSelectCallback,
    ConflictWorkspaceCallbacks, ConflictWorkspaceProps, ThreeWayConflictModel,
    changed_relative_to_base, clear_conflict_editor_caches, configure_conflict_result_scrollbar,
    conflict_inline_row_index_for_hunk, conflict_row_index_for_hunk, conflict_row_index_for_line,
    conflict_side_line_numbers, render_conflict_workspace, step_sorted_line_numbers,
};
pub use document::{
    DiffConflictBlock, DiffConflictResolution, DiffDocument, DiffDocumentFile, DiffFileStatus,
    DiffHunk, DiffSearchMatch, DiffSearchOptions, DiffSelection, DiffSourceLine, DiffTextAnchor,
    DisplayRow, DisplayRowKind, ExpandDirection, ExpandedGap, InHunkFoldState, ProjectedDiff,
    ProjectionOptions, SplitCell, StyleLayer, extract_selected_text, has_word_boundaries,
    is_word_char, merge_line_intervals, parse_conflict_blocks, parse_hunk_header,
    parse_unified_patch, project_document, resolve_conflict_text, search_document, search_line,
    search_lines, word_range,
};
pub use highlight::clear_native_diff_highlight_cache;
pub use hover_popover::{DiffHoverPopover, DiffHoverProviderFn};
pub use image::{
    DiffImageFormat, ImageDiff, ImageDiffLabels, ImageDiffSide, ImageViewActionCallback,
    ImageViewCallbacks, ImageViewDragCallback, ImageViewState, ImageViewZoomCallback,
    MAX_IMAGE_ZOOM, MIN_IMAGE_ZOOM, clear_image_viewer_cache, image_view_key_for_diff,
    image_view_key_for_side, render_image_diff_view, render_single_image_view, to_gpui_image,
};
pub use labels::{CountLabelFn, DiffLabels};
pub use language::{detect_language, set_extra_languages_hook};
pub use line_render::{
    ExpandContextCallback, FileViewedCallback, GutterAddCommentCallback, HunkActionRenderFn,
    LineClickCallback, LineHoverCallback, SplitRatioChangeCallback, TextHoverCallback,
};
pub use markdown::{
    MarkdownDiffLabels, MarkdownDiffRow, align_markdown_blocks, cached_shared_markdown,
    clear_markdown_caches, render_markdown_diff, split_markdown_blocks,
};
pub use overlay::{
    DiffDecoration, DiffGutterLane, DiffOverlayLayer, DiffSpanHighlight, FileHeaderActionRenderFn,
    GutterLaneRenderFn, GutterMarkerRenderFn, InlineWidgetRenderFn,
};
pub use overview::{
    DIFF_OVERVIEW_MARKER_OPACITY, DiffOverviewKind, DiffOverviewMarker,
    compute_overview_marker_fractions, extract_overview_markers, first_change_position,
};
pub use state::{
    CustomSyntaxHighlighterFn, DEFAULT_DIFF_SPLIT_RATIO, DIFF_SPLIT_RATIO_MAX,
    DIFF_SPLIT_RATIO_MIN, NativeDiffEvent, NativeDiffState,
};
pub use toolbar::{DiffToolbarCallbacks, DiffToolbarLabels, DiffToolbarProps, render_diff_toolbar};
pub use types::{
    DiffHunkHeaderMode, DiffInlineSlotAnchor, DiffInlineSlotTarget, DiffInlineUnit,
    DiffLinePosition, DiffLineRange, DiffMode, DiffSide, DiffTextPosition, InlineSlotLayout,
    LineKind, MAX_DISPLAY_LINE_BYTES, extract_code_excerpt_from_full_patch,
    extract_code_excerpt_from_source_lines, truncate_display_line,
};
pub use view::NativeDiff;
pub use viewport::{
    DIFF_BOTTOM_SCROLL_SPACE_FALLBACK, RedrawCallback, bottom_spacer_height_for,
    bottom_spacer_rows_for, compute_bottom_spacer_height, compute_bottom_spacer_rows,
    diff_row_height, render_viewport_height_observer,
};
