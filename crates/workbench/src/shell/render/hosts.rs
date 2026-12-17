use super::*;

struct WorkbenchWorkspaceHost {
    app: WeakEntity<AppShell>,
}

impl githunk_ui::WorkspaceHost for WorkbenchWorkspaceHost {
    fn is_scope_active(&self, tab_id: u64, worktree: &Path, cx: &App) -> bool {
        self.app.upgrade().is_some_and(|app| {
            app.read(cx).active_tab().is_some_and(|tab| {
                let tab = tab.read(cx);
                tab.id == tab_id && tab.active_worktree == worktree
            })
        })
    }

    fn notify(&self, cx: &mut App) {
        self.app.update(cx, |_, cx| cx.notify()).ok();
    }

    fn is_graph_resizing(&self, cx: &App) -> bool {
        cx.has_active_drag()
            && self
                .app
                .upgrade()
                .is_some_and(|app| app.read(cx).graph_ui.commit_graph_resize_origin.is_some())
    }

    fn select_working_tree(&self, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.select_working_tree(cx))
            .ok();
    }

    fn toggle_working_tree_selection(&self, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.toggle_working_tree_selection(window, cx);
            })
            .ok();
    }

    fn checkout_local_branch(&self, branch: String, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.checkout_local_branch_ref(branch, cx))
            .ok();
    }

    fn checkout_remote_branch(&self, remote_branch: String, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.checkout_remote_branch_ref(remote_branch, window, cx);
            })
            .ok();
    }

    fn toggle_commit_selection(&self, oid: [u8; 20], window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.toggle_commit_selection(oid, window, cx);
            })
            .ok();
    }

    fn select_commit(&self, oid: [u8; 20], cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.select_commit(oid, cx))
            .ok();
    }

    fn on_graph_scroll_offset_y(&self, offset_y: f32, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.on_commit_graph_scrolled(offset_y, cx);
            })
            .ok();
    }

    fn stash_changes(&self, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.stash_changes(false, cx))
            .ok();
    }

    fn stage_all(&self, cx: &mut App) {
        self.app.update(cx, |app, cx| app.stage_all(cx)).ok();
    }

    fn unstage_all(&self, cx: &mut App) {
        self.app.update(cx, |app, cx| app.unstage_all(cx)).ok();
    }

    fn discard_all(&self, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.confirm_discard_all(window, cx))
            .ok();
    }

    fn start_column_resize(&self, x: f32, column: githunk_ui::CommitGraphColumn, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.graph_ui.commit_graph_resize_origin =
                    Some((x, column, app.graph_ui.commit_graph_column_widths));
                cx.notify();
            })
            .ok();
    }

    fn drag_column_resize(&self, position_x: Pixels, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                let Some((start_x, column, start_widths)) = app.graph_ui.commit_graph_resize_origin
                else {
                    return;
                };
                let visible = app.graph_ui.visible_columns();
                let available_width = ui::available_table_width_for(
                    f32::from(app.graph_ui.commit_graph_scroll.bounds().size.width),
                    visible.len(),
                );
                app.graph_ui.commit_graph_column_widths = ui::resize_column_widths_for(
                    start_widths,
                    &visible,
                    column,
                    f32::from(position_x - px(start_x)),
                    available_width,
                );
                cx.notify();
            })
            .ok();
    }

    fn end_column_resize(&self, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                if app.graph_ui.commit_graph_resize_origin.take().is_some() {
                    app.settings_form.settings.commit_graph_column_widths =
                        Some(app.graph_ui.commit_graph_column_widths);
                    app.save_settings();
                    cx.notify();
                }
            })
            .ok();
    }

    fn reset_column_width(&self, column: githunk_ui::CommitGraphColumn, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                let visible = app.graph_ui.visible_columns();
                let available_width = ui::available_table_width_for(
                    f32::from(app.graph_ui.commit_graph_scroll.bounds().size.width),
                    visible.len(),
                );
                app.graph_ui.commit_graph_column_widths = ui::reset_column_widths_for(
                    app.graph_ui.commit_graph_column_widths,
                    &visible,
                    column,
                    available_width,
                );
                app.settings_form.settings.commit_graph_column_widths =
                    Some(app.graph_ui.commit_graph_column_widths);
                app.save_settings();
                cx.notify();
            })
            .ok();
    }

    fn drag_column_move(
        &self,
        indicator: Option<(githunk_ui::CommitGraphColumn, githunk_ui::DragInsertSide)>,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.set_commit_graph_column_drag_indicator(indicator, cx);
            })
            .ok();
    }

    fn drop_column(
        &self,
        dragged: githunk_ui::CommitGraphColumn,
        target: githunk_ui::CommitGraphColumn,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.drop_commit_graph_column(dragged, target, cx);
            })
            .ok();
    }

    fn toggle_column_visibility(&self, column: githunk_ui::CommitGraphColumn, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.toggle_commit_graph_column_visibility(column, cx);
            })
            .ok();
    }

    fn reset_columns(&self, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.reset_commit_graph_columns(cx);
            })
            .ok();
    }

    fn scroll_graph_to_top(&self, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.handle_commit_graph_header_double_click(cx);
            })
            .ok();
    }

    fn step_commit_search(&self, forward: bool, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.step_commit_search(forward, cx))
            .ok();
    }

    fn set_commit_search_options(&self, options: githunk_git_types::SearchOptions, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.set_commit_search_options(options, cx);
            })
            .ok();
    }

    fn clear_commit_search(&self, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.clear_commit_search(window, cx))
            .ok();
    }

    fn clear_graph_visibility(&self, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                if let Some(tab) = app.active_tab() {
                    app.clear_history_visibility(&tab, cx);
                }
            })
            .ok();
    }

    fn clear_sidebar_search(&self, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.clear_sidebar_search(window, cx))
            .ok();
    }

    fn set_sidebar_search_options(&self, options: githunk_git_types::SearchOptions, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                if let Some(tab) = app.active_tab() {
                    tab.update(cx, |tab, cx| {
                        tab.set_sidebar_search_options(options);
                        cx.notify();
                    });
                    app.sidebar_view.update(cx, |_, cx| cx.notify());
                    cx.notify();
                }
            })
            .ok();
    }

    fn run_sidebar_git_action(
        &self,
        tab: Entity<RepoTab>,
        action: ui::sidebar::SidebarGitAction,
        worktree: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.run_sidebar_git_action(tab, action, worktree, window, cx);
            })
            .ok();
    }

    fn switch_worktree(&self, tab_id: u64, path: PathBuf, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.switch_worktree(tab_id, path, cx))
            .ok();
    }

    fn reveal_commit(&self, tab_id: u64, oid: [u8; 20], cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.reveal_sidebar_commit(tab_id, oid, cx))
            .ok();
    }

    fn reveal_searched_branch(
        &self,
        tab_id: u64,
        oid: [u8; 20],
        target: githunk_git_types::VisibilityTarget,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.reveal_sidebar_searched_branch(tab_id, oid, target, cx);
            })
            .ok();
    }

    fn toggle_commit_from_sidebar(
        &self,
        tab_id: u64,
        oid: [u8; 20],
        window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.toggle_sidebar_commit(tab_id, oid, window, cx);
            })
            .ok();
    }

    fn enter_submodule(&self, tab_id: u64, path: PathBuf, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.enter_submodule(tab_id, path, cx))
            .ok();
    }

    fn open_repository(&self, path: PathBuf, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.open_repository(path, cx))
            .ok();
    }

    fn add_remote(
        &self,
        tab: Entity<RepoTab>,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.add_remote(tab, name, fetch_url, push_url, cx);
            })
            .ok();
    }

    fn edit_remote(
        &self,
        tab: Entity<RepoTab>,
        current_name: String,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.edit_remote(tab, current_name, name, fetch_url, push_url, cx);
            })
            .ok();
    }

    fn remove_remote(&self, tab: Entity<RepoTab>, name: String, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.remove_remote(tab, name, cx))
            .ok();
    }

    fn fetch_remote(&self, tab: Entity<RepoTab>, name: String, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.fetch_remote(tab, name, cx))
            .ok();
    }

    fn toggle_hide(
        &self,
        tab: &Entity<RepoTab>,
        target: githunk_git_types::VisibilityTarget,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| app.toggle_hide(tab, target, cx))
            .ok();
    }

    fn toggle_solo(
        &self,
        tab: &Entity<RepoTab>,
        target: githunk_git_types::VisibilityTarget,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| app.toggle_solo(tab, target, cx))
            .ok();
    }

    fn commit_action_is_current(
        &self,
        tab_id: u64,
        worktree: &Path,
        oid: [u8; 20],
        cx: &mut App,
    ) -> bool {
        self.app
            .update(cx, |app, cx| {
                app.commit_action_is_current(tab_id, worktree, oid, cx)
            })
            .unwrap_or(false)
    }

    fn run_commit_operation(
        &self,
        tab: Entity<RepoTab>,
        oid: [u8; 20],
        action: githunk_ui::CommitHistoryAction,
        cx: &mut App,
    ) -> bool {
        self.app
            .update(cx, |app, cx| app.run_commit_operation(tab, oid, action, cx))
            .unwrap_or(false)
    }

    fn abort_rebase(&self, tab: &Entity<RepoTab>, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.abort_rebase(tab, cx))
            .ok();
    }

    fn continue_rebase(&self, tab: &Entity<RepoTab>, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.continue_rebase_tab(tab, cx))
            .ok();
    }

    fn skip_rebase(&self, tab: &Entity<RepoTab>, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.skip_rebase_tab(tab, cx))
            .ok();
    }

    fn open_interactive_rebase(
        &self,
        tab: Entity<RepoTab>,
        base_oid: [u8; 20],
        window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.open_interactive_rebase(tab, base_oid, window, cx)
            })
            .ok();
    }

    fn start_bisect_good(&self, tab: Entity<RepoTab>, good_oid: [u8; 20], cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.start_bisect_good(tab, good_oid, cx))
            .ok();
    }

    fn delete_tag(&self, tab: Entity<RepoTab>, tag: String, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.delete_local_tag_tab(tab, tag, cx))
            .ok();
    }

    fn delete_remote_tag(&self, tab: Entity<RepoTab>, remote: String, tag: String, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.delete_remote_tag_tab(tab, remote, tag, cx)
            })
            .ok();
    }

    fn delete_tag_everywhere(
        &self,
        tab: Entity<RepoTab>,
        remote: String,
        tag: String,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.delete_tag_everywhere_tab(tab, remote, tag, cx)
            })
            .ok();
    }

    fn append_copy_patch_menu(
        &self,
        tab: &Entity<RepoTab>,
        commit: githunk_git_types::CommitInfo,
        preferred_branch: Option<String>,
        menu: gpui_kit::component::menu::PopupMenu,
        cx: &mut App,
    ) -> gpui_kit::component::menu::PopupMenu {
        let mut menu_slot = Some(menu);
        if let Ok(updated) = self.app.update(cx, |app, cx| {
            app.commit_copy_patch_menu(tab, commit, preferred_branch, menu_slot.take().unwrap(), cx)
        }) {
            updated
        } else {
            menu_slot.take().unwrap()
        }
    }

    fn append_compare_menu(
        &self,
        tab: &Entity<RepoTab>,
        commit: githunk_git_types::CommitInfo,
        menu: gpui_kit::component::menu::PopupMenu,
        cx: &mut App,
    ) -> gpui_kit::component::menu::PopupMenu {
        let mut menu_slot = Some(menu);
        if let Ok(updated) = self.app.update(cx, |app, cx| {
            app.commit_compare_menu(tab, commit, menu_slot.take().unwrap(), cx)
        }) {
            updated
        } else {
            menu_slot.take().unwrap()
        }
    }

    fn open_author_activity(&self, email: String, name: String, window: &mut Window, cx: &mut App) {
        let target = githunk_activity::ActivityLaunchTarget::Author { email, name };
        self.app
            .update(cx, |app, cx| {
                app.open_activity(Some(target), window, cx);
            })
            .ok();
    }

    fn add_solo_targets(
        &self,
        tab: &Entity<RepoTab>,
        targets: Vec<githunk_git_types::VisibilityTarget>,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| app.add_solo_targets(tab, targets, cx))
            .ok();
    }

    fn clear_history_visibility(&self, tab: &Entity<RepoTab>, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.clear_history_visibility(tab, cx))
            .ok();
    }

    fn start_branch_review(&self, branch: String, compare_base: bool, cx: &mut App) {
        let mode = if compare_base {
            crate::shell::review::BranchReviewMode::Base
        } else {
            crate::shell::review::BranchReviewMode::Incremental
        };
        self.app
            .update(cx, |app, cx| app.start_branch_review(branch, mode, cx))
            .ok();
    }

    fn clear_branch_bookmark(&self, branch: String, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.clear_branch_bookmark(branch, cx))
            .ok();
    }

    fn select_commit_path(&self, path: PathBuf, _window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.select_commit_path(path, cx))
            .ok();
    }

    fn select_comparison_path(&self, path: PathBuf, _window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.select_comparison_path(path, cx))
            .ok();
    }

    fn append_open_with_menu(
        &self,
        menu: gpui_kit::component::menu::PopupMenu,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<gpui_kit::component::menu::PopupMenu>,
    ) -> gpui_kit::component::menu::PopupMenu {
        AppShell::append_open_with_menu_for_path(self.app.clone(), menu, path, true, window, cx)
    }

    fn copy_file_path(&self, path: PathBuf, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.copy_worktree_path(path, cx))
            .ok();
    }

    fn swap_comparison(&self, cx: &mut App) {
        self.app.update(cx, |app, cx| app.swap_comparison(cx)).ok();
    }

    fn set_commit_file_tree_view(&self, view: githunk_file_tree::FileTreeView, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.set_commit_file_tree_view(view, cx))
            .ok();
    }

    fn set_commit_files_all_expanded(&self, expanded: bool, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.set_all_commit_file_items_expanded(expanded, cx)
            })
            .ok();
    }

    fn toggle_commit_detail_commits_collapsed(&self, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.file_tree_diff.cd_commits_collapsed = !app.file_tree_diff.cd_commits_collapsed;
                cx.notify();
            })
            .ok();
    }

    fn toggle_commit_detail_files_collapsed(&self, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.file_tree_diff.commit_files_collapsed =
                    !app.file_tree_diff.commit_files_collapsed;
                cx.notify();
            })
            .ok();
    }

    fn close_commit_detail(&self, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.select_working_tree(cx))
            .ok();
    }

    fn set_diff_mode(
        &self,
        state: Entity<DiffState>,
        mode: DiffMode,
        _window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| app.set_diff_mode(&state, mode, cx))
            .ok();
    }

    fn set_diff_split_ratio(&self, ratio: f32, persist: bool, _window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.set_diff_split_ratio(ratio, persist, cx))
            .ok();
    }

    fn toggle_diff_markdown_preview(
        &self,
        _event: &ClickEvent,
        _window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| app.toggle_diff_markdown_preview(cx))
            .ok();
    }

    fn toggle_diff_full_context(
        &self,
        state: Entity<DiffState>,
        _window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| app.toggle_diff_full_context(&state, cx))
            .ok();
    }

    fn set_diff_inline_mode(
        &self,
        state: Entity<DiffState>,
        mode: githunk_ui::settings::DiffInlineMode,
        _window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| app.set_diff_inline_mode(&state, mode, cx))
            .ok();
    }

    fn toggle_diff_search(&self, _event: &ClickEvent, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.toggle_diff_search(window, cx))
            .ok();
    }

    fn enter_submodule_from_diff(&self, path: PathBuf, _window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                if let Some(tab) = app.active_tab() {
                    let tab_id = tab.read(cx).id;
                    app.enter_submodule(tab_id, path, cx);
                }
            })
            .ok();
    }

    fn resolve_submodule_conflict(
        &self,
        path: PathBuf,
        resolution: githunk_git_types::SubmoduleConflictResolution,
        _window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.resolve_submodule_conflict(path, resolution, cx);
            })
            .ok();
    }

    fn stage_selected_diff(&self, _event: &ClickEvent, _window: &mut Window, cx: &mut App) {
        self.app.update(cx, |app, cx| app.stage_selected(cx)).ok();
    }

    fn select_diff_hunk(&self, index: usize, _window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.set_active_hunk_index(index, cx))
            .ok();
    }

    fn stage_diff_patch(&self, patch: String, _window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.apply_partial_patch(patch, PartialPatchKind::Stage, cx)
            })
            .ok();
    }

    fn unstage_diff_patch(&self, patch: String, _window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.apply_partial_patch(patch, PartialPatchKind::Unstage, cx)
            })
            .ok();
    }

    fn discard_diff_patch(&self, patch: String, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.confirm_discard_patch(patch, window, cx))
            .ok();
    }

    fn save_resolved_conflict(
        &self,
        path: PathBuf,
        content: String,
        _window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.save_and_stage_resolved_conflict(path, content, cx);
            })
            .ok();
    }

    fn close_diff(&self, _event: &ClickEvent, _window: &mut Window, cx: &mut App) {
        self.app.update(cx, |app, cx| app.show_graph(cx)).ok();
    }

    // --- Working Tree File Tree ---

    fn refresh_changed_files(&self, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                if let Some(tab) = app.active_tab() {
                    app.refresh_tab_manual(tab, cx);
                }
            })
            .ok();
    }

    fn set_file_tree_view(&self, view: ui::FileTreeView, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.set_file_tree_view(view, cx))
            .ok();
    }

    fn set_file_tree_all_expanded(&self, expanded: bool, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.set_all_file_items_expanded(expanded, cx))
            .ok();
    }

    fn stage_file_path(&self, path: PathBuf, unstage: bool, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.stage_path(path, unstage, cx))
            .ok();
    }

    fn stage_dir_path(&self, dir: PathBuf, unstage: bool, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.stage_directory(dir, unstage, cx))
            .ok();
    }

    fn select_working_tree_path(&self, path: PathBuf, staged: bool, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.select_path(path, staged, cx))
            .ok();
    }

    fn discard_file_path(&self, path: PathBuf, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.confirm_discard_path(path, window, cx))
            .ok();
    }

    fn stash_file_path(&self, path: PathBuf, cx: &mut App) {
        self.app.update(cx, |app, cx| app.stash_path(path, cx)).ok();
    }

    fn stash_dir_path(&self, dir: PathBuf, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.stash_directory(dir, cx))
            .ok();
    }

    fn ignore_file_pattern(&self, pattern: String, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.ignore_path_pattern(pattern, cx))
            .ok();
    }

    fn create_file_patch(&self, path: PathBuf, staged: bool, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.create_patch_for_path(path, staged, cx))
            .ok();
    }

    fn delete_file_path(&self, path: PathBuf, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.confirm_delete_path(path, window, cx))
            .ok();
    }

    fn resolve_file_tree_submodule_conflict(
        &self,
        path: PathBuf,
        resolution: githunk_git_types::SubmoduleConflictResolution,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.resolve_submodule_conflict(path, resolution, cx);
            })
            .ok();
    }

    // --- Commit Box ---

    fn toggle_commit_box_collapsed(&self, _tab_id: u64, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.toggle_commit_box_collapsed(cx))
            .ok();
    }

    fn set_commit_no_verify(&self, tab_id: u64, checked: bool, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.update_tab(
                    tab_id,
                    |tab, cx| {
                        tab.set_no_verify(checked);
                        cx.notify();
                    },
                    cx,
                );
            })
            .ok();
    }

    fn set_commit_amend(&self, tab_id: u64, checked: bool, _window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.set_amend(tab_id, checked, cx);
                cx.notify();
            })
            .ok();
    }

    fn set_commit_push_after_commit(&self, tab_id: u64, checked: bool, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.update_tab(
                    tab_id,
                    |tab, cx| {
                        tab.set_push_after_commit(checked);
                        cx.notify();
                    },
                    cx,
                );
            })
            .ok();
    }

    fn apply_commit_preset(
        &self,
        _tab_id: u64,
        kind: &'static str,
        _window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| app.apply_conventional_commit_preset(kind, cx))
            .ok();
    }

    fn load_commit_template(&self, _tab_id: u64, _window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.load_commit_template_into_box(cx))
            .ok();
    }

    fn commit_multiline_paste(
        &self,
        _tab_id: u64,
        summary: String,
        description: String,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.apply_commit_inputs(summary, description, true, window, cx);
            })
            .ok();
    }

    fn submit_commit(&self, _tab_id: u64, _window: &mut Window, cx: &mut App) {
        self.app.update(cx, |app, cx| app.commit_active(cx)).ok();
    }

    fn abort_merge(&self, _tab_id: u64, _window: &mut Window, cx: &mut App) {
        self.app.update(cx, |app, cx| app.abort_merge(cx)).ok();
    }
}

