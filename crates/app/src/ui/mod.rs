mod command_palette;
pub(crate) mod commit_box;
mod commit_detail;
pub(crate) mod commit_graph;
mod commit_menu;
mod conflict_editor;
mod diff_search;
mod diff_viewer;
mod editor_intelligence;
mod file_preview;
mod hub;
mod image_viewer;
mod language;
mod log_panel;
mod pane_stack;
mod rebase_dialog;
mod remote_dialog;
mod repo_dialogs;
mod settings;
pub(crate) mod sidebar;
mod sidebar_branches;
mod workspace_dialog;
mod workspace_dock;

/// Single-family monospace font name understood natively by GPUI's font loader
/// (passing a CSS comma-separated fallback stack triggers per-frame load warnings).
#[cfg(target_os = "macos")]
pub(crate) const MONO_FONT_FAMILY: &str = "Menlo";
#[cfg(not(target_os = "macos"))]
pub(crate) const MONO_FONT_FAMILY: &str = "Consolas";

pub(crate) type RedrawCallback = std::rc::Rc<dyn Fn(&mut gpui_kit::App)>;

pub(crate) use command_palette::{
    COMMAND_PALETTE_MRU_LIMIT, CommandPaletteAction, CommandPaletteExternalApp,
    CommandPalettePetSnapshot, CommandPaletteRepoSnapshot, CommandPaletteSnapshot,
    CommandPaletteSubmodule, CommandPaletteView, CommandPaletteWorktree, open_command_palette,
};
#[cfg(test)]
pub(crate) use command_palette::{CommandPaletteCatalog, PaletteQueryMode};
pub(crate) use commit_box::{
    CommitBoxProps, CommitSummaryCounterView, apply_conventional_commit_type, join_commit_message,
    split_commit_message, split_pasted_summary,
};
pub(crate) use commit_detail::{
    CommitDetailCallbacks, CommitDetailProps, ReviewActionCallback, ReviewBarCallbacks,
    ReviewBarProps, ReviewBoolCallback, ReviewFilterCallback, ReviewStringCallback,
    ReviewStringWindowCallback, ReviewVerdictCallback, ReviewWindowActionCallback,
    render as render_commit_detail, render_files_body as render_commit_detail_files_body,
    render_review_bar_pane_parts,
};
pub(crate) use commit_graph::{
    AuthorFilterComboboxState, AuthorFilterStore, CommitGraphBodyHost, CommitGraphBodyView,
    CommitGraphCallbacks, CommitGraphProps,
    DEFAULT_COLUMN_WIDTHS as DEFAULT_COMMIT_GRAPH_COLUMN_WIDTHS, author_filter_control,
    author_filter_scope_is_active, available_table_width_for, commit_row_offset_for_tab,
    format_date as format_commit_date, render as render_commit_graph, reset_column_widths_for,
    resize_column_widths_for, reveal_commit_lane,
};
pub(crate) use commit_menu::CommitMenuHost;
pub(crate) use conflict_editor::{
    ConflictActionCallback, ConflictHunkChoice, ConflictHunkChoiceCallback,
    ConflictHunkSideCallback, ConflictLineClickCallback, ConflictLineContextMenuCallback,
    ConflictPaneScroll, ConflictSegment, ConflictSide, ConflictWordSelectCallback,
    ConflictWorkspaceCallbacks, ConflictWorkspaceProps, ThreeWayConflictModel,
    clear_conflict_editor_caches, configure_conflict_result_scrollbar,
    conflict_inline_row_index_for_hunk, conflict_row_index_for_hunk, conflict_row_index_for_line,
    conflict_side_line_numbers, render_conflict_workspace,
};
pub(crate) use diff_search::{
    DiffSearchBarCallbacks, DiffSearchOverlayProps, DiffSearchPaneProps, DiffSearchState,
    SideLinesCache, files_fingerprint_fast, normalize_selection_term, render_diff_search_overlays,
};
pub(crate) use diff_viewer::{
    BeginLineCommentCallback, BlameViewLayer, CancelReviewCommentCallback, CodePointerCallbacks,
    ConflictViewLayer, CopyAnnotationCallback, DeleteAnnotationCallback,
    DiffCodeContextMenuCallback, DiffViewerCallbacks, DiffViewerProps, EditAnnotationCallback,
    FileHistoryViewLayer, ReviewAnnotationData, ReviewDiffLayer, ReviewPopoverComposerData,
    SaveReviewCommentCallback, SetReviewCategoryCallback, SetReviewSeverityCallback,
    ToggleResolvedAnnotationCallback, ToggleReviewPopoverCallback, clear_blame_render_cache,
    clear_diff_viewer_caches, first_diff_change_position, render_diff,
};
#[cfg(test)]
pub(crate) use diff_viewer::{
    ReviewGutterMarkerKind, build_review_decorations, build_review_gutter_markers,
    classify_review_gutter_marker, review_view_popover_header_label,
};
pub(crate) use editor_intelligence::{
    CONFLICT_DIAGNOSTICS_DEBOUNCE, configure_editor_intelligence, sync_editor_diagnostics,
};
pub(crate) use file_preview::{FilePreviewCallbacks, FilePreviewProps, render_file_preview};
pub(crate) use githunk_file_tree::{
    ChangeSection, ChangeStatusMaps, ChangedFilesIndex, FileTreeCallbacks, FileTreeProps,
    FileTreeView, build_change_status_maps, build_commit_items, build_section_change_items,
    change_expansion_ids, commit_expansion_ids, file_path_from_tree_id,
    file_selection_from_item_id, render_change_section_body, render_change_section_header,
    render_changed_files_toolbar, selected_file_id_for_section, selected_item_id_for_section,
    selected_tree_item_id,
};
pub(crate) use githunk_terminal::{TerminalView, TerminalViewEvent};
pub(crate) use hub::{
    HubBatchPullState, HubCallbacks, HubProps, HubRepoBadgeState, HubRepoSyncMeta,
    render as render_hub,
};
pub(crate) use image_viewer::{
    ImageViewCallbacks, ImageViewState, clear_image_viewer_cache, image_view_key_for_diff,
    image_view_key_for_side,
};
pub(crate) use language::detect_language;
pub(crate) use log_panel::{
    AppLogCache, AppLogFilter, LogPanelCallbacks, LogPanelProps, ReflogRecoveryAction,
    RepoLogCache, TerminalTabItem, build_app_log_cache, build_repo_log_cache,
    render as render_log_panel, render_list_body as render_log_panel_list_body,
};
pub(crate) use pane_stack::{
    AccordionPane, AccordionPaneStackState, collapsible_section_header, render_accordion_pane_stack,
};
pub(crate) use rebase_dialog::open_interactive_rebase_dialog;
pub(crate) use repo_dialogs::{open_clone_repository_dialog, open_init_repository_dialog};
pub(crate) use settings::{
    AuthorAliasGroupRowProps, BranchGroupingRuleRowProps, SettingsCallbacks, SettingsProps,
    render as render_settings,
};
pub(crate) use workspace_dialog::open_workspace_dialog;
pub(crate) use workspace_dock::{
    DockLayoutSnapshot, INSPECTOR_DEFAULT_WIDTH, LOG_PANEL_DEFAULT_HEIGHT, WorkspaceDock,
    WorkspaceDockCallbacks, WorkspaceDockInitialLayout, WorkspaceDockRenderProps,
};
