rust_i18n::i18n!("locales", fallback = "en");
pub(crate) use rust_i18n::t;

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

pub fn diff_search_placeholder() -> String {
    crate::t!("search.placeholder").into_owned()
}

pub mod auto_scroll;
mod blink;
mod code_cell;
pub mod conflict;
pub mod document;
mod folding;
mod h_scrollbar;
pub mod highlight;
pub mod image;
pub mod image_renderer;
mod indent_guides;
pub mod labels;
pub mod language;
pub mod line_render;
pub mod markdown;
pub mod overlay;
pub mod overview;
pub mod renderer;
mod row_chrome;
pub mod search;
pub mod state;
pub mod syntax_highlighter;
pub mod toolbar;
pub mod types;
pub mod view;
pub mod viewport;

#[cfg(test)]
mod behavior_tests;
#[cfg(test)]
mod parity_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod ux_behavior_tests;

pub use auto_scroll::{
    compute_horizontal_auto_scroll_delta, compute_vertical_auto_scroll_delta, selection_auto_scroll,
};
pub use conflict::{
    CONFLICT_RESULT_RIGHT_INSET, ConflictActionCallback, ConflictEditorLabels, ConflictHunk,
    ConflictHunkChoice, ConflictHunkChoiceCallback, ConflictHunkSideCallback,
    ConflictLineClickCallback, ConflictLineContextMenuCallback, ConflictLineTrailingRenderFn,
    ConflictPaneScroll, ConflictSegment, ConflictSide, ConflictStages, ConflictViewMode,
    ConflictWordSelectCallback, ConflictWorkspaceCallbacks, ConflictWorkspaceProps,
    ThreeWayConflictModel, changed_relative_to_base, clear_conflict_editor_caches,
    configure_conflict_result_scrollbar, conflict_inline_row_index_for_hunk,
    conflict_row_index_for_hunk, conflict_row_index_for_line, conflict_side_line_numbers,
    render_conflict_workspace, step_sorted_line_numbers,
};
pub use document::{
    DiffDocument, DiffDocumentFile, DiffFileStatus, DiffHunk, DiffSearchMatch, DiffSearchOptions,
    DiffSelection, DiffSourceLine, DiffTextAnchor, DisplayRow, DisplayRowKind, ExpandDirection,
    ExpandedGap, InHunkFoldState, ProjectedDiff, ProjectionOptions, SplitCell, StyleLayer,
    build_editable_diff_file, build_unified_patch_from_texts, copy_hunk_between_texts,
    extract_selected_text, has_word_boundaries, is_word_char, merge_line_intervals,
    parse_hunk_header, parse_unified_patch, project_document, search_document, search_line,
    search_lines, word_range,
};
pub use highlight::{
    MAX_SYNTAX_HIGHLIGHT_BYTES, MAX_SYNTAX_HIGHLIGHT_LINE_BYTES, clear_native_diff_highlight_cache,
    exceeds_syntax_highlight_limits, is_unchanged_two_sided_diff,
    should_bypass_syntax_highlighting,
};
pub use image::{
    DiffImageFormat, ImageDiff, ImageDiffLabels, ImageDiffSide, ImageViewActionCallback,
    ImageViewCallbacks, ImageViewDragCallback, ImageViewState, ImageViewZoomCallback,
    MAX_IMAGE_ZOOM, MIN_IMAGE_ZOOM, clear_image_viewer_cache, image_view_key_for_diff,
    image_view_key_for_side, render_image_diff_view, render_single_image_view, to_gpui_image,
};
pub use image_renderer::{ImageDiffRenderer, ImageDiffView};
pub use labels::{CountLabelFn, DiffLabels};
pub use language::detect_language;
pub use line_render::{
    ExpandContextCallback, FileViewedCallback, GutterAddCommentCallback, HunkActionRenderFn,
    LineClickCallback, LineHoverCallback, SplitRatioChangeCallback, TextHoverCallback,
};
pub use markdown::{
    MarkdownDiffLabels, MarkdownDiffRenderer, MarkdownDiffRow, MarkdownDiffView,
    align_markdown_blocks, cached_shared_markdown, clear_markdown_caches, render_markdown_diff,
    split_markdown_blocks,
};
pub use overlay::{
    DiffDecoration, DiffGutterLane, DiffOverlayLayer, DiffSpanHighlight, FileHeaderActionRenderFn,
    GutterLaneRenderFn, GutterMarkerRenderFn, InlineWidgetRenderFn, LineTrailingRenderFn,
};
pub use overview::{
    DIFF_OVERVIEW_MARKER_OPACITY, DiffOverviewKind, DiffOverviewMarker,
    compute_overview_marker_fractions, extract_overview_markers, first_change_position,
};
pub use renderer::{
    DiffBlobFuture, DiffBlobLoader, DiffBlobSource, DiffRenderInput, DiffRenderer,
    DiffRendererDescriptor, DiffRendererRegistry, DiffRendererViewSlot, DiffSideResource,
};
pub use search::{
    DiffSearchBarCallbacks, DiffSearchOverlayProps, DiffSearchPaneProps,
    DiffSearchSideClickCallback, DiffSearchSideStepCallback, DiffSearchState,
    EditorSearchBarCallbacks, EditorSearchBarProps, EditorSearchClickCallback,
    EditorSearchStepCallback, SideLinesCache, SingleSideSearchState, files_fingerprint_fast,
    find_matches, find_selection_matches, normalize_selection_term, render_diff_search_overlays,
    render_editor_search_overlay,
};
pub use state::{
    CustomSyntaxHighlighterFn, DEFAULT_DIFF_SPLIT_RATIO, DIFF_SPLIT_RATIO_MAX,
    DIFF_SPLIT_RATIO_MIN, DiffViewportAnchor, EditableCaretMotion, NativeDiffEvent,
    NativeDiffState,
};
pub use syntax_highlighter::{SyntaxHighlighter, highlight_source, warm_up_syntax_set};
pub use toolbar::{DiffToolbarCallbacks, DiffToolbarLabels, DiffToolbarProps, render_diff_toolbar};
pub use types::{
    DiffHunkHeaderMode, DiffInlineSlotAnchor, DiffInlineSlotTarget, DiffInlineUnit,
    DiffLinePosition, DiffLineRange, DiffMode, DiffSide, DiffTextPosition, InlineSlotLayout,
    LineKind, MAX_DISPLAY_LINE_BYTES, extract_code_excerpt_from_full_patch,
    extract_code_excerpt_from_source_lines, truncate_display_line,
};
pub use view::NativeDiff;
pub use viewport::{
    CODE_VIEW_PADDING_Y, DIFF_BOTTOM_SCROLL_SPACE_FALLBACK, FOLD_LANE_WIDTH, LINE_NUMBER_PAD_X,
    MIN_LINE_NUMBER_DIGITS, RedrawCallback, bottom_spacer_height_for, bottom_spacer_rows_for,
    compute_bottom_spacer_height, compute_bottom_spacer_rows, diff_row_height, editor_gutter_style,
    line_number_column_width, render_viewport_height_observer, unified_line_number_column_width,
};

