pub mod command_palette;
pub mod commit_box;
pub mod commit_detail;
pub mod commit_graph;
pub mod commit_menu;
pub mod diff_viewer;
pub mod external_apps;
pub mod file_preview;
pub mod file_tree;
pub mod hub;
pub mod layout_popover;
pub mod pane_stack;
pub mod rebase_dialog;
pub mod remote_dialog;
pub mod repo_dialogs;
pub mod search_options;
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

pub use githunk_diff::{
    DiffDocumentFile, FOLD_LANE_WIDTH, LINE_NUMBER_PAD_X, MIN_LINE_NUMBER_DIGITS, RedrawCallback,
    editor_gutter_style, line_number_column_width, unified_line_number_column_width,
};

pub use command_palette::{
    COMMAND_PALETTE_MRU_LIMIT, CommandPaletteAction, CommandPaletteCatalog,
    CommandPaletteCloseCallback, CommandPaletteExecuteCallback, CommandPaletteExternalApp,
    CommandPaletteQueryProvider, CommandPaletteRecentRepository, CommandPaletteRepoSnapshot,
    CommandPaletteSnapshot, CommandPaletteSubmodule, CommandPaletteSwitchModeCallback,
    CommandPaletteView, CommandPaletteWorktree, PaletteQueryMode, PluginCommandItem,
    create_inline_command_palette, open_command_palette,
};
pub use commit_box::{
    CommitBoxProps, CommitSummaryCounterView, apply_conventional_commit_type, join_commit_message,
    split_commit_message, split_pasted_summary,
};
pub use commit_detail::{
    CommitAuthorPresentation, CommitDetailCallbacks, CommitDetailProps,
    render as render_commit_detail, render_files_body as render_commit_detail_files_body,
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
pub use diff_viewer::{
    BlameViewLayer, CodePointerCallbacks, ConflictViewLayer, DiffCodeContextMenuCallback,
    DiffOverlayLayer, DiffViewerCallbacks, DiffViewerProps, FileHistoryViewLayer,
    InlineBlameCallbacks, InlineBlameData, InlineBlameDetail, InlineBlameDiffKind,
    InlineBlameDiffLine, clear_blame_render_cache, clear_diff_viewer_caches,
    extract_mini_diff_snippet, format_blame_datetime, format_relative_time, render_diff,
    render_inline_blame_trailing,
};
pub use file_preview::{
    FilePreviewCallbacks, FilePreviewLineTrailingRenderFn, FilePreviewProps, render_file_preview,
};
pub use file_tree::{
    ChangeSection, ChangeStatusMaps, ChangedFilesIndex, FileTreeCallbacks, FileTreeProps,
    FileTreeView, RepoFilesCallbacks, RepoFilesProps, ThemePlugin, all_file_items_expanded,
    build_change_status_maps, build_commit_items, build_repo_file_items_with_options,
    build_section_change_items, build_section_change_items_in_mode, change_expansion_ids,
    commit_expansion_ids, commit_items_all_expanded, file_path_from_tree_id,
    file_selection_from_item_id, prepare_repo_file_tree_with_options, render_change_section_body,
    render_change_section_header, render_changed_files_toolbar, render_repo_files,
    repo_file_expansion_ids, repo_items_all_expanded, selected_file_id_for_section,
    selected_item_id_for_section, selected_tree_item_id, set_global_file_icon_registry,
};
pub use githunk_diff::conflict as conflict_editor;
pub use githunk_diff::detect_language;
pub use githunk_diff::search as diff_search;
pub use githunk_diff::{
    ConflictActionCallback, ConflictHunkChoice, ConflictHunkChoiceCallback,
    ConflictHunkSideCallback, ConflictLineClickCallback, ConflictLineContextMenuCallback,
    ConflictPaneScroll, ConflictSegment, ConflictSide, ConflictWordSelectCallback,
    ConflictWorkspaceCallbacks, ConflictWorkspaceProps, ThreeWayConflictModel,
    clear_conflict_editor_caches, clear_image_viewer_cache, configure_conflict_result_scrollbar,
    conflict_inline_row_index_for_hunk, conflict_row_index_for_hunk, conflict_row_index_for_line,
    conflict_side_line_numbers, render_conflict_workspace,
};
pub use githunk_diff::{
    DiffSearchBarCallbacks, DiffSearchOverlayProps, DiffSearchPaneProps, DiffSearchState,
    EditorSearchBarCallbacks, EditorSearchBarProps, SideLinesCache, files_fingerprint_fast,
    normalize_selection_term, render_diff_search_overlays, render_editor_search_overlay,
};
pub use hub::{
    HubActionButtonsCallbacks, HubActionButtonsProps, HubBatchPullState, HubCallbacks,
    HubExternalApp, HubOriginConnectionState, HubOriginFilter, HubProps, HubRepoBadgeState,
    HubRepoOriginMeta, HubRepoSyncMeta, PluginActionItem, render as render_hub,
    render_hub_action_buttons,
};
pub use layout_popover::{
    LayoutControlCallbacks, LayoutControlProps, render_layout_popover_button,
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
