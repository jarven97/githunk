pub mod command_palette;
pub mod commit_box;
pub mod commit_detail;
pub mod commit_graph;
pub mod commit_menu;
pub mod conflict_editor;
pub mod diff_search;
pub mod diff_viewer;
pub mod editor_intelligence;
pub mod external_apps;
pub mod file_preview;
pub mod hub;
pub mod image_viewer;
pub mod language;
pub mod log_panel;
pub mod pane_stack;
pub mod rebase_dialog;
pub mod remote_dialog;
pub mod repo_dialogs;
pub mod settings;
pub mod sidebar;
pub mod sidebar_branches;
pub mod status_bar;
pub mod titlebar;
pub mod toolbar;
pub mod workspace_dialog;
pub mod workspace_dock;

#[cfg(target_family = "wasm")]
pub const MONO_FONT_FAMILY: &str = "Fira Mono";
#[cfg(all(not(target_family = "wasm"), target_os = "macos"))]
pub const MONO_FONT_FAMILY: &str = "Menlo";
#[cfg(all(not(target_family = "wasm"), not(target_os = "macos")))]
pub const MONO_FONT_FAMILY: &str = "Consolas";

pub type RedrawCallback = std::rc::Rc<dyn Fn(&mut gpui_kit::App)>;

pub use command_palette::{
    COMMAND_PALETTE_MRU_LIMIT, CommandPaletteAction, CommandPaletteCatalog,
    CommandPaletteCloseCallback, CommandPaletteExecuteCallback, CommandPaletteExternalApp,
    CommandPaletteRepoSnapshot, CommandPaletteSnapshot, CommandPaletteSubmodule,
    CommandPaletteSwitchModeCallback, CommandPaletteView, CommandPaletteWorktree, PaletteQueryMode, PluginCommandItem, create_inline_command_palette,
    open_command_palette,
};
pub use commit_box::{
    CommitBoxProps, CommitSummaryCounterView, apply_conventional_commit_type, join_commit_message,
    split_commit_message, split_pasted_summary,
};
pub use commit_detail::{
    CommitDetailCallbacks, CommitDetailProps, ReviewActionCallback, ReviewBarCallbacks,
    ReviewBarProps, ReviewBoolCallback, ReviewFilterCallback, ReviewStringCallback,
    ReviewStringWindowCallback, ReviewVerdictCallback, ReviewWindowActionCallback,
    render as render_commit_detail, render_files_body as render_commit_detail_files_body,
    render_review_bar_pane_parts,
};
pub use commit_graph::{
    AuthorFilterComboboxState, AuthorFilterStore, CommitGraphBodyHost, CommitGraphBodyView,
    CommitGraphCallbacks, CommitGraphProps,
    DEFAULT_COLUMN_WIDTHS as DEFAULT_COMMIT_GRAPH_COLUMN_WIDTHS, author_filter_control,
    author_filter_scope_is_active, available_table_width_for, commit_row_offset_for_tab,
    format_date as format_commit_date, render as render_commit_graph, reset_column_widths_for,
    resize_column_widths_for, reveal_commit_lane,
};
pub use commit_menu::CommitMenuHost;
pub use conflict_editor::{
    ConflictActionCallback, ConflictHunkChoice, ConflictHunkChoiceCallback,
    ConflictHunkSideCallback, ConflictLineClickCallback, ConflictLineContextMenuCallback,
    ConflictPaneScroll, ConflictSegment, ConflictSide, ConflictWordSelectCallback,
    ConflictWorkspaceCallbacks, ConflictWorkspaceProps, ThreeWayConflictModel,
    clear_conflict_editor_caches, configure_conflict_result_scrollbar,
    conflict_inline_row_index_for_hunk, conflict_row_index_for_hunk, conflict_row_index_for_line,
    conflict_side_line_numbers, render_conflict_workspace,
};
pub use diff_search::{
    DiffSearchBarCallbacks, DiffSearchOverlayProps, DiffSearchPaneProps, DiffSearchState,
    SideLinesCache, files_fingerprint_fast, normalize_selection_term, render_diff_search_overlays,
};
pub use diff_viewer::{
    BeginLineCommentCallback, BlameViewLayer, CancelReviewCommentCallback, CodePointerCallbacks,
    ConflictViewLayer, CopyAnnotationCallback, DeleteAnnotationCallback,
    DiffCodeContextMenuCallback, DiffViewerCallbacks, DiffViewerProps, EditAnnotationCallback,
    FileHistoryViewLayer, JumpSnippetCallback, RemoveSnippetCallback, ReviewAnnotationData,
    ReviewDiffLayer, ReviewPopoverComposerData, ReviewSnippetChipData, SaveReviewCommentCallback,
    SetReviewCategoryCallback, SetReviewSeverityCallback, StartAppendSnippetCallback,
    ToggleResolvedAnnotationCallback, ToggleReviewPopoverCallback, clear_blame_render_cache,
    clear_diff_viewer_caches, first_diff_change_position, render_diff,
};
pub use editor_intelligence::{
    CONFLICT_DIAGNOSTICS_DEBOUNCE, configure_editor_intelligence, sync_editor_diagnostics,
};
pub use file_preview::{FilePreviewCallbacks, FilePreviewProps, render_file_preview};
pub use githunk_file_tree::{
    ChangeSection, ChangeStatusMaps, ChangedFilesIndex, FileTreeCallbacks, FileTreeProps,
    FileTreeView, build_change_status_maps, build_commit_items, build_section_change_items,
    build_section_change_items_in_mode, change_expansion_ids, commit_expansion_ids, file_path_from_tree_id,
    file_selection_from_item_id, render_change_section_body, render_change_section_header,
    render_changed_files_toolbar, selected_file_id_for_section, selected_item_id_for_section,
    selected_tree_item_id,
};
pub use hub::{
    HubBatchPullState, HubCallbacks, HubExternalApp, HubOriginConnectionState, HubOriginFilter,
    HubProps, HubRepoBadgeState, HubRepoOriginMeta, HubRepoSyncMeta, PluginActionItem,
    render as render_hub,
};
pub use image_viewer::{
    ImageViewCallbacks, ImageViewState, clear_image_viewer_cache, image_view_key_for_diff,
    image_view_key_for_side,
};
pub use language::detect_language;
pub use log_panel::{
    AppLogCache, AppLogFilter, ClearAppLogCallback, ClearRepoLogCallback, DraggedTerminalTab,
    LogPanelCallbacks, LogPanelProps, LogWindowCallback, OpenDirCallback, ReflogActionCallback,
    ReflogRecoveryAction, ReflogRefreshCallback, SelectAppLogFilterCallback,
    SelectBottomTabCallback, TerminalDragAutoScrollCallback, TerminalDragIndicatorCallback,
    TerminalDropCallback, TerminalDropIndicatorCallback, TerminalIndexCallback, TerminalTabItem,
    ToggleExpandEntryCallback, ToggleLogFilterCallback, build_app_log_cache, build_repo_log_cache,
    render as render_log_panel, render_list_body as render_log_panel_list_body,
};
pub use pane_stack::{
    AccordionPane, AccordionPaneStackState, collapsible_section_header, render_accordion_pane_stack,
};
pub use rebase_dialog::{RebaseSubmitCallback, open_interactive_rebase_dialog};
pub use repo_dialogs::{
    CloneRepositoryCallback, InitRepositoryCallback, open_clone_repository_dialog,
    open_clone_repository_dialog_with_url, open_init_repository_dialog, resolve_clone_destination,
    validate_clone_form, validate_init_form,
};
pub use workspace_dialog::{WorkspaceDeleteCallback, WorkspaceSaveCallback, open_workspace_dialog};
pub use workspace_dock::{
    ActivityBarDropEdge, ActivityBarItem, ActivityBarTarget, DockLayoutSnapshot,
    INSPECTOR_DEFAULT_WIDTH, LOG_PANEL_DEFAULT_HEIGHT, WorkspaceDock, WorkspaceDockCallbacks,
    WorkspaceDockInitialLayout, WorkspaceDockRenderProps, builtin_activity_bar_icon,
};