/// Returns `true` when an unbound keystroke would otherwise fall through on
/// macOS into `NSTextInputContext::handleEvent:` and open the IME candidate
/// popup on a focused read-only view that has no `ElementInputHandler`.
///
/// Modifier chords (`Cmd`/`Ctrl`/`Alt`/`Fn`) and control/navigation keys
/// (`Esc`, `Enter`, `Tab`, arrows, `Backspace`, etc.) are excluded so ancestor
/// shortcuts and system key equivalents continue to propagate normally.
pub(crate) fn should_swallow_read_only_text_key(keystroke: &gpui_kit::Keystroke) -> bool {
    let mods = keystroke.modifiers;
    !mods.platform
        && !mods.control
        && !mods.alt
        && !mods.function
        && keystroke
            .key_char
            .as_deref()
            .is_some_and(|text| !text.is_empty() && text.chars().all(|c| !c.is_control()))
}

#[cfg(test)]
mod i18n_tests {
    use super::*;

    #[test]
    fn set_locale_switches_default_labels_and_placeholder() {
        set_locale("zh-CN");
        assert_eq!(DiffLabels::default().viewed.as_ref(), "已审阅");
        assert_eq!(
            (DiffLabels::default().expand_up)(5).as_ref(),
            "向上展开 5 行"
        );
        assert_eq!(DiffToolbarLabels::default().mode_split.as_ref(), "并排");
        assert_eq!(
            ConflictEditorLabels::default().accept_current.as_ref(),
            "采用当前"
        );
        assert_eq!(diff_search_placeholder(), "查找…");

        set_locale("en");
        assert_eq!(DiffLabels::default().viewed.as_ref(), "Viewed");
        assert_eq!((DiffLabels::default().expand_up)(5).as_ref(), "Expand up 5");
        assert_eq!(DiffToolbarLabels::default().mode_split.as_ref(), "Split");
        assert_eq!(
            ConflictEditorLabels::default().accept_current.as_ref(),
            "Accept Current"
        );
        assert_eq!(diff_search_placeholder(), "Find…");
    }

