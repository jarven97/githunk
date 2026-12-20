use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use githunk_file_tree::{FileTreeCallbacks, FileTreeView};
use githunk_git_types::{CommitInfo, SearchOptions, SubmoduleConflictResolution, VisibilityTarget};
use gpui_kit::component::diff::{DiffMode, DiffState};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{App, ClickEvent, ClipboardItem, Context, Entity, Pixels, Window};

use crate::settings::DiffInlineMode;
use crate::state::RepoTab;
use crate::ui::commit_box::CommitBoxCallbacks;
use crate::ui::commit_detail::CommitDetailCallbacks;
use crate::ui::commit_graph::{CommitGraphBodyHost, CommitGraphCallbacks};
use crate::ui::commit_menu::CommitMenuHost;
use crate::ui::diff_viewer::{
    CodePointerCallbacks, DiffLineClickCallback, DiffTextHoverCallback, DiffViewerCallbacks,
};
use crate::ui::image_viewer::ImageViewCallbacks;
use crate::ui::sidebar::{SidebarGitAction, SidebarHost};
use crate::{CommitGraphColumn, CommitHistoryAction, DragInsertSide};

/// Unified, backend-agnostic host adapter contract for the shared `githunk-ui`
/// workspace layer.
///
/// Both `apps/desktop` (local `git_core` + native OS services) and `crates/workbench`
/// / `apps/web` (WebSocket RPC / demo backend) implement this single trait, and
/// [`WorkspaceHostAdapter`] automatically derives every component callback bundle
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

    fn open_author_activity(
        &self,
        _name: String,
        _email: String,
        _window: &mut Window,
        _cx: &mut App,
    ) {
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

    fn start_branch_review(&self, _branch: String, _include_working_tree: bool, _cx: &mut App) {}

    fn clear_branch_bookmark(&self, _branch: String, _cx: &mut App) {}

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

/// Cheaply cloneable wrapper around a [`WorkspaceHost`] implementation that
/// builds every `githunk-ui` component callback bundle from a single source.
#[derive(Clone)]
pub struct WorkspaceHostAdapter {
    host: Rc<dyn WorkspaceHost>,
}

impl WorkspaceHostAdapter {
    pub fn new<H: WorkspaceHost>(host: H) -> Self {
        Self {
            host: Rc::new(host),
        }
    }

    pub fn from_rc(host: Rc<dyn WorkspaceHost>) -> Self {
        Self { host }
    }

    pub fn commit_menu_host(&self) -> CommitMenuHost {
        let h = &self.host;
        CommitMenuHost {
            is_scope_active: Rc::new({
                let h = Rc::clone(h);
                move |tab_id, worktree, cx| h.is_scope_active(tab_id, worktree, cx)
            }),
            commit_action_is_current: Rc::new({
                let h = Rc::clone(h);
                move |tab_id, worktree, oid, cx| {
                    h.commit_action_is_current(tab_id, worktree, oid, cx)
                }
            }),
            run_commit_operation: Rc::new({
                let h = Rc::clone(h);
                move |tab, oid, action, cx| h.run_commit_operation(tab, oid, action, cx)
            }),
            abort_rebase: Rc::new({
                let h = Rc::clone(h);
                move |tab, cx| h.abort_rebase(tab, cx)
            }),
            continue_rebase: Rc::new({
                let h = Rc::clone(h);
                move |tab, cx| h.continue_rebase(tab, cx)
            }),
            skip_rebase: Rc::new({
                let h = Rc::clone(h);
                move |tab, cx| h.skip_rebase(tab, cx)
            }),
            open_interactive_rebase: Rc::new({
                let h = Rc::clone(h);
                move |tab, base_oid, window, cx| {
                    h.open_interactive_rebase(tab, base_oid, window, cx)
                }
            }),
            start_bisect_good: Rc::new({
                let h = Rc::clone(h);
                move |tab, good_oid, cx| h.start_bisect_good(tab, good_oid, cx)
            }),
            delete_tag: Rc::new({
                let h = Rc::clone(h);
                move |tab, tag, cx| h.delete_tag(tab, tag, cx)
            }),
            delete_remote_tag: Rc::new({
                let h = Rc::clone(h);
                move |tab, remote, tag, cx| h.delete_remote_tag(tab, remote, tag, cx)
            }),
            delete_tag_everywhere: Rc::new({
                let h = Rc::clone(h);
                move |tab, remote, tag, cx| h.delete_tag_everywhere(tab, remote, tag, cx)
            }),
            append_copy_patch_menu: Rc::new({
                let h = Rc::clone(h);
                move |tab, commit, preferred_branch, menu, cx| {
                    h.append_copy_patch_menu(tab, commit, preferred_branch, menu, cx)
                }
            }),
            append_compare_menu: Rc::new({
                let h = Rc::clone(h);
                move |tab, commit, menu, cx| h.append_compare_menu(tab, commit, menu, cx)
            }),
            open_author_activity: Rc::new({
                let h = Rc::clone(h);
                move |name, email, window, cx| h.open_author_activity(name, email, window, cx)
            }),
            add_solo_targets: Rc::new({
                let h = Rc::clone(h);
                move |tab, targets, cx| h.add_solo_targets(tab, targets, cx)
            }),
            clear_history_visibility: Rc::new({
                let h = Rc::clone(h);
                move |tab, cx| h.clear_history_visibility(tab, cx)
            }),
            toggle_solo: Rc::new({
                let h = Rc::clone(h);
                move |tab, target, cx| h.toggle_solo(tab, target, cx)
            }),
            toggle_hide: Rc::new({
                let h = Rc::clone(h);
                move |tab, target, cx| h.toggle_hide(tab, target, cx)
            }),
            start_branch_review: Rc::new({
                let h = Rc::clone(h);
                move |branch, include_wt, cx| h.start_branch_review(branch, include_wt, cx)
            }),
            clear_branch_bookmark: Rc::new({
                let h = Rc::clone(h);
                move |branch, cx| h.clear_branch_bookmark(branch, cx)
            }),
        }
    }

    pub fn sidebar_host(&self) -> SidebarHost {
        let h = &self.host;
        SidebarHost {
            is_scope_active: Rc::new({
                let h = Rc::clone(h);
                move |tab_id, worktree, cx| h.is_scope_active(tab_id, worktree, cx)
            }),
            on_clear_search: Rc::new({
                let h = Rc::clone(h);
                move |window, cx| h.clear_sidebar_search(window, cx)
            }),
            on_set_search_options: Rc::new({
                let h = Rc::clone(h);
                move |opts, cx| h.set_sidebar_search_options(opts, cx)
            }),
            on_notify: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.notify(cx)
            }),
            on_run_git_action: Rc::new({
                let h = Rc::clone(h);
                move |tab, action, path, window, cx| {
                    h.run_sidebar_git_action(tab, action, path, window, cx)
                }
            }),
            on_switch_worktree: Rc::new({
                let h = Rc::clone(h);
                move |tab_id, path, cx| h.switch_worktree(tab_id, path, cx)
            }),
            on_reveal_commit: Rc::new({
                let h = Rc::clone(h);
                move |tab_id, oid, cx| h.reveal_commit(tab_id, oid, cx)
            }),
            on_reveal_searched_branch: Rc::new({
                let h = Rc::clone(h);
                move |tab_id, oid, target, cx| h.reveal_searched_branch(tab_id, oid, target, cx)
            }),
            on_toggle_commit: Rc::new({
                let h = Rc::clone(h);
                move |tab_id, oid, window, cx| h.toggle_commit_from_sidebar(tab_id, oid, window, cx)
            }),
            on_enter_submodule: Rc::new({
                let h = Rc::clone(h);
                move |tab_id, path, cx| h.enter_submodule(tab_id, path, cx)
            }),
            on_open_repository: Rc::new({
                let h = Rc::clone(h);
                move |path, cx| h.open_repository(path, cx)
            }),
            on_add_remote: Rc::new({
                let h = Rc::clone(h);
                move |tab, name, url, push_url, cx| h.add_remote(tab, name, url, push_url, cx)
            }),
            on_edit_remote: Rc::new({
                let h = Rc::clone(h);
                move |tab, old_name, new_name, url, push_url, cx| {
                    h.edit_remote(tab, old_name, new_name, url, push_url, cx)
                }
            }),
            on_remove_remote: Rc::new({
                let h = Rc::clone(h);
                move |tab, name, cx| h.remove_remote(tab, name, cx)
            }),
            on_fetch_remote: Rc::new({
                let h = Rc::clone(h);
                move |tab, name, cx| h.fetch_remote(tab, name, cx)
            }),
            on_toggle_hide: Rc::new({
                let h = Rc::clone(h);
                move |tab, target, cx| h.toggle_hide(tab, target, cx)
            }),
            on_toggle_solo: Rc::new({
                let h = Rc::clone(h);
                move |tab, target, cx| h.toggle_solo(tab, target, cx)
            }),
            commit_menu_host: self.commit_menu_host(),
        }
    }

    pub fn commit_graph_body_host(&self) -> CommitGraphBodyHost {
        let h = &self.host;
        CommitGraphBodyHost {
            is_resizing: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.is_graph_resizing(cx)
            }),
            on_select_working_tree: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.select_working_tree(cx)
            }),
            on_toggle_working_tree_selection: Rc::new({
                let h = Rc::clone(h);
                move |window, cx| h.toggle_working_tree_selection(window, cx)
            }),
            on_checkout_local_branch: Rc::new({
                let h = Rc::clone(h);
                move |branch, cx| h.checkout_local_branch(branch, cx)
            }),
            on_checkout_remote_branch: Rc::new({
                let h = Rc::clone(h);
                move |remote_branch, window, cx| h.checkout_remote_branch(remote_branch, window, cx)
            }),
            on_toggle_commit_selection: Rc::new({
                let h = Rc::clone(h);
                move |oid, window, cx| h.toggle_commit_selection(oid, window, cx)
            }),
            on_select_commit: Rc::new({
                let h = Rc::clone(h);
                move |oid, cx| h.select_commit(oid, cx)
            }),
            on_scroll_offset_y: Rc::new({
                let h = Rc::clone(h);
                move |offset, cx| h.on_graph_scroll_offset_y(offset, cx)
            }),
            on_stash_changes: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.stash_changes(cx)
            }),
            on_stage_all: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.stage_all(cx)
            }),
            on_unstage_all: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.unstage_all(cx)
            }),
            on_discard_all: Rc::new({
                let h = Rc::clone(h);
                move |window, cx| h.discard_all(window, cx)
            }),
            sidebar_host: self.sidebar_host(),
        }
    }

    pub fn commit_graph_callbacks(&self) -> CommitGraphCallbacks {
        let h = &self.host;
        CommitGraphCallbacks {
            body_host: self.commit_graph_body_host(),
            on_start_resize: Rc::new({
                let h = Rc::clone(h);
                move |x, col, cx| h.start_column_resize(x, col, cx)
            }),
            on_drag_resize: Rc::new({
                let h = Rc::clone(h);
                move |x, cx| h.drag_column_resize(x, cx)
            }),
            on_end_resize: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.end_column_resize(cx)
            }),
            on_reset_column_width: Rc::new({
                let h = Rc::clone(h);
                move |col, cx| h.reset_column_width(col, cx)
            }),
            on_drag_column_move: Rc::new({
                let h = Rc::clone(h);
                move |indicator, cx| h.drag_column_move(indicator, cx)
            }),
            on_drop_column: Rc::new({
                let h = Rc::clone(h);
                move |dragged, target, cx| h.drop_column(dragged, target, cx)
            }),
            on_toggle_column_visibility: Rc::new({
                let h = Rc::clone(h);
                move |col, cx| h.toggle_column_visibility(col, cx)
            }),
            on_reset_columns: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.reset_columns(cx)
            }),
            on_scroll_to_top: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.scroll_graph_to_top(cx)
            }),
            on_step_search: Rc::new({
                let h = Rc::clone(h);
                move |forward, cx| h.step_commit_search(forward, cx)
            }),
            on_set_search_options: Rc::new({
                let h = Rc::clone(h);
                move |opts, cx| h.set_commit_search_options(opts, cx)
            }),
            on_clear_search: Rc::new({
                let h = Rc::clone(h);
                move |window, cx| h.clear_commit_search(window, cx)
            }),
            on_clear_visibility: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.clear_graph_visibility(cx)
            }),
        }
    }

    pub fn commit_detail_callbacks(&self) -> CommitDetailCallbacks {
        let h = &self.host;
        CommitDetailCallbacks {
            on_select_commit_path: Rc::new({
                let h = Rc::clone(h);
                move |path, window, cx| h.select_commit_path(path, window, cx)
            }),
            on_select_comparison_path: Rc::new({
                let h = Rc::clone(h);
                move |path, window, cx| h.select_comparison_path(path, window, cx)
            }),
            on_append_open_with: Rc::new({
                let h = Rc::clone(h);
                move |menu, path, window, cx| h.append_open_with_menu(menu, path, window, cx)
            }),
            on_copy_path: Rc::new({
                let h = Rc::clone(h);
                move |path, cx| h.copy_file_path(path, cx)
            }),
            on_swap_comparison: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.swap_comparison(cx)
            }),
            on_set_file_tree_view: Rc::new({
                let h = Rc::clone(h);
                move |view, cx| h.set_commit_file_tree_view(view, cx)
            }),
            on_set_all_expanded: Rc::new({
                let h = Rc::clone(h);
                move |expanded, cx| h.set_commit_files_all_expanded(expanded, cx)
            }),
            on_toggle_commits_collapsed: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.toggle_commit_detail_commits_collapsed(cx)
            }),
            on_toggle_files_collapsed: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.toggle_commit_detail_files_collapsed(cx)
            }),
            on_close: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.close_commit_detail(cx)
            }),
            on_decorate_text: None,
            on_open_url: None,
        }
    }

    pub fn diff_viewer_callbacks(
        &self,
        pointer: CodePointerCallbacks,
        image_view: ImageViewCallbacks,
        on_text_hover: DiffTextHoverCallback,
        on_line_click: DiffLineClickCallback,
    ) -> DiffViewerCallbacks {
        let h = &self.host;
        DiffViewerCallbacks {
            on_set_mode: Rc::new({
                let h = Rc::clone(h);
                move |state, mode, window, cx| h.set_diff_mode(state, mode, window, cx)
            }),
            on_set_split_ratio: Rc::new({
                let h = Rc::clone(h);
                move |ratio, commit, window, cx| h.set_diff_split_ratio(ratio, commit, window, cx)
            }),
            on_toggle_markdown_preview: Rc::new({
                let h = Rc::clone(h);
                move |event, window, cx| h.toggle_diff_markdown_preview(event, window, cx)
            }),
            on_toggle_full_context: Rc::new({
                let h = Rc::clone(h);
                move |state, window, cx| h.toggle_diff_full_context(state, window, cx)
            }),
            on_set_inline_mode: Rc::new({
                let h = Rc::clone(h);
                move |state, mode, window, cx| h.set_diff_inline_mode(state, mode, window, cx)
            }),
            on_toggle_search: Rc::new({
                let h = Rc::clone(h);
                move |event, window, cx| h.toggle_diff_search(event, window, cx)
            }),
            on_text_hover,
            on_line_click,
            pointer,
            on_copy_patch: Rc::new({
                let h = Rc::clone(h);
                move |patch, window, cx| h.copy_diff_patch(patch, window, cx)
            }),
            on_enter_submodule: Rc::new({
                let h = Rc::clone(h);
                move |path, window, cx| h.enter_submodule_from_diff(path, window, cx)
            }),
            on_resolve_submodule_conflict: Rc::new({
                let h = Rc::clone(h);
                move |path, resolution, window, cx| {
                    h.resolve_submodule_conflict(path, resolution, window, cx)
                }
            }),
            on_stage_selected: Rc::new({
                let h = Rc::clone(h);
                move |event, window, cx| h.stage_selected_diff(event, window, cx)
            }),
            on_select_hunk: Rc::new({
                let h = Rc::clone(h);
                move |hunk_index, window, cx| h.select_diff_hunk(hunk_index, window, cx)
            }),
            on_stage_patch: Rc::new({
                let h = Rc::clone(h);
                move |patch, window, cx| h.stage_diff_patch(patch, window, cx)
            }),
            on_unstage_patch: Rc::new({
                let h = Rc::clone(h);
                move |patch, window, cx| h.unstage_diff_patch(patch, window, cx)
            }),
            on_discard_patch: Rc::new({
                let h = Rc::clone(h);
                move |patch, window, cx| h.discard_diff_patch(patch, window, cx)
            }),
            on_save_resolved: Rc::new({
                let h = Rc::clone(h);
                move |path, content, window, cx| h.save_resolved_conflict(path, content, window, cx)
            }),
            on_close: Rc::new({
                let h = Rc::clone(h);
                move |event, window, cx| h.close_diff(event, window, cx)
            }),
            image_view,
            on_request_redraw: Some(Rc::new({
                let h = Rc::clone(h);
                move |cx| h.notify(cx)
            })),
        }
    }

    pub fn diff_viewer_callbacks_default(&self) -> DiffViewerCallbacks {
        self.diff_viewer_callbacks(
            CodePointerCallbacks::default(),
            ImageViewCallbacks {
                on_zoom_in: Rc::new(|_, _| {}),
                on_zoom_out: Rc::new(|_, _| {}),
                on_reset: Rc::new(|_, _| {}),
                on_wheel_zoom: Rc::new(|_, _, _| {}),
                on_pinch_zoom: Rc::new(|_, _, _| {}),
                on_drag_start: Rc::new(|_, _, _, _| {}),
                on_drag_move: Rc::new(|_, _, _, _| {}),
                on_drag_end: Rc::new(|_, _| {}),
            },
            Rc::new(|_, _, _| {}),
            Rc::new(|_, _, _| {}),
        )
    }

    pub fn file_tree_callbacks(&self) -> FileTreeCallbacks {
        let h = &self.host;
        FileTreeCallbacks {
            on_refresh: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.refresh_changed_files(cx)
            }),
            on_set_view: Rc::new({
                let h = Rc::clone(h);
                move |view, cx| h.set_file_tree_view(view, cx)
            }),
            on_set_all_expanded: Rc::new({
                let h = Rc::clone(h);
                move |expanded, cx| h.set_file_tree_all_expanded(expanded, cx)
            }),
            on_stage_all: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.stage_all(cx)
            }),
            on_unstage_all: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.unstage_all(cx)
            }),
            on_discard_all: Rc::new({
                let h = Rc::clone(h);
                move |window, cx| h.discard_all(window, cx)
            }),
            on_stage_path: Rc::new({
                let h = Rc::clone(h);
                move |path, unstage, cx| h.stage_file_path(path, unstage, cx)
            }),
            on_stage_dir: Rc::new({
                let h = Rc::clone(h);
                move |path, unstage, cx| h.stage_dir_path(path, unstage, cx)
            }),
            on_select_path: Rc::new({
                let h = Rc::clone(h);
                move |path, staged, cx| h.select_working_tree_path(path, staged, cx)
            }),
            on_discard_path: Rc::new({
                let h = Rc::clone(h);
                move |path, window, cx| h.discard_file_path(path, window, cx)
            }),
            on_stash_path: Rc::new({
                let h = Rc::clone(h);
                move |path, cx| h.stash_file_path(path, cx)
            }),
            on_stash_dir: Rc::new({
                let h = Rc::clone(h);
                move |path, cx| h.stash_dir_path(path, cx)
            }),
            on_ignore_pattern: Rc::new({
                let h = Rc::clone(h);
                move |pattern, cx| h.ignore_file_pattern(pattern, cx)
            }),
            on_append_open_with: Rc::new({
                let h = Rc::clone(h);
                move |menu, path, window, cx| h.append_open_with_menu(menu, path, window, cx)
            }),
            on_copy_path: Rc::new({
                let h = Rc::clone(h);
                move |path, cx| h.copy_file_path(path, cx)
            }),
            on_create_patch: Rc::new({
                let h = Rc::clone(h);
                move |path, staged, cx| h.create_file_patch(path, staged, cx)
            }),
            on_delete_path: Rc::new({
                let h = Rc::clone(h);
                move |path, window, cx| h.delete_file_path(path, window, cx)
            }),
            on_resolve_submodule_conflict: Rc::new({
                let h = Rc::clone(h);
                move |path, resolution, cx| {
                    h.resolve_file_tree_submodule_conflict(path, resolution, cx)
                }
            }),
        }
    }

    pub fn commit_box_callbacks(&self, tab_id: u64) -> CommitBoxCallbacks {
        let h = &self.host;
        CommitBoxCallbacks {
            on_toggle_collapsed: Rc::new({
                let h = Rc::clone(h);
                move |_, _, cx| h.toggle_commit_box_collapsed(tab_id, cx)
            }),
            on_no_verify_change: Rc::new({
                let h = Rc::clone(h);
                move |checked, _, cx| h.set_commit_no_verify(tab_id, *checked, cx)
            }),
            on_amend_change: Rc::new({
                let h = Rc::clone(h);
                move |checked, window, cx| h.set_commit_amend(tab_id, *checked, window, cx)
            }),
            on_push_after_commit_change: Rc::new({
                let h = Rc::clone(h);
                move |checked, _, cx| h.set_commit_push_after_commit(tab_id, *checked, cx)
            }),
            on_apply_preset: Rc::new({
                let h = Rc::clone(h);
                move |kind, window, cx| h.apply_commit_preset(tab_id, kind, window, cx)
            }),
            on_load_template: Rc::new({
                let h = Rc::clone(h);
                move |_, window, cx| h.load_commit_template(tab_id, window, cx)
            }),
            on_multiline_paste: Rc::new({
                let h = Rc::clone(h);
                move |summary, description, window, cx| {
                    h.commit_multiline_paste(tab_id, summary, description, window, cx)
                }
            }),
            on_commit: Rc::new({
                let h = Rc::clone(h);
                move |_, window, cx| h.submit_commit(tab_id, window, cx)
            }),
            on_abort_merge: Rc::new({
                let h = Rc::clone(h);
                move |_, window, cx| h.abort_merge(tab_id, window, cx)
            }),
        }
    }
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommandPalettePresentation {
    /// Open as a window-level dialog via `window.open_dialog` (default).
    #[default]
    WindowDialog,
    /// Mount as an inline overlay inside `AppShell`'s own element tree.
    InlineOverlay,
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct RecordingHost {
        events: Rc<RefCell<Vec<&'static str>>>,
    }

    impl WorkspaceHost for RecordingHost {
        fn notify(&self, _cx: &mut App) {
            self.events.borrow_mut().push("notify");
        }
        fn select_working_tree(&self, _cx: &mut App) {
            self.events.borrow_mut().push("select_working_tree");
        }
        fn checkout_local_branch(&self, _branch: String, _cx: &mut App) {
            self.events.borrow_mut().push("checkout_local_branch");
        }
        fn checkout_remote_branch(&self, _branch: String, _window: &mut Window, _cx: &mut App) {
            self.events.borrow_mut().push("checkout_remote_branch");
        }
        fn select_commit(&self, _oid: [u8; 20], _cx: &mut App) {
            self.events.borrow_mut().push("select_commit");
        }
        fn stage_all(&self, _cx: &mut App) {
            self.events.borrow_mut().push("stage_all");
        }
        fn unstage_all(&self, _cx: &mut App) {
            self.events.borrow_mut().push("unstage_all");
        }
        fn run_sidebar_git_action(
            &self,
            _tab: Entity<RepoTab>,
            _action: SidebarGitAction,
            _path: PathBuf,
            _window: &mut Window,
            _cx: &mut App,
        ) {
            self.events.borrow_mut().push("run_sidebar_git_action");
        }
        fn reveal_commit(&self, _tab_id: u64, _oid: [u8; 20], _cx: &mut App) {
            self.events.borrow_mut().push("reveal_commit");
        }
        fn run_commit_operation(
            &self,
            _tab: Entity<RepoTab>,
            _oid: [u8; 20],
            _action: CommitHistoryAction,
            _cx: &mut App,
        ) -> bool {
            self.events.borrow_mut().push("run_commit_operation");
            true
        }
        fn select_commit_path(&self, _path: PathBuf, _window: &mut Window, _cx: &mut App) {
            self.events.borrow_mut().push("select_commit_path");
        }
        fn close_commit_detail(&self, _cx: &mut App) {
            self.events.borrow_mut().push("close_commit_detail");
        }
        fn close_diff(&self, _event: &ClickEvent, _window: &mut Window, _cx: &mut App) {
            self.events.borrow_mut().push("close_diff");
        }
        fn set_file_tree_view(&self, _view: FileTreeView, _cx: &mut App) {
            self.events.borrow_mut().push("set_file_tree_view");
        }
        fn stage_file_path(&self, _path: PathBuf, _unstage: bool, _cx: &mut App) {
            self.events.borrow_mut().push("stage_file_path");
        }
        fn select_working_tree_path(&self, _path: PathBuf, _staged: bool, _cx: &mut App) {
            self.events.borrow_mut().push("select_working_tree_path");
        }
        fn toggle_commit_box_collapsed(&self, _tab_id: u64, _cx: &mut App) {
            self.events.borrow_mut().push("toggle_commit_box_collapsed");
        }
        fn set_commit_no_verify(&self, _tab_id: u64, _checked: bool, _cx: &mut App) {
            self.events.borrow_mut().push("set_commit_no_verify");
        }
        fn set_commit_amend(
            &self,
            _tab_id: u64,
            _checked: bool,
            _window: &mut Window,
            _cx: &mut App,
        ) {
            self.events.borrow_mut().push("set_commit_amend");
        }
        fn set_commit_push_after_commit(&self, _tab_id: u64, _checked: bool, _cx: &mut App) {
            self.events
                .borrow_mut()
                .push("set_commit_push_after_commit");
        }
        fn apply_commit_preset(
            &self,
            _tab_id: u64,
            _kind: &'static str,
            _window: &mut Window,
            _cx: &mut App,
        ) {
            self.events.borrow_mut().push("apply_commit_preset");
        }
        fn load_commit_template(&self, _tab_id: u64, _window: &mut Window, _cx: &mut App) {
            self.events.borrow_mut().push("load_commit_template");
        }
        fn commit_multiline_paste(
            &self,
            _tab_id: u64,
            _summary: String,
            _description: String,
            _window: &mut Window,
            _cx: &mut App,
        ) {
            self.events.borrow_mut().push("commit_multiline_paste");
        }
        fn submit_commit(&self, _tab_id: u64, _window: &mut Window, _cx: &mut App) {
            self.events.borrow_mut().push("submit_commit");
        }
        fn abort_merge(&self, _tab_id: u64, _window: &mut Window, _cx: &mut App) {
            self.events.borrow_mut().push("abort_merge");
        }
        fn select_diff_hunk(&self, _hunk_index: usize, _window: &mut Window, _cx: &mut App) {
            self.events.borrow_mut().push("select_diff_hunk");
        }
    }

    #[gpui_kit::test]
    fn workspace_host_adapter_routes_all_component_bundles(cx: &mut gpui_kit::TestAppContext) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let adapter = WorkspaceHostAdapter::new(RecordingHost {
            events: Rc::clone(&events),
        });

        let sidebar = adapter.sidebar_host();
        let graph = adapter.commit_graph_callbacks();
        let detail = adapter.commit_detail_callbacks();
        let diff = adapter.diff_viewer_callbacks_default();
        let file_tree = adapter.file_tree_callbacks();
        let commit_box = adapter.commit_box_callbacks(1);

        cx.update(|cx| {
            (sidebar.on_notify)(cx);
            (sidebar.on_reveal_commit)(1, [1u8; 20], cx);
            (graph.body_host.on_select_working_tree)(cx);
            (graph.body_host.on_select_commit)([2u8; 20], cx);
            (graph.body_host.on_checkout_local_branch)("main".to_owned(), cx);
            (graph.body_host.on_stage_all)(cx);
            (graph.body_host.on_unstage_all)(cx);
            (detail.on_close)(cx);
            if let Some(redraw) = diff.on_request_redraw.as_ref() {
                redraw(cx);
            }
            (file_tree.on_set_view)(FileTreeView::List, cx);
            (file_tree.on_stage_path)(PathBuf::from("src/main.rs"), false, cx);
            (file_tree.on_select_path)(PathBuf::from("src/main.rs"), false, cx);
        });

        let window_cx = cx.add_empty_window();
        window_cx.update(|window, cx| {
            let click = ClickEvent::default();
            (diff.on_select_hunk)(2, window, cx);
            (diff.on_close)(&click, window, cx);
            (commit_box.on_toggle_collapsed)(&click, window, cx);
            (commit_box.on_no_verify_change)(&true, window, cx);
            (commit_box.on_amend_change)(&true, window, cx);
            (commit_box.on_push_after_commit_change)(&true, window, cx);
            (commit_box.on_apply_preset)("feat", window, cx);
            (commit_box.on_load_template)(&click, window, cx);
            (commit_box.on_multiline_paste)("summary".to_owned(), "body".to_owned(), window, cx);
            (commit_box.on_commit)(&click, window, cx);
            (commit_box.on_abort_merge)(&click, window, cx);
        });

        assert_eq!(
            events.borrow().as_slice(),
            &[
                "notify",
                "reveal_commit",
                "select_working_tree",
                "select_commit",
                "checkout_local_branch",
                "stage_all",
                "unstage_all",
                "close_commit_detail",
                "notify",
                "set_file_tree_view",
                "stage_file_path",
                "select_working_tree_path",
                "select_diff_hunk",
                "close_diff",
                "toggle_commit_box_collapsed",
                "set_commit_no_verify",
                "set_commit_amend",
                "set_commit_push_after_commit",
                "apply_commit_preset",
                "load_commit_template",
                "commit_multiline_paste",
                "submit_commit",
                "abort_merge",
            ]
        );
    }

    #[gpui_kit::test]
    fn shell_platform_callbacks_default_are_safe_noops(cx: &mut gpui_kit::TestAppContext) {
        let callbacks = ShellPlatformCallbacks::default();
        cx.update(|cx| {
            (callbacks.on_sync_recent_repos)(&[], &HashMap::new(), None, cx);
            (callbacks.on_refresh_native_menus)(&[], cx);
            assert_eq!(
                (callbacks.on_update_global_hotkey)(Some("cmd-shift-g"), cx).unwrap(),
                None
            );
            assert!(callbacks.on_warmup_environment.is_none());
        });
    }
}
