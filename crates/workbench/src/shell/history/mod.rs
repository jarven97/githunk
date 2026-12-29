mod load;
mod search;

use super::*;

impl AppShell {
    pub fn set_commit_author_filter_for_scope(
        &mut self,
        scope: &(u64, PathBuf),
        identities: &[String],
        cx: &mut Context<Self>,
    ) {
        let active_tab = self.active_tab();
        if !ui::author_filter_scope_is_active(active_tab.as_ref(), cx, scope) {
            return;
        }
        let Some(tab) = self.repository_tabs().find(|tab| {
            let tab = tab.read(cx);
            tab.id == scope.0 && tab.active_worktree == scope.1
        }) else {
            return;
        };
        tab.update(cx, |tab, _| tab.set_commit_author_filter(identities));
        if identities.is_empty() {
            self.maybe_shrink_history_window(tab, cx);
        } else if tab.read(cx).history_is_truncated()
            && tab.update(cx, |tab, _| tab.request_full_history())
        {
            self.load_history(tab, cx);
        }
        cx.notify();
    }

    pub fn set_commit_graph_column_drag_indicator(
        &mut self,
        indicator: Option<(CommitGraphColumn, DragInsertSide)>,
        cx: &mut Context<Self>,
    ) {
        if self.graph_ui.commit_graph_column_drag_indicator != indicator {
            self.graph_ui.commit_graph_column_drag_indicator = indicator;
            cx.notify();
        }
    }

    pub fn drop_commit_graph_column(
        &mut self,
        dragged: CommitGraphColumn,
        target: CommitGraphColumn,
        cx: &mut Context<Self>,
    ) {
        let side = self
            .graph_ui
            .commit_graph_column_drag_indicator
            .take()
            .filter(|&(col, _)| col == target)
            .map(|(_, side)| side)
            .unwrap_or_else(|| {
                let from = self
                    .graph_ui
                    .commit_graph_column_order
                    .iter()
                    .position(|&c| c == dragged)
                    .unwrap_or(0);
                let to = self
                    .graph_ui
                    .commit_graph_column_order
                    .iter()
                    .position(|&c| c == target)
                    .unwrap_or(0);
                if from < to {
                    DragInsertSide::After
                } else {
                    DragInsertSide::Before
                }
            });
        let next_order = CommitGraphColumn::reorder(
            self.graph_ui.commit_graph_column_order,
            dragged,
            target,
            side,
        );
        if next_order != self.graph_ui.commit_graph_column_order {
            self.graph_ui.commit_graph_column_order = next_order;
            self.settings_form.settings.commit_graph_column_order =
                (next_order != CommitGraphColumn::DEFAULT_ORDER).then_some(next_order);
            self.save_settings();
        }
        cx.notify();
    }

    pub fn toggle_commit_graph_column_visibility(
        &mut self,
        column: CommitGraphColumn,
        cx: &mut Context<Self>,
    ) {
        if column == CommitGraphColumn::Description {
            return;
        }
        if let Some(pos) = self
            .graph_ui
            .commit_graph_hidden_columns
            .iter()
            .position(|&c| c == column)
        {
            self.graph_ui.commit_graph_hidden_columns.remove(pos);
        } else {
            self.graph_ui.commit_graph_hidden_columns.push(column);
        }
        self.settings_form.settings.commit_graph_hidden_columns =
            self.graph_ui.commit_graph_hidden_columns.clone();
        self.save_settings();
        cx.notify();
    }

    pub fn reset_commit_graph_columns(&mut self, cx: &mut Context<Self>) {
        self.graph_ui.commit_graph_column_order = CommitGraphColumn::DEFAULT_ORDER;
        self.graph_ui.commit_graph_hidden_columns.clear();
        self.graph_ui.commit_graph_column_widths = ui::DEFAULT_COMMIT_GRAPH_COLUMN_WIDTHS;
        self.graph_ui.commit_graph_column_drag_indicator = None;
        self.settings_form.settings.commit_graph_column_order = None;
        self.settings_form
            .settings
            .commit_graph_hidden_columns
            .clear();
        self.settings_form.settings.commit_graph_column_widths = None;
        self.save_settings();
        cx.notify();
    }