    #[test]
    fn read_only_text_key_swallow_blocks_ime_without_breaking_shortcuts_or_navigation() {
        let keystroke = |key: &str, key_char: Option<&str>, modifiers: gpui_kit::Modifiers| {
            gpui_kit::Keystroke {
                key: key.to_string(),
                key_char: key_char.map(str::to_string),
                modifiers,
            }
        };

        // Plain and shifted printable characters must be swallowed so macOS
        // does not fall through to NSTextInputContext and pop up the IME box.
        assert!(should_swallow_read_only_text_key(&keystroke(
            "a",
            Some("a"),
            gpui_kit::Modifiers::none()
        )));
        assert!(should_swallow_read_only_text_key(&keystroke(
            "a",
            Some("A"),
            gpui_kit::Modifiers::shift()
        )));
        assert!(should_swallow_read_only_text_key(&keystroke(
            "space",
            Some(" "),
            gpui_kit::Modifiers::none()
        )));

        // Modifier shortcuts must continue propagating.
        assert!(!should_swallow_read_only_text_key(&keystroke(
            "w",
            Some("w"),
            gpui_kit::Modifiers::command()
        )));
        assert!(!should_swallow_read_only_text_key(&keystroke(
            "c",
            Some("c"),
            gpui_kit::Modifiers::control()
        )));
        assert!(!should_swallow_read_only_text_key(&keystroke(
            "a",
            Some("a"),
            gpui_kit::Modifiers::alt()
        )));
        assert!(!should_swallow_read_only_text_key(&keystroke(
            "f",
            Some("f"),
            gpui_kit::Modifiers::function()
        )));

        // Control and navigation keys must continue propagating.
        assert!(!should_swallow_read_only_text_key(&keystroke(
            "enter",
            Some("\n"),
            gpui_kit::Modifiers::none()
        )));
        assert!(!should_swallow_read_only_text_key(&keystroke(
            "tab",
            Some("\t"),
            gpui_kit::Modifiers::none()
        )));
        assert!(!should_swallow_read_only_text_key(&keystroke(
            "escape",
            None,
            gpui_kit::Modifiers::none()
        )));
        assert!(!should_swallow_read_only_text_key(&keystroke(
            "up",
            None,
            gpui_kit::Modifiers::none()
        )));
        assert!(!should_swallow_read_only_text_key(&keystroke(
            "backspace",
            None,
            gpui_kit::Modifiers::none()
        )));
    }
}