impl AppShell {
    pub fn workspace_host_adapter(app: WeakEntity<Self>) -> githunk_ui::WorkspaceHostAdapter {
        githunk_ui::WorkspaceHostAdapter::new(WorkbenchWorkspaceHost { app })
    }

    pub(super) fn image_view_callbacks(app: WeakEntity<Self>) -> ui::ImageViewCallbacks {
        ui::ImageViewCallbacks {
            on_zoom_in: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_in();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_zoom_out: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_out();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_reset: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.reset();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_wheel_zoom: std::rc::Rc::new({
                let app = app.clone();
                move |delta_y, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_by_wheel(delta_y);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_pinch_zoom: std::rc::Rc::new({
                let app = app.clone();
                move |delta, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_by_pinch(delta);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_drag_start: std::rc::Rc::new({
                let app = app.clone();
                move |x, y, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.start_drag(x, y);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_drag_move: std::rc::Rc::new({
                let app = app.clone();
                move |x, y, _, cx| {
                    app.update(cx, |app, cx| {
                        if app.file_tree_diff.image_view.update_drag(x, y) {
                            cx.notify();
                        }
                    })
                    .ok();
                }
            }),
            on_drag_end: std::rc::Rc::new(move |_, cx| {
                app.update(cx, |app, cx| {
                    if app.file_tree_diff.image_view.end_drag() {
                        cx.notify();
                    }
                })
                .ok();
            }),
        }
    }

    pub(super) fn prepare_code_search(
        &mut self,
        diff_state: &Entity<DiffState>,
        active_patch: Option<&str>,
        colors: gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> (
        Vec<gpui_kit::component::diff::DiffSpanHighlight>,
        Vec<gpui_kit::component::diff::DiffDecoration>,
        Vec<AnyElement>,
        bool,
    ) {
        let (diff_mode, selected_text, selected_side_hint, fp) = {
            let state = diff_state.read(cx);
            let diff_mode = if self.file_tree_diff.diff_blame_enabled {
                DiffMode::Unified
            } else {
                state.mode()
            };
            let selected_text = state.selected_text(cx);
            let selected_side_hint = state.selected_lines().map(|r| r.side());
            let fp = ui::files_fingerprint_fast(state.files(), active_patch);
            (diff_mode, selected_text, selected_side_hint, fp)
        };
        if self.search_inputs.diff_search.needs_sync(
            fp,
            diff_mode,
            &selected_text,
            selected_side_hint,
        ) {
            let diff_files = diff_state.read(cx).files().to_vec();
            self.search_inputs
                .diff_search
                .sync_for_files(fp, diff_mode, active_patch, &diff_files);
            self.search_inputs.diff_search.sync_selection_text(
                &selected_text,
                selected_side_hint,
                diff_mode,
                &diff_files,
            );
        }
        self.build_code_search_overlays(diff_mode, colors, cx)
    }

    pub fn build_code_search_overlays(
        &mut self,
        diff_mode: DiffMode,
        colors: gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> (
        Vec<gpui_kit::component::diff::DiffSpanHighlight>,
        Vec<gpui_kit::component::diff::DiffDecoration>,
        Vec<AnyElement>,
        bool,
    ) {
        let (spans, decos) = self.search_inputs.diff_search.build_highlights(colors);
        let (has_left, has_right) = self.search_inputs.diff_search.available_sides();
        let app_weak = cx.weak_entity();
        let overlays = ui::render_diff_search_overlays(
            ui::DiffSearchOverlayProps {
                split_mode: diff_mode == DiffMode::Split,
                has_left,
                has_right,
                left: ui::DiffSearchPaneProps {
                    open: self.search_inputs.diff_search.left.open,
                    input: self.search_inputs.diff_search_left_input.clone(),
                    options: self.search_inputs.diff_search.left.options,
                    match_count: self.search_inputs.diff_search.left.matches.len(),
                    active_index: self.search_inputs.diff_search.left.active_index,
                    regex_error: self.search_inputs.diff_search.left.regex_error.clone(),
                },
                right: ui::DiffSearchPaneProps {
                    open: self.search_inputs.diff_search.right.open,
                    input: self.search_inputs.diff_search_right_input.clone(),
                    options: self.search_inputs.diff_search.right.options,
                    match_count: self.search_inputs.diff_search.right.matches.len(),
                    active_index: self.search_inputs.diff_search.right.active_index,
                    regex_error: self.search_inputs.diff_search.right.regex_error.clone(),
                },
            },
            ui::DiffSearchBarCallbacks {
                on_toggle_case_sensitive: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_case(side, cx))
                            .ok();
                    }
                }),
                on_toggle_whole_word: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_word(side, cx))
                            .ok();
                    }
                }),
                on_toggle_regex: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_regex(side, cx))
                            .ok();
                    }
                }),
                on_step: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, forward, _, cx| {
                        app.update(cx, |app, cx| app.step_diff_search_side(side, forward, cx))
                            .ok();
                    }
                }),
                on_close: std::rc::Rc::new(move |side, window, cx| {
                    app_weak
                        .update(cx, |app, cx| app.close_diff_search_side(side, window, cx))
                        .ok();
                }),
            },
            colors,
        );
        (
            spans,
            decos,
            overlays,
            self.search_inputs.diff_search.is_any_open(),
        )
    }

    pub(super) fn code_pointer_callbacks(
        app_weak: gpui_kit::WeakEntity<Self>,
        on_context_menu: Option<ui::DiffCodeContextMenuCallback>,
    ) -> ui::CodePointerCallbacks {
        ui::CodePointerCallbacks {
            on_line_hover: std::rc::Rc::new({
                let app = app_weak.clone();
                move |pos, _, cx| {
                    let pos = pos.cloned();
                    app.update(cx, |app, _| app.record_diff_line_hover(pos.as_ref()))
                        .ok();
                }
            }),
            on_hover_exit: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, _| app.clear_hovered_code_line()).ok();
                }
            }),
            on_mouse_down: std::rc::Rc::new({
                let app = app_weak.clone();
                move |shift, _, cx| {
                    app.update(cx, |app, _| app.begin_code_text_drag(shift))
                        .ok();
                }
            }),
            on_mouse_up: std::rc::Rc::new(move |released_inside, window, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        app.end_code_text_drag(released_inside, window, cx)
                    })
                    .ok();
            }),
            on_context_menu,
        }
    }
}