    pub fn show_graph(&mut self, cx: &mut Context<Self>) {
        self.reset_blame_view();
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::DiffViewCleared, cx);
        ui::clear_diff_viewer_caches();
        ui::clear_conflict_editor_caches();
        ui::clear_image_viewer_cache();
        self.file_tree_diff.custom_diff_view.clear();
        self.file_tree_diff.custom_preview_view.clear();
        self.clear_file_preview_editor();
        self.clear_conflict_editor_state();
        self.file_tree_diff.diff_states.clear();
        self.file_tree_diff.comparison_diff_states.clear();
        self.file_tree_diff.comparison_diffs.clear();
        self.file_tree_diff.multi_file_diff_states.clear();
        self.file_tree_diff.multi_file_diffs.clear();
        self.file_tree_diff.active_plugin_center_view = None;
        self.file_tree_diff.blame_cache.clear();
        self.file_tree_diff.file_history_cache.clear();
        self.file_tree_diff
            .diff_center_view
            .update(cx, |view, _| view.clear());
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.show_graph();
                cx.notify();
            });
            self.sync_file_tree(cx);
            self.sync_commit_file_tree(cx);
        }
        cx.notify();
    }

    pub(crate) fn has_commit_selection(&self, cx: &App) -> bool {
        self.active_tab().is_some_and(|tab| {
            let tab = tab.read(cx);
            tab.selected_commit().is_some()
                || tab.comparison_target().is_some()
                || !tab.selected_commits().is_empty()
        })
    }

    pub(crate) fn blur_commit_inputs_if_focused(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .search_inputs
            .commit_summary_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
            || self
                .search_inputs
                .commit_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        {
            self.focus_handle.focus(window, cx);
        }
    }

    pub fn select_commit(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        // Any selection made from the graph replaces a sidebar jump that was
        // still waiting for its row to be loaded.
        self.graph_ui.pending_reveal = None;
        self.search_inputs.pending_commit_search_reveal = None;
        self.search_inputs.commit_search_reveal_generation = self
            .search_inputs
            .commit_search_reveal_generation
            .wrapping_add(1);
        self.search_inputs.pending_blur_commit_inputs = true;
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::DiffViewCleared, cx);
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.select_commit_single(oid);
                cx.notify();
            });
            if let Some((index, _, _)) = self.commit_row_position(oid, cx) {
                self.reveal_commit_lane(index, cx);
            }
            self.load_commit_files(tab, oid, cx);
            self.sync_commit_file_tree(cx);
            if let Some(repo) = self.active_repo_info(cx) {
                self.emit_plugin_event(
                    crate::plugin::WorkbenchEvent::DiffTargetChanged {
                        origin: repo.origin,
                        worktree_path: repo.worktree_path,
                        target: crate::plugin::ActiveDiffTarget::Commit {
                            oid: githunk_core::oid_hex(&oid),
                        },
                    },
                    cx,
                );
            }
        }
        cx.notify();
    }

    /// Selects a commit picked in the sidebar and puts its row in the middle of
    /// the graph.
    ///
    /// Branches, tags and stashes are rows in the sidebar but commits in the
    /// graph, so clicking one moves the graph to that commit instead of only
    /// highlighting the sidebar row. When the commit is not in the loaded page
    /// yet (an old tag clicked while the history is still loading) the jump is
    /// remembered and retried as soon as the history lands.
    pub fn reveal_sidebar_commit(&mut self, tab_id: u64, oid: [u8; 20], cx: &mut Context<Self>) {
        self.reveal_sidebar_commit_inner(tab_id, oid, None, cx);
    }

    /// Selects a branch chosen from sidebar search results. When Solo mode is
    /// active for other branches, automatically exits Solo mode so the target
    /// branch commit becomes visible and can be scrolled into view.
    pub fn reveal_sidebar_searched_branch(
        &mut self,
        tab_id: u64,
        oid: [u8; 20],
        target: VisibilityTarget,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (current_id, center_view, should_exit_solo) = {
            let tab_ref = tab.read(cx);
            let vis = tab_ref.history_visibility();
            let should_exit = !vis.solo.is_empty() && !vis.is_soloed(&target);
            (tab_ref.id, tab_ref.center_view(), should_exit)
        };
        if current_id != tab_id {
            return;
        }
        if !should_exit_solo {
            self.reveal_sidebar_commit_inner(tab_id, oid, None, cx);
            return;
        }
        let branch_label = target.label().to_owned();
        let cleared = tab.update(cx, |tab, cx| {
            let changed = tab.clear_solo();
            if changed {
                tab.error = None;
                tab.notice = Some(
                    crate::t!("graph.solo_auto_exited", branch = branch_label.as_str()).to_string(),
                );
                cx.notify();
            }
            changed
        });
        if cleared {
            app_log::info(
                "history",
                "visibility",
                format!("auto-exit-solo:{branch_label}"),
            );
            if center_view == CenterView::Diff {
                self.show_graph(cx);
            }
            self.select_commit(oid, cx);
            self.graph_ui.pending_reveal = Some((tab_id, oid));
            self.load_history(tab, cx);
        } else {
            self.reveal_sidebar_commit_inner(tab_id, oid, None, cx);
        }
    }

    pub fn toggle_sidebar_commit(
        &mut self,
        tab_id: u64,
        oid: [u8; 20],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reveal_sidebar_commit_inner(tab_id, oid, Some(window), cx);
    }

    pub(crate) fn reveal_sidebar_commit_inner(
        &mut self,
        tab_id: u64,
        oid: [u8; 20],
        toggle_window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (current_id, center_view, has_history) = {
            let tab = tab.read(cx);
            (tab.id, tab.center_view(), tab.history().is_some())
        };
        if current_id != tab_id {
            return;
        }
        if center_view == CenterView::Diff {
            self.show_graph(cx);
        }
        if let Some(window) = toggle_window {
            self.toggle_commit_selection(oid, window, cx);
        } else {
            self.select_commit(oid, cx);
        }
        if !self.reveal_commit_row(oid, cx) {
            self.graph_ui.pending_reveal = Some((tab_id, oid));
            let need_full_history = {
                let tab_ref = tab.read(cx);
                tab_ref.commit_index_by_oid(oid).is_none()
                    && !tab_ref.history_loading()
                    && tab_ref.history_is_truncated()
            };
            if need_full_history && tab.update(cx, |tab, _| tab.request_full_history()) {
                self.load_history(tab, cx);
                return;
            }
            if center_view == CenterView::Diff && has_history {
                cx.spawn(async move |app, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(16))
                        .await;
                    app.update(cx, |app, cx| app.apply_pending_reveal(cx)).ok();
                })
                .detach();
            }
        }
    }

    /// Brings a commit on screen, moving the graph only on the axes that need
    /// it.
    ///
    /// Centering a row that the reader can already see makes the list jump for
    /// no gain, so a sidebar click on a commit near the current scroll position
    /// leaves the graph where it is and only changes the selection. The same
    /// goes for the lanes: a commit far to the right is off screen even when
    /// its row is in view, so the graph scrolls sideways until its node shows.
    pub fn reveal_commit_row(&mut self, oid: [u8; 20], cx: &mut Context<Self>) -> bool {
        let Some((index, total_rows, visual_index)) = self.commit_row_position(oid, cx) else {
            return false;
        };
        let viewport_height = f32::from(self.graph_ui.commit_graph_scroll.bounds().size.height);
        if viewport_height <= 0.0 {
            return false;
        }
        let row_height = self.graph_ui.commit_graph_row_height;
        let top = visual_index as f32 * row_height;
        let mut moved = false;
        if top < self.graph_ui.commit_graph_offset_y - 0.5
            || top + row_height > self.graph_ui.commit_graph_offset_y + viewport_height + 0.5
        {
            self.scroll_row_to_middle(visual_index, total_rows, viewport_height);
            moved = true;
        }
        moved |= self.reveal_commit_lane(index, cx);
        if moved {
            cx.notify();
        }
        true
    }

    /// Where `oid` sits in the graph: its index in the history, the number of
    /// painted rows, and its row in the painted order (the working-tree row, if
    /// any, comes first).
    pub fn commit_row_position(
        &self,
        oid: [u8; 20],
        cx: &gpui_kit::App,
    ) -> Option<(usize, usize, usize)> {
        let tab = self.active_tab()?;
        let tab = tab.read(cx);
        let index = tab.commit_index_by_oid(oid)?;
        let total_commits = tab
            .history()
            .map(|history| history.commits.len())
            .unwrap_or(0);
        let wip_offset = ui::commit_row_offset_for_tab(tab);
        Some((index, total_commits + wip_offset, index + wip_offset))
    }

    /// Scrolls the graph sideways when the node of row `index` is outside the
    /// graph column.
    pub fn reveal_commit_lane(&mut self, index: usize, cx: &gpui_kit::App) -> bool {
        let Some((lane, lane_count)) = self.active_tab().and_then(|tab| {
            let tab = tab.read(cx);
            let layout = tab.graph_layout()?;
            Some((layout.rows.get(index)?.lane, layout.lane_count))
        }) else {
            return false;
        };
        let visible_columns = self.graph_ui.visible_columns();
        ui::reveal_commit_lane(
            &visible_columns,
            self.graph_ui.commit_graph_column_widths,
            &self.graph_ui.commit_graph_scroll,
            &self.graph_ui.commit_graph_horizontal_scroll,
            self.graph_ui.commit_graph_lane_step,
            lane,
            lane_count,
        )
    }

    /// Scrolls the row of `oid` to the vertical middle of the graph view,
    /// revealing its lane at the same time.
    ///
    /// Returns whether the commit is in the loaded history; the viewport is
    /// `0` before the graph has been laid out once, in which case there is
    /// nothing to center yet.
    pub fn center_commit_row(&mut self, oid: [u8; 20], cx: &mut Context<Self>) -> bool {
        let Some((index, total_rows, visual_index)) = self.commit_row_position(oid, cx) else {
            return false;
        };
        let viewport_height = f32::from(self.graph_ui.commit_graph_scroll.bounds().size.height);
        if viewport_height <= 0.0 {
            return false;
        }
        self.scroll_row_to_middle(visual_index, total_rows, viewport_height);
        self.reveal_commit_lane(index, cx);
        cx.notify();
        true
    }

    /// Puts a row in the vertical middle of the graph, clamped to the ends.
    pub fn scroll_row_to_middle(
        &mut self,
        visual_index: usize,
        total_rows: usize,
        viewport_height: f32,
    ) {
        let content_height = self.graph_ui.commit_graph_row_height * total_rows as f32;
        let max_offset = (content_height - viewport_height).max(0.0);
        let target = (visual_index as f32 * self.graph_ui.commit_graph_row_height
            - (viewport_height - self.graph_ui.commit_graph_row_height) * 0.5)
            .clamp(0.0, max_offset);
        self.graph_ui.commit_graph_offset_y = target;
        self.graph_ui
            .commit_graph_scroll
            .set_offset(point(px(0.0), px(-target)));
    }

    /// Finishes a sidebar jump whose commit was not in the history yet.
    pub fn apply_pending_reveal(&mut self, cx: &mut Context<Self>) {
        if let Some((tab_id, oid)) = self.graph_ui.pending_reveal {
            let active_tab = self.active_tab().filter(|tab| tab.read(cx).id == tab_id);
            match active_tab {
                None => {
                    self.graph_ui.pending_reveal = None;
                }
                Some(tab) => {
                    if self.reveal_commit_row(oid, cx) {
                        self.graph_ui.pending_reveal = None;
                        let needs_select = {
                            let tab_ref = tab.read(cx);
                            tab_ref.comparison_target().is_none()
                                && tab_ref.selected_commit() != Some(oid)
                        };
                        if needs_select {
                            tab.update(cx, |tab, cx| {
                                tab.select_commit_single(oid);
                                cx.notify();
                            });
                            self.search_inputs.pending_blur_commit_inputs = true;
                            self.load_commit_files(tab, oid, cx);
                            self.sync_commit_file_tree(cx);
                        }
                    } else {
                        let need_full = {
                            let tab_ref = tab.read(cx);
                            tab_ref.commit_index_by_oid(oid).is_none()
                                && !tab_ref.history_loading()
                                && tab_ref.history_is_truncated()
                        };
                        if need_full && tab.update(cx, |tab, _| tab.request_full_history()) {
                            self.load_history(tab, cx);
                        }
                    }
                }
            }
        }
        if let Some(tab_id) = self.active_tab().and_then(|tab| {
            let tab = tab.read(cx);
            tab.history().is_some().then_some(tab.id)
        }) {
            self.emit_plugin_event(
                crate::plugin::WorkbenchEvent::RepoHistoryLoaded { tab_id },
                cx,
            );
        }
    }

    pub fn select_working_tree(&mut self, cx: &mut Context<Self>) {
        self.search_inputs.pending_commit_search_reveal = None;
        self.search_inputs.commit_search_reveal_generation = self
            .search_inputs
            .commit_search_reveal_generation
            .wrapping_add(1);
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::DiffViewCleared, cx);
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.clear_commit_selection();
                cx.notify();
            });
            self.sync_file_tree(cx);
            self.load_active_diff(tab.clone(), cx);
            self.maybe_shrink_history_window(tab, cx);
            if let Some(repo) = self.active_repo_info(cx) {
                self.emit_plugin_event(
                    crate::plugin::WorkbenchEvent::DiffTargetChanged {
                        origin: repo.origin,
                        worktree_path: repo.worktree_path,
                        target: crate::plugin::ActiveDiffTarget::WorkingTree,
                    },
                    cx,
                );
            }
        }
        cx.notify();
    }

    /// Cmd/Ctrl+clicking the uncommitted (WIP) node toggles a comparison
    /// between the currently selected commit and the working tree.
    pub fn toggle_working_tree_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.ensure_inspector_expanded(window, cx);
        let (comparison, selected) = {
            let tab_ref = tab.read(cx);
            (tab_ref.comparison_target(), tab_ref.selected_commit())
        };
        match comparison {
            Some(Comparison::WorkingTree { oid }) => {
                self.select_commit(oid, cx);
            }
            _ => {
                if let Some(oid) = selected {
                    tab.update(cx, |tab, cx| {
                        tab.select_commit_single(oid);
                        tab.compare_commit_with_working_tree(oid);
                        cx.notify();
                    });
                    let target = Comparison::WorkingTree { oid };
                    self.search_inputs.pending_blur_commit_inputs = true;
                    self.sync_commit_file_tree(cx);
                    self.load_comparison_files(tab.clone(), target, cx);
                    self.load_comparison_diff(tab, cx);
                    cx.notify();
                } else {
                    self.select_working_tree(cx);
                }
            }
        }
    }

    pub fn toggle_commit_selection(
        &mut self,
        oid: [u8; 20],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_inspector_expanded(window, cx);
        self.select_commit_for_comparison(oid, cx);
    }

    pub fn select_commit_for_comparison(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        self.search_inputs.pending_blur_commit_inputs = true;
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::DiffViewCleared, cx);
        let Some(tab) = self.active_tab() else {
            return;
        };
        let wip_currently_selected = {
            let tab_ref = tab.read(cx);
            tab_ref.selected_commit().is_none()
                && tab_ref.comparison_target().is_none()
                && !tab_ref.changes().is_empty()
        };
        if wip_currently_selected {
            tab.update(cx, |tab, cx| {
                tab.select_commit_single(oid);
                tab.compare_commit_with_working_tree(oid);
                cx.notify();
            });
            let target = Comparison::WorkingTree { oid };
            if let Some((index, _, _)) = self.commit_row_position(oid, cx) {
                self.reveal_commit_lane(index, cx);
            }
            self.sync_commit_file_tree(cx);
            self.load_comparison_files(tab.clone(), target, cx);
            self.load_comparison_diff(tab, cx);
            if let Some(repo) = self.active_repo_info(cx) {
                self.emit_plugin_event(
                    crate::plugin::WorkbenchEvent::DiffTargetChanged {
                        origin: repo.origin,
                        worktree_path: repo.worktree_path,
                        target: crate::plugin::ActiveDiffTarget::Commit {
                            oid: githunk_core::oid_hex(&oid),
                        },
                    },
                    cx,
                );
            }
            cx.notify();
            return;
        }
        let pair = tab.update(cx, |tab, cx| {
            let pair = tab.toggle_commit_selection(oid);
            cx.notify();
            pair
        });
        self.sync_commit_file_tree(cx);
        if let Some(pair) = pair {
            if let Some((index, _, _)) = self.commit_row_position(oid, cx) {
                self.reveal_commit_lane(index, cx);
            }
            self.load_comparison_files(tab.clone(), pair.into(), cx);
            self.load_comparison_diff(tab, cx);
            if let Some(repo) = self.active_repo_info(cx) {
                self.emit_plugin_event(
                    crate::plugin::WorkbenchEvent::DiffTargetChanged {
                        origin: repo.origin,
                        worktree_path: repo.worktree_path,
                        target: crate::plugin::ActiveDiffTarget::CommitRange {
                            base_oid: githunk_core::oid_hex(&pair.base),
                            target_oid: githunk_core::oid_hex(&pair.target),
                            branch_name: None,
                        },
                    },
                    cx,
                );
            }
        } else if let Some(oid) = tab.read(cx).selected_commit() {
            if let Some((index, _, _)) = self.commit_row_position(oid, cx) {
                self.reveal_commit_lane(index, cx);
            }
            self.load_commit_files(tab, oid, cx);
        }
        cx.notify();
    }

    pub fn swap_comparison(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let pair = tab.update(cx, |tab, cx| {
            tab.swap_comparison();
            cx.notify();
            tab.comparison_pair()
        });
        self.sync_commit_file_tree(cx);
        if let Some(target) = pair.map(Comparison::from) {
            self.load_comparison_files(tab.clone(), target, cx);
            self.load_comparison_diff(tab, cx);
        }
        cx.notify();
    }

    pub fn scroll_commit_graph_to_top(&mut self, tab: &Entity<RepoTab>) {
        if self.active_tab().is_some_and(|active| active == *tab) {
            self.graph_ui.pending_reveal = None;
            self.search_inputs.pending_commit_search_reveal = None;
            self.search_inputs.commit_search_reveal_generation = self
                .search_inputs
                .commit_search_reveal_generation
                .wrapping_add(1);
            self.graph_ui
                .commit_graph_scroll
                .set_offset(point(px(0.0), px(0.0)));
            self.graph_ui
                .commit_graph_horizontal_scroll
                .set_offset(point(px(0.0), px(0.0)));
            self.graph_ui.commit_graph_offset_y = 0.0;
        }
    }

    /// Double-clicking the commit graph header scrolls back to the top (and
    /// resets the graph lanes back to the leftmost edge); when already at the
    /// top-left, a second double-click jumps to the current checked-out branch
    /// (`HEAD`) commit.
    pub fn handle_commit_graph_header_double_click(&mut self, cx: &mut Context<Self>) {
        let current_offset_y =
            f32::from((-self.graph_ui.commit_graph_scroll.offset().y).max(px(0.0)));
        let current_offset_x =
            f32::from((-self.graph_ui.commit_graph_horizontal_scroll.offset().x).max(px(0.0)));
        if current_offset_y > 0.5 || current_offset_x > 0.5 {
            self.graph_ui.pending_reveal = None;
            self.search_inputs.pending_commit_search_reveal = None;
            self.search_inputs.commit_search_reveal_generation = self
                .search_inputs
                .commit_search_reveal_generation
                .wrapping_add(1);
            self.graph_ui
                .commit_graph_scroll
                .set_offset(point(px(0.0), px(0.0)));
            self.graph_ui
                .commit_graph_horizontal_scroll
                .set_offset(point(px(0.0), px(0.0)));
            self.graph_ui.commit_graph_offset_y = 0.0;
            cx.notify();
            return;
        }
        let head_target = self.active_tab().and_then(|tab| {
            let tab_ref = tab.read(cx);
            tab_ref.snapshot.as_ref().and_then(|s| s.head).map(|oid| {
                (
                    tab.clone(),
                    tab_ref.id,
                    oid,
                    tab_ref.commit_index_by_oid(oid).is_none()
                        && !tab_ref.history_loading()
                        && tab_ref.history_is_truncated(),
                )
            })
        });
        if let Some((tab, tab_id, oid, need_full)) = head_target
            && !self.center_commit_row(oid, cx)
            && need_full
        {
            self.graph_ui.pending_reveal = Some((tab_id, oid));
            if tab.update(cx, |tab, _| tab.request_full_history()) {
                self.load_history(tab, cx);
            }
        }
    }

    pub fn update_visibility(
        &mut self,
        tab: &Entity<RepoTab>,
        cx: &mut Context<Self>,
        mutate: impl FnOnce(&mut RepoTab) -> bool,
    ) -> bool {
        let (changed, summary) = tab.update(cx, |tab, cx| {
            if !mutate(tab) {
                return (false, String::new());
            }
            tab.error = None;
            let vis = tab.history_visibility();
            let summary = if vis.is_empty() {
                "clear".to_string()
            } else {
                format!("solo={}, hide={}", vis.solo.len(), vis.hidden.len())
            };
            cx.notify();
            (true, summary)
        });
        if changed {
            app_log::info("history", "visibility", summary);
            self.load_history(tab.clone(), cx);
        }
        changed
    }

    /// Toggles narrowing the graph to a branch or remote host.
    pub fn toggle_solo(
        &mut self,
        tab: &Entity<RepoTab>,
        target: VisibilityTarget,
        cx: &mut Context<Self>,
    ) {
        if self.update_visibility(tab, cx, move |tab| tab.toggle_solo(target))
            && !tab.read(cx).history_visibility().solo.is_empty()
        {
            self.scroll_commit_graph_to_top(tab);
        }
    }

    /// Adds multiple solo targets together (for example, a branch and its linked remote).
    pub fn add_solo_targets(
        &mut self,
        tab: &Entity<RepoTab>,
        targets: Vec<VisibilityTarget>,
        cx: &mut Context<Self>,
    ) {
        if self.update_visibility(tab, cx, move |tab| tab.add_solo_targets(targets))
            && !tab.read(cx).history_visibility().solo.is_empty()
        {
            self.scroll_commit_graph_to_top(tab);
        }
    }

    /// Toggles excluding a branch or remote host from the graph.
    pub fn toggle_hide(
        &mut self,
        tab: &Entity<RepoTab>,
        target: VisibilityTarget,
        cx: &mut Context<Self>,
    ) {
        self.update_visibility(tab, cx, move |tab| tab.toggle_hide(target));
    }

    /// Restores the whole repository graph without Solo or Hide filters.
    pub fn clear_history_visibility(&mut self, tab: &Entity<RepoTab>, cx: &mut Context<Self>) {
        self.update_visibility(tab, cx, RepoTab::clear_history_visibility);
    }
}
