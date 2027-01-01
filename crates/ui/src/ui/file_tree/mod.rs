pub mod changed_files;
pub mod git_builder;
pub mod icon_plugin;
pub mod repo_files;

pub use self::changed_files::{
    FileTreeActionCallback, FileTreeBoolCallback, FileTreeCallbacks, FileTreePathCallback,
    FileTreePathFlagCallback, FileTreeProps, FileTreeStringCallback, FileTreeViewCallback,
    FileTreeWindowActionCallback, FileTreeWindowPathCallback, render_change_section_body,
    render_change_section_header, render_change_section_pane, render_changed_files,
    render_changed_files_toolbar,
};
pub use self::git_builder::{
    ChangeSection, ChangedFilesIndex, all_file_items_expanded, build_change_items,
    build_commit_items, build_repo_file_items_with_options, build_section_change_items,
    build_section_change_items_in_mode, change_expansion_ids, commit_expansion_ids,
    commit_items_all_expanded, file_action_id, file_selection_from_item_id, path_from_item_id,
    prepare_commit_nodes, prepare_repo_file_tree_with_options,
    prepare_section_change_nodes_in_mode, prepared_nodes_to_tree_items,
    selected_file_id_for_section, selected_item_id_for_section, selection_from_item_id,
};
pub use self::icon_plugin::{
    BUILTIN_FILE_ICON_THEME_ID, FileIconRegistryGlobal, builtin_file_icon_theme,
    render_tree_item_icon, set_global_file_icon_registry,
};
pub use self::repo_files::{
    ChangeStatusMaps, RepoFilesActionCallback, RepoFilesBoolCallback, RepoFilesCallbacks,
    RepoFilesPathCallback, RepoFilesProps, RepoFilesSearchOptionsCallback, RepoFilesViewCallback,
    build_change_status_maps, change_status_letter, effective_change_kind, render_repo_files,
};
pub use githunk_file_tree::{
    FileEntry, FileIconAccent, FileIconRenderFn, FileIconSpec, FileTreeLabels, FileTreeRowMeta,
    FileTreeSearchOptions, FileTreeTone, FileTreeView, GenericFileTreeCallbacks,
    GenericFileTreeProps, PreparedRepoTree, compare_file_names, compare_paths, file_icon_for_path,
    file_path_from_tree_id, folder_path_from_tree_id, normalize_tree_path_id,
    path_from_file_tree_id, prepare_repo_file_tree, render_generic_file_tree,
    repo_file_expansion_ids, repo_items_all_expanded, selected_tree_item_id,
};
