mod adapter;
pub use adapter::*;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use githunk_core::{CommitInfo, SearchOptions, SubmoduleConflictResolution, VisibilityTarget};
use githunk_diff::{DiffMode, NativeDiffState as DiffState};
use githunk_file_tree::FileTreeView;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{App, ClickEvent, ClipboardItem, Context, Entity, Pixels, Window};

use crate::settings::DiffInlineMode;
use crate::state::RepoTab;
use crate::ui::sidebar::SidebarGitAction;
use crate::{CommitGraphColumn, CommitHistoryAction, DragInsertSide};

/// Unified, backend-agnostic host adapter contract for the shared `githunk-ui`
/// workspace layer.
///
/// Implemented by `crates/workbench` (`WorkbenchWorkspaceHost`) across both
/// Desktop (`apps/desktop`) and Web (`apps/web`), and [`WorkspaceHostAdapter`] automatically derives every component callback bundle
/// (`CommitMenuHost`, `SidebarHost`, `CommitGraphBodyHost`, `CommitGraphCallbacks`,
/// `CommitDetailCallbacks`, `DiffViewerCallbacks`, `FileTreeCallbacks`,
/// `CommitBoxCallbacks`).
pub trait WorkspaceHost: 'static {
    // --- Scope & Redraw ---

    fn is_scope_active(&self, _tab_id: u64, _worktree: &Path, _cx: &App) -> bool {
        true
    }

    fn notify(&self, cx: &mut App);

    // --- Commit Graph Body & Working Tree ---

    fn is_graph_resizing(&self, _cx: &App) -> bool {
        false
    }

    fn select_working_tree(&self, cx: &mut App);

    fn toggle_working_tree_selection(&self, _window: &mut Window, _cx: &mut App) {}

    fn checkout_local_branch(&self, branch: String, cx: &mut App);

    fn checkout_remote_branch(&self, remote_branch: String, window: &mut Window, cx: &mut App);

    fn toggle_commit_selection(&self, _oid: [u8; 20], _window: &mut Window, _cx: &mut App) {}

    fn select_commit(&self, oid: [u8; 20], cx: &mut App);

    fn on_graph_scroll_offset_y(&self, _offset_y: f32, _cx: &mut App) {}

    fn load_more_history(&self, _cx: &mut App) {}

    fn stash_changes(&self, _cx: &mut App) {}

    fn stage_all(&self, cx: &mut App);

    fn unstage_all(&self, cx: &mut App);

    fn discard_all(&self, _window: &mut Window, _cx: &mut App) {}

    // --- Commit Graph Columns & Search ---

    fn start_column_resize(&self, _x: f32, _col: CommitGraphColumn, _cx: &mut App) {}

    fn drag_column_resize(&self, _x: Pixels, _cx: &mut App) {}

    fn end_column_resize(&self, _cx: &mut App) {}

    fn reset_column_width(&self, _col: CommitGraphColumn, _cx: &mut App) {}

    fn drag_column_move(
        &self,
        _indicator: Option<(CommitGraphColumn, DragInsertSide)>,
        _cx: &mut App,
    ) {
    }

    fn drop_column(&self, _dragged: CommitGraphColumn, _target: CommitGraphColumn, _cx: &mut App) {}

    fn toggle_column_visibility(&self, _col: CommitGraphColumn, _cx: &mut App) {}

    fn reset_columns(&self, _cx: &mut App) {}

    fn scroll_graph_to_top(&self, _cx: &mut App) {}

    fn step_commit_search(&self, _forward: bool, _cx: &mut App) {}

    fn set_commit_search_options(&self, _options: SearchOptions, _cx: &mut App) {}

    fn clear_commit_search(&self, _window: &mut Window, _cx: &mut App) {}

    fn clear_graph_visibility(&self, _cx: &mut App) {}

    // --- Sidebar & Remotes / Worktrees / Submodules ---

    fn clear_sidebar_search(&self, _window: &mut Window, _cx: &mut App) {}

    fn set_sidebar_search_options(&self, _options: SearchOptions, _cx: &mut App) {}

    fn run_sidebar_git_action(
        &self,
        tab: Entity<RepoTab>,
        action: SidebarGitAction,
        path: PathBuf,
        window: &mut Window,
        cx: &mut App,
    );

    fn switch_worktree(&self, _tab_id: u64, _path: PathBuf, _cx: &mut App) {}

    fn reveal_commit(&self, tab_id: u64, oid: [u8; 20], cx: &mut App);

    fn reveal_searched_branch(
        &self,
        tab_id: u64,
        oid: [u8; 20],
        _target: VisibilityTarget,
        cx: &mut App,
    ) {
        self.reveal_commit(tab_id, oid, cx);
    }

    fn toggle_commit_from_sidebar(
        &self,
        _tab_id: u64,
        _oid: [u8; 20],
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn enter_submodule(&self, _tab_id: u64, _path: PathBuf, _cx: &mut App) {}

    fn open_repository(&self, _path: PathBuf, _cx: &mut App) {}

    fn add_remote(
        &self,
        _tab: Entity<RepoTab>,
        _name: String,
        _url: String,
        _push_url: Option<String>,
        _cx: &mut App,
    ) {
    }

    fn edit_remote(
        &self,
        _tab: Entity<RepoTab>,
        _old_name: String,
        _new_name: String,
        _url: String,
        _push_url: Option<String>,
        _cx: &mut App,
    ) {
    }

    fn remove_remote(&self, _tab: Entity<RepoTab>, _name: String, _cx: &mut App) {}

    fn fetch_remote(&self, _tab: Entity<RepoTab>, _name: String, _cx: &mut App) {}

    fn toggle_hide(&self, tab: &Entity<RepoTab>, target: VisibilityTarget, cx: &mut App) {
        tab.update(cx, |t, _| {
            t.toggle_hide(target);
        });
    }

    fn toggle_solo(&self, tab: &Entity<RepoTab>, target: VisibilityTarget, cx: &mut App) {
        tab.update(cx, |t, _| {
            t.toggle_solo(target);
        });
    }

    fn set_branch_view_mode(&self, _mode: crate::settings::BranchViewMode, _cx: &mut App) {}

    fn set_branch_sort_order(&self, _order: crate::settings::BranchSortOrder, _cx: &mut App) {}

    // --- Commit Context Menu ---

    fn commit_action_is_current(
        &self,
        _tab_id: u64,
        _worktree: &Path,
        _oid: [u8; 20],
        _cx: &mut App,
    ) -> bool {
        true
    }

    fn run_commit_operation(
        &self,
        tab: Entity<RepoTab>,
        oid: [u8; 20],
        action: CommitHistoryAction,
        cx: &mut App,
    ) -> bool;

    fn abort_rebase(&self, _tab: &Entity<RepoTab>, _cx: &mut App) {}

    fn continue_rebase(&self, _tab: &Entity<RepoTab>, _cx: &mut App) {}

    fn skip_rebase(&self, _tab: &Entity<RepoTab>, _cx: &mut App) {}

    fn open_interactive_rebase(
        &self,
        _tab: Entity<RepoTab>,
        _base_oid: [u8; 20],
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn start_bisect_good(&self, _tab: Entity<RepoTab>, _good_oid: [u8; 20], _cx: &mut App) {}

    fn delete_tag(&self, _tab: Entity<RepoTab>, _tag: String, _cx: &mut App) {}

    fn delete_remote_tag(
        &self,
        _tab: Entity<RepoTab>,
        _remote: String,
        _tag: String,
        _cx: &mut App,
    ) {
    }

    fn delete_tag_everywhere(
        &self,
        _tab: Entity<RepoTab>,
        _remote: String,
        _tag: String,
        _cx: &mut App,
    ) {
    }

    fn append_copy_patch_menu(
        &self,
        _tab: &Entity<RepoTab>,
        _commit: CommitInfo,
        _preferred_branch: Option<String>,
        menu: PopupMenu,
        _cx: &mut App,
    ) -> PopupMenu {
        menu
    }

    fn append_compare_menu(
        &self,
        _tab: &Entity<RepoTab>,
        _commit: CommitInfo,
        menu: PopupMenu,
        _cx: &mut App,
    ) -> PopupMenu {
        menu
    }

    fn add_solo_targets(
        &self,
        tab: &Entity<RepoTab>,
        targets: Vec<VisibilityTarget>,
        cx: &mut App,
    ) {
        tab.update(cx, |t, _| {
            for target in targets {
                t.toggle_solo(target);
            }
        });
    }

    fn clear_history_visibility(&self, tab: &Entity<RepoTab>, cx: &mut App) {
        tab.update(cx, |t, _| {
            t.clear_history_visibility();
        });
    }

    fn branch_context_menu_items(&self, _cx: &App) -> Vec<githunk_plugin_api::UiItemContribution> {
        Vec::new()
    }

    fn run_branch_context_menu_item(
        &self,
        _command_id: String,
        _branch: String,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn commit_context_menu_items(&self, _cx: &App) -> Vec<githunk_plugin_api::UiItemContribution> {
        Vec::new()
    }

    fn run_commit_context_menu_item(
        &self,
        _command_id: String,
        _author_email: String,
        _author_name: String,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    // --- Commit Detail Inspector ---

    fn select_commit_path(&self, path: PathBuf, window: &mut Window, cx: &mut App);

    fn select_comparison_path(&self, _path: PathBuf, _window: &mut Window, _cx: &mut App) {}

    fn append_open_with_menu(
        &self,
        menu: PopupMenu,
        _path: PathBuf,
        _window: &mut Window,
        _cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        menu
    }

    fn copy_file_path(&self, path: PathBuf, cx: &mut App) {
        cx.write_to_clipboard(ClipboardItem::new_string(
            path.to_string_lossy().into_owned(),
        ));
    }

    fn swap_comparison(&self, _cx: &mut App) {}

    fn set_commit_file_tree_view(&self, _view: FileTreeView, _cx: &mut App) {}

    fn set_commit_files_all_expanded(&self, _expanded: bool, _cx: &mut App) {}

    fn toggle_commit_detail_commits_collapsed(&self, _cx: &mut App) {}

    fn toggle_commit_detail_files_collapsed(&self, _cx: &mut App) {}

    fn close_commit_detail(&self, cx: &mut App);

    // --- Diff Viewer ---

    fn set_diff_mode(
        &self,
        state: Entity<DiffState>,
        mode: DiffMode,
        _window: &mut Window,
        cx: &mut App,
    ) {
        state.update(cx, |s, cx| s.set_mode(mode, cx));
    }

    fn set_diff_split_ratio(
        &self,
        _ratio: f32,
        _commit: bool,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn toggle_diff_markdown_preview(
        &self,
        _event: &ClickEvent,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn toggle_diff_full_context(
        &self,
        _state: Entity<DiffState>,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn set_diff_inline_mode(
        &self,
        _state: Entity<DiffState>,
        _mode: DiffInlineMode,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn toggle_diff_search(&self, _event: &ClickEvent, _window: &mut Window, _cx: &mut App) {}

    fn toggle_diff_multi_file(&self, _event: &ClickEvent, _window: &mut Window, _cx: &mut App) {}

    fn copy_diff_patch(&self, patch: String, _window: &mut Window, cx: &mut App) {
        cx.write_to_clipboard(ClipboardItem::new_string(patch));
    }

    fn enter_submodule_from_diff(&self, _path: PathBuf, _window: &mut Window, _cx: &mut App) {}

    fn resolve_submodule_conflict(
        &self,
        _path: PathBuf,
        _resolution: SubmoduleConflictResolution,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn stage_selected_diff(&self, _event: &ClickEvent, _window: &mut Window, _cx: &mut App) {}

    fn select_diff_hunk(&self, _hunk_index: usize, _window: &mut Window, _cx: &mut App) {}

    fn stage_diff_patch(&self, _patch: String, _window: &mut Window, _cx: &mut App) {}

    fn unstage_diff_patch(&self, _patch: String, _window: &mut Window, _cx: &mut App) {}

    fn discard_diff_patch(&self, _patch: String, _window: &mut Window, _cx: &mut App) {}

    fn save_resolved_conflict(
        &self,
        _path: PathBuf,
        _content: String,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn close_diff(&self, event: &ClickEvent, window: &mut Window, cx: &mut App);

    // --- Working Tree File Tree ---

    fn refresh_changed_files(&self, _cx: &mut App) {}

    fn set_file_tree_view(&self, _view: FileTreeView, _cx: &mut App) {}

    fn set_file_tree_all_expanded(&self, _expanded: bool, _cx: &mut App) {}

    fn stage_file_path(&self, _path: PathBuf, _unstage: bool, _cx: &mut App) {}

    fn stage_dir_path(&self, _path: PathBuf, _unstage: bool, _cx: &mut App) {}

    fn select_working_tree_path(&self, _path: PathBuf, _staged: bool, _cx: &mut App) {}

    fn discard_file_path(&self, _path: PathBuf, _window: &mut Window, _cx: &mut App) {}

    fn stash_file_path(&self, _path: PathBuf, _cx: &mut App) {}

    fn stash_dir_path(&self, _path: PathBuf, _cx: &mut App) {}

    fn ignore_file_pattern(&self, _pattern: String, _cx: &mut App) {}

    fn create_file_patch(&self, _path: PathBuf, _staged: bool, _cx: &mut App) {}

    fn delete_file_path(&self, _path: PathBuf, _window: &mut Window, _cx: &mut App) {}

    fn resolve_file_tree_submodule_conflict(
        &self,
        _path: PathBuf,
        _resolution: SubmoduleConflictResolution,
        _cx: &mut App,
    ) {
    }

    // --- Commit Box ---

    fn toggle_commit_box_collapsed(&self, _tab_id: u64, _cx: &mut App) {}

    fn set_commit_no_verify(&self, _tab_id: u64, _checked: bool, _cx: &mut App) {}

    fn set_commit_amend(&self, _tab_id: u64, _checked: bool, _window: &mut Window, _cx: &mut App) {}

    fn set_commit_push_after_commit(&self, _tab_id: u64, _checked: bool, _cx: &mut App) {}

    fn apply_commit_preset(
        &self,
        _tab_id: u64,
        _kind: &'static str,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn load_commit_template(&self, _tab_id: u64, _window: &mut Window, _cx: &mut App) {}

    fn commit_multiline_paste(
        &self,
        _tab_id: u64,
        _summary: String,
        _description: String,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn submit_commit(&self, _tab_id: u64, _window: &mut Window, _cx: &mut App) {}

    fn abort_merge(&self, _tab_id: u64, _window: &mut Window, _cx: &mut App) {}
}

pub type SyncRecentReposCallback =
    Rc<dyn Fn(&[PathBuf], &HashMap<PathBuf, String>, Option<&Path>, &mut App)>;
pub type RefreshNativeMenusCallback = Rc<dyn Fn(&[PathBuf], &mut App)>;
pub type UpdateGlobalHotkeyCallback =
    Rc<dyn Fn(Option<&str>, &mut App) -> Result<Option<String>, String>>;
pub type WarmupEnvironmentCallback = Rc<dyn Fn(Rc<dyn Fn(&mut App)>, &mut App)>;

/// Optional window chrome & titlebar interaction options injected by a host
/// (such as Playground Web OS) when mounting `AppShell` inside a custom or
/// virtual window frame. Desktop and standalone Web builds use [`Default`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowChromeOptions {
    pub window_corner_radius: Option<gpui_kit::Pixels>,
    pub stop_titlebar_control_mouse_down: bool,
    pub collapse_fullscreen_titlebar_inset: bool,
}

impl Default for WindowChromeOptions {
    fn default() -> Self {
        Self {
            window_corner_radius: None,
            stop_titlebar_control_mouse_down: false,
            collapse_fullscreen_titlebar_inset: true,
        }
    }
}

/// Controls how the command palette is mounted inside the host window.
pub use githunk_command_palette::PalettePresentation as CommandPalettePresentation;

/// Optional platform integration callbacks injected by `apps/desktop`, `apps/web`,
/// or embedded hosts into the shared `AppShell` (tray/dock recent lists, native menu
/// localization, OS global hotkey updates, background login-shell warmup, remote
/// config persistence, titlebar leading inset, window chrome/palette options, and
/// theme/locale/zoom hooks).
/// Headless shells use [`ShellPlatformCallbacks::default()`] which provides safe no-ops.
#[derive(Clone)]
pub struct ShellPlatformCallbacks {
    pub on_sync_recent_repos: SyncRecentReposCallback,
    pub on_refresh_native_menus: RefreshNativeMenusCallback,
    pub on_update_global_hotkey: UpdateGlobalHotkeyCallback,
    pub on_warmup_environment: Option<WarmupEnvironmentCallback>,
    pub on_save_settings_json: Option<Rc<dyn Fn(String)>>,
    pub on_save_keymap_json: Option<Rc<dyn Fn(String)>>,
    pub titlebar_leading_inset: Option<gpui_kit::Pixels>,
    pub titlebar_leading_inset_fn: Option<Rc<dyn Fn() -> Option<gpui_kit::Pixels>>>,
    pub window_chrome: WindowChromeOptions,
    pub command_palette_presentation: CommandPalettePresentation,
    #[allow(clippy::type_complexity)]
    pub on_theme_change: Option<Rc<dyn Fn(crate::settings::ThemePreference, &mut App)>>,
    #[allow(clippy::type_complexity)]
    pub on_locale_change: Option<Rc<dyn Fn(&'static str, &mut App)>>,
    #[allow(clippy::type_complexity)]
    pub on_ui_zoom_change: Option<Rc<dyn Fn(f32, &mut App)>>,
}

impl ShellPlatformCallbacks {
    pub fn resolved_titlebar_leading_inset(&self) -> Option<gpui_kit::Pixels> {
        if let Some(f) = &self.titlebar_leading_inset_fn {
            return f();
        }
        self.titlebar_leading_inset
    }
}

impl Default for ShellPlatformCallbacks {
    fn default() -> Self {
        Self {
            on_sync_recent_repos: Rc::new(|_, _, _, _| {}),
            on_refresh_native_menus: Rc::new(|_, _| {}),
            on_update_global_hotkey: Rc::new(|_, _| Ok(None)),
            on_warmup_environment: None,
            on_save_settings_json: None,
            on_save_keymap_json: None,
            titlebar_leading_inset: None,
            titlebar_leading_inset_fn: None,
            window_chrome: WindowChromeOptions::default(),
            command_palette_presentation: CommandPalettePresentation::default(),
            on_theme_change: None,
            on_locale_change: None,
            on_ui_zoom_change: None,
        }
    }
}
