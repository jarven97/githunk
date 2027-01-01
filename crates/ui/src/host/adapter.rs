use crate::ui::commit_box::CommitBoxCallbacks;
use crate::ui::commit_detail::CommitDetailCallbacks;
use crate::ui::commit_graph::{CommitGraphBodyHost, CommitGraphCallbacks};
use crate::ui::commit_menu::CommitMenuHost;
use crate::ui::diff_viewer::{
    CodePointerCallbacks, DiffLineClickCallback, DiffTextHoverCallback, DiffViewerCallbacks,
};
use crate::ui::file_tree::FileTreeCallbacks;
use crate::ui::sidebar::SidebarHost;
use std::rc::Rc;

use super::*;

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
            branch_plugin_items: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.branch_context_menu_items(cx)
            }),
            run_branch_plugin_item: Rc::new({
                let h = Rc::clone(h);
                move |command_id, branch, window, cx| {
                    h.run_branch_context_menu_item(command_id, branch, window, cx)
                }
            }),
            commit_plugin_items: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.commit_context_menu_items(cx)
            }),
            run_commit_plugin_item: Rc::new({
                let h = Rc::clone(h);
                move |command_id, author_email, author_name, window, cx| {
                    h.run_commit_context_menu_item(
                        command_id,
                        author_email,
                        author_name,
                        window,
                        cx,
                    )
                }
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
            on_set_branch_view_mode: Rc::new({
                let h = Rc::clone(h);
                move |mode, cx| h.set_branch_view_mode(mode, cx)
            }),
            on_set_branch_sort_order: Rc::new({
                let h = Rc::clone(h);
                move |order, cx| h.set_branch_sort_order(order, cx)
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
            on_load_more: Rc::new({
                let h = Rc::clone(h);
                move |cx| h.load_more_history(cx)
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
            on_decorate_text: None,
            on_open_url: None,
            author_avatar_resolver: None,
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
            on_load_commit_body: None,
            on_resolve_author: None,
        }
    }

    pub fn diff_viewer_callbacks(
        &self,
        pointer: CodePointerCallbacks,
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
            on_set_encoding: None,
            on_toggle_search: Rc::new({
                let h = Rc::clone(h);
                move |event, window, cx| h.toggle_diff_search(event, window, cx)
            }),
            on_toggle_multi_file: Rc::new({
                let h = Rc::clone(h);
                move |event, window, cx| h.toggle_diff_multi_file(event, window, cx)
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
            on_pop_out: Some(Rc::new({
                let h = Rc::clone(h);
                move |event, window, cx| h.pop_out_diff(event, window, cx)
            })),
            on_close: Rc::new({
                let h = Rc::clone(h);
                move |event, window, cx| h.close_diff(event, window, cx)
            }),
            on_request_redraw: Some(Rc::new({
                let h = Rc::clone(h);
                move |cx| h.notify(cx)
            })),
        }
    }

    pub fn diff_viewer_callbacks_default(&self) -> DiffViewerCallbacks {
        self.diff_viewer_callbacks(
            CodePointerCallbacks::default(),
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
