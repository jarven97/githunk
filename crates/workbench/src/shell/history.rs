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
        self.review.active_popover = None;
        self.review.pending_jump_popover = None;
        ui::clear_diff_viewer_caches();
        ui::clear_conflict_editor_caches();
        ui::clear_image_viewer_cache();
        self.clear_file_preview_editor();
        self.clear_conflict_editor_state();
        self.file_tree_diff.diff_states.clear();
        self.file_tree_diff.comparison_diff_states.clear();
        self.file_tree_diff.comparison_diffs.clear();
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

    pub fn select_commit(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        // Any selection made from the graph replaces a sidebar jump that was
        // still waiting for its row to be loaded.
        self.graph_ui.pending_reveal = None;
        self.review.active_popover = None;
        self.review.pending_jump_popover = None;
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
                            oid: githunk_git_types::oid_hex(&oid),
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

    fn reveal_sidebar_commit_inner(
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
        if let Some((tab_id, _, _)) = self.graph_ui.pending_review_restore.as_ref() {
            let ready = self.active_tab().is_some_and(|tab| {
                let tab = tab.read(cx);
                tab.id == *tab_id && tab.history().is_some()
            });
            if ready
                && let Some((_, record, first_path)) = self.graph_ui.pending_review_restore.take()
            {
                self.restore_review_record(&record, first_path, cx);
            }
        }
    }

    pub fn select_working_tree(&mut self, cx: &mut Context<Self>) {
        self.review.active_popover = None;
        self.review.pending_jump_popover = None;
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
            Some(Comparison::Worktree { oid }) => {
                self.select_commit(oid, cx);
            }
            _ => {
                if let Some(oid) = selected {
                    tab.update(cx, |tab, cx| {
                        tab.select_commit_single(oid);
                        tab.compare_commit_with_worktree(oid);
                        cx.notify();
                    });
                    let target = Comparison::Worktree { oid };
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
        self.review.active_popover = None;
        self.review.pending_jump_popover = None;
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
                tab.compare_commit_with_worktree(oid);
                cx.notify();
            });
            let target = Comparison::Worktree { oid };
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
                            oid: githunk_git_types::oid_hex(&oid),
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
                            base_oid: githunk_git_types::oid_hex(&pair.base),
                            target_oid: githunk_git_types::oid_hex(&pair.target),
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

    /// Starts loading the commit history of a tab.
    ///
    /// Returns whether a load was started. `false` means the tab already has
    /// its history, in which case the caller can start the working-tree scan
    /// immediately instead of waiting for [`Self::after_history_first_page`].
    pub fn load_history(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) -> bool {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return false;
        };
        let top_row = self.commit_graph_top_row();
        let Some((
            id,
            context,
            head,
            merge_head,
            generation,
            worktree,
            history_generation,
            visibility,
            target_limit,
            has_wip,
            use_fast_first_page,
            pinned_colors,
        )) = tab.update(cx, |tab, _| {
            if tab.is_history_window_shrinkable(top_row) {
                tab.reset_history_target_for_refresh();
            }
            let snapshot = tab.snapshot.as_ref()?;
            let context = snapshot.context.clone();
            let head = snapshot.head;
            let (wip_count, wip_merge_head) = tab.graph_wip_display();
            let merge_head = wip_merge_head.or(snapshot.merge_head);
            let has_existing_history = tab.history().is_some();
            let visibility_changed = tab.is_visibility_change_pending();
            let use_fast_first_page = !has_existing_history || visibility_changed;
            let history_generation = tab.begin_history_load()?;
            let visibility = tab.effective_history_visibility();
            let target_limit = tab.history_target_limit();
            let base_colors = tab.base_commit_colors();
            let pinned_colors =
                (!visibility.is_empty() && !base_colors.is_empty()).then_some(base_colors);
            Some((
                tab.id,
                context,
                head,
                merge_head,
                tab.generation,
                tab.active_worktree.clone(),
                history_generation,
                visibility,
                target_limit,
                wip_count > 0 || merge_head.is_some(),
                use_fast_first_page,
                pinned_colors,
            ))
        })
        else {
            return false;
        };
        let cancel = self.tab_cancel_token(id);
        let app = cx.entity();
        let page_pinned_colors = pinned_colors.clone();
        let history_path = context.work_dir.clone();
        let filter_desc = if visibility.is_empty() {
            "all".to_string()
        } else {
            format!(
                "solo={}, hide={}",
                visibility.solo.len(),
                visibility.hidden.len()
            )
        };
        cx.spawn(async move |_, cx| {
            // Skip the truncated 200-commit first page only when refreshing the
            // same already-visible graph; when switching Solo/Hide visibility
            // filters, always paint the fast first page immediately so the view
            // responds without stalling on a full repository walk.
            if use_fast_first_page {
                let page_started = Instant::now();
                // First paint: a small page using git's default order. `--topo-order`
                // must walk the entire graph before emitting even one commit, which
                // dominates open time on large repositories.
                let page_cancel = cancel.clone();
                if page_cancel.is_cancelled() {
                    return;
                }
                let first_page_limit = target_limit
                    .map_or(githunk_git_types::HISTORY_FIRST_PAGE_SIZE, |limit| {
                        limit.min(githunk_git_types::HISTORY_FIRST_PAGE_SIZE)
                    });
                let history_res = match head {
                    Some(head) => {
                        bundle
                            .read
                            .load_history_first_page_fast(
                                context.clone(),
                                head,
                                first_page_limit,
                                visibility.clone(),
                            )
                            .await
                    }
                    None => {
                        bundle
                            .read
                            .load_history_page_with_visibility(
                                context.clone(),
                                first_page_limit,
                                visibility.clone(),
                            )
                            .await
                    }
                };
                if page_cancel.is_cancelled() {
                    return;
                }
                let page = match history_res {
                    Ok(history) => {
                        let res = cx
                            .background_executor()
                            .spawn(async move {
                                let layout_started = Instant::now();
                                let layout = layout_history_graph_with_colors(
                                    &history,
                                    history.is_complete(),
                                    has_wip,
                                    merge_head,
                                    page_pinned_colors.as_deref(),
                                );
                                let layout_ms = layout_started.elapsed().as_millis();
                                let authors =
                                    Arc::new(state::repo_tab::compute_commit_authors(&history));
                                let commit_index =
                                    state::repo_tab::CompactOidIndex::build(&history.commits);
                                (history, layout, authors, commit_index, layout_ms)
                            })
                            .await;
                        if page_cancel.is_cancelled() {
                            return;
                        }
                        Ok(res)
                    }
                    Err(githunk_backend::BackendError::Cancelled) => return,
                    Err(err) => Err(err),
                };
                // When the first page used the local-only fast path, always let
                // the background full walk run so remote-only commits appear.
                let used_fast_local_first_page =
                    head.is_some() && visibility.solo.is_empty() && visibility.hidden.is_empty();
                let page_is_complete = !used_fast_local_first_page
                    && matches!(
                        &page,
                        Ok((history, _, _, _, _)) if history.is_complete()
                    );
                let applied = app.update(cx, |app, cx| {
                    if page_cancel.is_cancelled() {
                        return false;
                    }
                    // The graph's first page has arrived (or failed) and `git log`
                    // is no longer reading the disk, so the working-tree scan can
                    // start without slowing it down. The sidebar's change list
                    // fills in behind the graph that is already on screen.
                    app.after_history_first_page(id, cx);
                    let Some(current) = app.repository_tab(id, cx) else {
                        return false;
                    };
                    let applied = current.update(cx, |tab, cx| {
                        if tab.generation != generation
                            || tab.active_worktree != worktree
                            || !tab.accepts_history_result(history_generation)
                        {
                            return false;
                        }
                        match page {
                            Ok((history, layout, authors, commit_index, layout_ms))
                                if page_is_complete =>
                            {
                                app_log::timed(
                                    "history",
                                    "history-first-page",
                                    format!(
                                        "{} (complete=true, commits={}, lanes={}, queue={}ms, walk={}ms, layout={}ms, filter={})",
                                        history_path.display(),
                                        history.commits.len(),
                                        layout.lane_count,
                                        history.timings.queue_ms,
                                        history.timings.walk_ms,
                                        layout_ms,
                                        filter_desc
                                    ),
                                    page_started,
                                );
                                tab.apply_history_with_authors(
                                    history,
                                    layout,
                                    authors,
                                    commit_index,
                                    None,
                                );
                                let (current_wip_count, current_merge_head) =
                                    tab.graph_wip_display();
                                let current_has_wip =
                                    current_wip_count > 0 || current_merge_head.is_some();
                                if current_has_wip != has_wip || current_merge_head != merge_head {
                                    tab.sync_or_defer_graph_layout_wip_reservation_with_hold((
                                        usize::from(has_wip),
                                        merge_head,
                                    ));
                                }
                            }
                            Ok((history, layout, authors, commit_index, layout_ms)) => {
                                app_log::timed(
                                    "history",
                                    "history-first-page",
                                    format!(
                                        "{} (complete=false, commits={}, lanes={}, queue={}ms, walk={}ms, layout={}ms, filter={})",
                                        history_path.display(),
                                        history.commits.len(),
                                        layout.lane_count,
                                        history.timings.queue_ms,
                                        history.timings.walk_ms,
                                        layout_ms,
                                        filter_desc
                                    ),
                                    page_started,
                                );
                                tab.apply_history_page_with_authors(
                                    history,
                                    layout,
                                    authors,
                                    commit_index,
                                );
                                let (current_wip_count, current_merge_head) =
                                    tab.graph_wip_display();
                                let current_has_wip =
                                    current_wip_count > 0 || current_merge_head.is_some();
                                if current_has_wip != has_wip || current_merge_head != merge_head {
                                    tab.sync_or_defer_graph_layout_wip_reservation_with_hold((
                                        usize::from(has_wip),
                                        merge_head,
                                    ));
                                }
                            }
                            Err(error) => {
                                app_log::timed_level(
                                    app_log::AppLogLevel::Error,
                                    "history",
                                    "history-first-page",
                                    format!("{}: {error}", history_path.display()),
                                    page_started,
                                );
                                tab.finish_history_load();
                                tab.error = Some(error.to_string());
                            }
                        }
                        cx.notify();
                        true
                    });
                    if applied {
                        app.after_history_applied(current, None, cx);
                    }
                    applied
                });
                if !applied || page_is_complete {
                    return;
                }
            }

            let full_started = Instant::now();
            // Then load the complete history in the background. The session
            // stays open until this result arrives, so stale results from a
            // switched tab are still rejected. Both loads share the same
            // ordering, so the full history keeps the visible page as its
            // prefix and the graph does not re-lay out underneath the user.
            if cancel.is_cancelled() {
                return;
            }
            let history_res = match (head, target_limit) {
                (Some(head), Some(limit)) => {
                    bundle
                        .read
                        .load_history_page_at_head(context, head, limit, visibility)
                        .await
                }
                (None, Some(limit)) => {
                    bundle
                        .read
                        .load_history_page_with_visibility(context, limit, visibility)
                        .await
                }
                (Some(head), None) => {
                    bundle
                        .read
                        .load_history_at_head_with_visibility(context, head, visibility)
                        .await
                }
                (None, None) => {
                    bundle
                        .read
                        .load_history_with_visibility(context, visibility)
                        .await
                }
            };
            if cancel.is_cancelled() {
                return;
            }
            let result = match history_res {
                Ok(history) => {
                    let res = cx
                        .background_executor()
                        .spawn(async move {
                            let layout_started = Instant::now();
                            let layout = layout_history_graph_with_colors(
                                &history,
                                history.is_complete(),
                                has_wip,
                                merge_head,
                                pinned_colors.as_deref(),
                            );
                            let layout_ms = layout_started.elapsed().as_millis();
                            let authors =
                                Arc::new(state::repo_tab::compute_commit_authors(&history));
                            let commit_index =
                                state::repo_tab::CompactOidIndex::build(&history.commits);
                            (history, layout, authors, commit_index, layout_ms)
                        })
                        .await;
                    if cancel.is_cancelled() {
                        return;
                    }
                    Ok(res)
                }
                Err(githunk_backend::BackendError::Cancelled) => return,
                Err(err) => Err(err),
            };
            app.update(cx, |app, cx| {
                if cancel.is_cancelled() {
                    return;
                }
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut prev_search_match = None;
                let applied = current.update(cx, |tab, cx| {
                    if tab.generation != generation
                        || tab.active_worktree != worktree
                        || !tab.accepts_history_result(history_generation)
                    {
                        return false;
                    }
                    prev_search_match = tab.commit_search_match_oid();
                    match result {
                        Ok((history, layout, authors, commit_index, layout_ms)) => {
                            let label = if history.truncated {
                                "history-window"
                            } else {
                                "history-full"
                            };
                            app_log::timed(
                                "history",
                                label,
                                format!(
                                    "{} (commits={}, truncated={}, lanes={}, queue={}ms, walk={}ms, layout={}ms, filter={})",
                                    history_path.display(),
                                    history.commits.len(),
                                    history.truncated,
                                    layout.lane_count,
                                    history.timings.queue_ms,
                                    history.timings.walk_ms,
                                    layout_ms,
                                    filter_desc
                                ),
                                full_started,
                            );
                            tab.apply_history_with_authors(
                                history,
                                layout,
                                authors,
                                commit_index,
                                target_limit,
                            );
                            let (current_wip_count, current_merge_head) = tab.graph_wip_display();
                            let current_has_wip =
                                current_wip_count > 0 || current_merge_head.is_some();
                            if current_has_wip != has_wip || current_merge_head != merge_head {
                                tab.sync_or_defer_graph_layout_wip_reservation_with_hold((
                                    usize::from(has_wip),
                                    merge_head,
                                ));
                            }
                        }
                        Err(error) => {
                            let label = if target_limit.is_some() {
                                "history-window"
                            } else {
                                "history-full"
                            };
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "history",
                                label,
                                format!("{}: {error}", history_path.display()),
                                full_started,
                            );
                            tab.finish_history_load();
                            tab.error = Some(error.to_string());
                        }
                    }
                    cx.notify();
                    true
                });
                if applied {
                    app.after_history_applied(current, prev_search_match, cx);
                }
            });
        })
        .detach();
        true
    }

    /// Runs deferred WIP lane reservation relayout on a background thread for
    /// huge histories (>2k commits) so toggling dirty/clean state never stalls
    /// the UI thread.
    pub fn dispatch_wip_relayout_if_needed(
        &mut self,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) {
        let Some((id, worktree, history, reserve_wip_lane, merge_head, pinned_colors)) = tab
            .update(cx, |tab, _| {
                let (history, reserve_wip_lane, merge_head, pinned_colors) =
                    tab.take_pending_wip_relayout()?;
                Some((
                    tab.id,
                    tab.active_worktree.clone(),
                    history,
                    reserve_wip_lane,
                    merge_head,
                    pinned_colors,
                ))
            })
        else {
            return;
        };
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let history_for_task = Arc::clone(&history);
            let layout = cx
                .background_executor()
                .spawn(async move {
                    layout_history_graph_with_colors(
                        &history_for_task,
                        history_for_task.is_complete(),
                        reserve_wip_lane,
                        merge_head,
                        pinned_colors.as_deref(),
                    )
                })
                .await;
            app.update(cx, |app, cx| {
                if let Some(current) = app.repository_tab(id, cx) {
                    current.update(cx, |tab, cx| {
                        if tab.active_worktree == worktree
                            && tab.apply_async_graph_layout(&history, layout)
                        {
                            cx.notify();
                        }
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reload whatever the detail pane shows once a history result has been
    /// applied, so the diff or file list matches the refreshed commits.
    pub fn after_history_applied(
        &mut self,
        current: Entity<RepoTab>,
        prev_search_match: Option<[u8; 20]>,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_wip_relayout_if_needed(current.clone(), cx);
        // Re-run active commit search asynchronously for huge histories.
        let deferred_search = {
            let tab_ref = current.read(cx);
            let q = tab_ref.commit_search_query();
            let huge = tab_ref.history().is_some_and(|h| h.commits.len() > 5_000);
            (!cfg!(any(test, feature = "test-support")) && huge && !q.trim().is_empty())
                .then(|| q.to_owned())
        };
        if let Some(query) = deferred_search {
            self.set_commit_search_query(query, cx);
        } else if prev_search_match.is_none()
            && let Some(oid) = current.read(cx).commit_search_match_oid()
        {
            self.activate_commit_search_match(current.clone(), Some(oid), cx);
        }
        // A commit picked in the sidebar may only have become addressable now
        // that the page (or the full history) holding it has arrived.
        self.apply_pending_reveal(cx);
        let (center_view, comparison_target, selected_commit, preview_to_reload) = {
            let tab = current.read(cx);
            let preview_to_reload = (tab.center_view() == CenterView::FilePreview
                && tab.file_preview().is_none())
            .then(|| tab.file_preview_path().map(Path::to_path_buf))
            .flatten();
            (
                tab.center_view(),
                tab.comparison_target(),
                tab.selected_commit(),
                preview_to_reload,
            )
        };
        if center_view == CenterView::Diff {
            self.load_active_diff(current.clone(), cx);
        } else if let Some(path) = preview_to_reload
            && self.active_tab().is_some_and(|active| active == current)
        {
            self.open_repo_file(path, cx);
        }
        if let Some(target) = comparison_target {
            self.load_comparison_files(current.clone(), target, cx);
            self.sync_commit_file_tree(cx);
            if center_view != CenterView::Diff {
                self.load_comparison_diff(current, cx);
            }
        } else if let Some(oid) = selected_commit {
            self.load_commit_files(current, oid, cx);
        }
        cx.notify();
    }

    pub fn is_commit_graph_near_bottom(&self, tab: &RepoTab, offset_y: f32) -> bool {
        let Some(history) = tab.history() else {
            return false;
        };
        if !history.truncated {
            return false;
        }
        let total_rows = history.commits.len() + ui::commit_row_offset_for_tab(tab);
        if total_rows == 0 {
            return false;
        }
        let row_height = self.graph_ui.commit_graph_row_height.max(1.0);
        let viewport_height = f32::from(self.graph_ui.commit_graph_scroll.bounds().size.height);
        let prefetch_rows = 120.0_f32.min((total_rows as f32 * 0.25).max(1.0));
        let trigger_y = (total_rows as f32 - prefetch_rows).max(0.0) * row_height;
        offset_y + viewport_height >= trigger_y
    }

    pub fn on_commit_graph_scrolled(&mut self, offset_y: f32, cx: &mut Context<Self>) {
        self.graph_ui.commit_graph_offset_y = offset_y;
        self.maybe_expand_history_for_scroll(cx);
    }

    pub fn maybe_expand_history_for_scroll(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let should_expand = {
            let tab_ref = tab.read(cx);
            !tab_ref.history_loading()
                && tab_ref.history_is_truncated()
                && self.is_commit_graph_near_bottom(tab_ref, self.graph_ui.commit_graph_offset_y)
        };
        if should_expand && tab.update(cx, |tab, _| tab.request_more_history()) {
            self.load_history(tab, cx);
            return true;
        }
        false
    }

    fn commit_graph_top_row(&self) -> usize {
        (self.graph_ui.commit_graph_offset_y.max(0.0)
            / self.graph_ui.commit_graph_row_height.max(1.0)) as usize
    }

    pub fn maybe_shrink_history_window(
        &mut self,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) -> bool {
        let top_row = self.commit_graph_top_row();
        if tab.read(cx).is_history_window_shrinkable(top_row)
            && tab.update(cx, |tab, _| tab.request_shrink_to_initial_window())
        {
            return self.load_history(tab, cx);
        }
        false
    }

    fn escalate_truncated_history_for_search(
        &mut self,
        tab: &Entity<RepoTab>,
        query: &str,
        cx: &mut Context<Self>,
    ) {
        if query.trim().is_empty() {
            return;
        }
        let tab_ref = tab.read(cx);
        if tab_ref.commit_search_matches_specific_oid_in_window(query) {
            return;
        }
        if tab_ref.history_is_truncated() && tab.update(cx, |tab, _| tab.request_full_history()) {
            self.load_history(tab.clone(), cx);
        }
    }

    pub fn sync_commit_search_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scope, query) = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                (
                    Some((tab.id, tab.active_worktree.clone())),
                    tab.commit_search_query().to_string(),
                )
            })
            .unwrap_or_default();
        let scope_changed = self.search_inputs.commit_search_input_scope != scope;
        let external_query_changed = self.search_inputs.commit_search_last_synced_query != query;
        if scope_changed || external_query_changed {
            if scope_changed {
                self.search_inputs.commit_search_debounce_gen = self
                    .search_inputs
                    .commit_search_debounce_gen
                    .wrapping_add(1);
            }
            self.search_inputs.commit_search_input_scope = scope;
            self.search_inputs.commit_search_last_synced_query = query.clone();
            if self
                .search_inputs
                .commit_search_input
                .read(cx)
                .value()
                .as_ref()
                != query.as_str()
            {
                self.search_inputs
                    .commit_search_input
                    .update(cx, |input, cx| {
                        input.set_value(query, window, cx);
                    });
            }
        }
    }

    pub fn set_commit_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        const COMMIT_SEARCH_DEBOUNCE_MS: u64 = 250;
        const COMMIT_SEARCH_ASYNC_THRESHOLD: usize = 1_000;
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (scope, history, options) = {
            let tab = tab.read(cx);
            (
                (tab.id, tab.active_worktree.clone()),
                tab.history().cloned(),
                tab.commit_search_options(),
            )
        };
        if self.search_inputs.commit_search_input_scope.as_ref() != Some(&scope) {
            self.search_inputs.commit_search_input_scope = Some(scope.clone());
        }
        self.search_inputs.commit_search_debounce_gen = self
            .search_inputs
            .commit_search_debounce_gen
            .wrapping_add(1);
        let debounce_gen = self.search_inputs.commit_search_debounce_gen;
        if cfg!(any(test, feature = "test-support")) || query.trim().is_empty() {
            self.search_inputs.commit_search_last_synced_query = query.clone();
            let oid = tab.update(cx, |tab, _| tab.set_commit_search_query(query.clone()));
            self.activate_commit_search_match(tab.clone(), oid, cx);
            if query.trim().is_empty() {
                self.maybe_shrink_history_window(tab, cx);
            } else {
                self.escalate_truncated_history_for_search(&tab, &query, cx);
            }
            return;
        }
        let use_async = history
            .as_ref()
            .is_some_and(|history| history.commits.len() > COMMIT_SEARCH_ASYNC_THRESHOLD);
        let slot = self.git_slots.commit_search.clone();
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(COMMIT_SEARCH_DEBOUNCE_MS))
                .await;
            let still_current = app
                .update(cx, |app, _| {
                    app.search_inputs.commit_search_debounce_gen == debounce_gen
                        && app.search_inputs.commit_search_input_scope.as_ref() == Some(&scope)
                })
                .unwrap_or(false);
            if !still_current {
                return;
            }
            if use_async && let Some(history) = history {
                let query_for_task = query.clone();
                let slot_gen = slot.next();
                let matches = cx
                    .background_executor()
                    .spawn(async move {
                        githunk_git_types::matching_commit_indexes_with_options(
                            &history,
                            &query_for_task,
                            options,
                        )
                    })
                    .await;
                if !slot.is_current(slot_gen) {
                    return;
                }
                app.update(cx, |app, cx| {
                    if app.search_inputs.commit_search_debounce_gen != debounce_gen
                        || app.search_inputs.commit_search_input_scope.as_ref() != Some(&scope)
                    {
                        return;
                    }
                    let Some(active) = app.active_tab() else {
                        return;
                    };
                    let active_scope = {
                        let tab = active.read(cx);
                        (tab.id, tab.active_worktree.clone())
                    };
                    if active_scope != scope {
                        return;
                    }
                    app.search_inputs.commit_search_last_synced_query = query.clone();
                    let oid = active.update(cx, |tab, _| {
                        tab.apply_commit_search_matches(query.clone(), matches)
                    });
                    app.activate_commit_search_match(active.clone(), oid, cx);
                    app.escalate_truncated_history_for_search(&active, &query, cx);
                })
                .ok();
            } else {
                app.update(cx, |app, cx| {
                    if app.search_inputs.commit_search_debounce_gen != debounce_gen
                        || app.search_inputs.commit_search_input_scope.as_ref() != Some(&scope)
                    {
                        return;
                    }
                    let Some(active) = app.active_tab() else {
                        return;
                    };
                    let active_scope = {
                        let tab = active.read(cx);
                        (tab.id, tab.active_worktree.clone())
                    };
                    if active_scope != scope {
                        return;
                    }
                    app.search_inputs.commit_search_last_synced_query = query.clone();
                    let oid =
                        active.update(cx, |tab, _| tab.set_commit_search_query(query.clone()));
                    app.activate_commit_search_match(active.clone(), oid, cx);
                    app.escalate_truncated_history_for_search(&active, &query, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn set_commit_search_options(
        &mut self,
        options: githunk_git_types::SearchOptions,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if tab.read(cx).commit_search_options() == options {
            return;
        }
        let oid = tab.update(cx, |tab, _| tab.set_commit_search_options(options));
        self.activate_commit_search_match(tab, oid, cx);
        cx.notify();
    }

    pub fn step_commit_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let input_query = self
            .search_inputs
            .commit_search_input
            .read(cx)
            .value()
            .to_string();
        if tab.read(cx).commit_search_query() != input_query.as_str() {
            self.search_inputs.commit_search_debounce_gen = self
                .search_inputs
                .commit_search_debounce_gen
                .wrapping_add(1);
            self.search_inputs.commit_search_last_synced_query = input_query.clone();
            let oid = tab.update(cx, |tab, _| {
                tab.set_commit_search_query(input_query.clone())
            });
            self.activate_commit_search_match(tab.clone(), oid, cx);
            self.escalate_truncated_history_for_search(&tab, &input_query, cx);
            return;
        }
        let oid = tab.update(cx, |tab, _| tab.step_commit_search(forward));
        self.activate_commit_search_match(tab, oid, cx);
    }

    pub fn activate_commit_search_match(
        &mut self,
        tab: Entity<RepoTab>,
        oid: Option<[u8; 20]>,
        cx: &mut Context<Self>,
    ) {
        if let Some(oid) = oid {
            self.load_commit_files(tab.clone(), oid, cx);
            self.sync_commit_file_tree(cx);
            self.queue_commit_search_reveal(tab, oid, cx);
        }
        cx.notify();
    }

    pub fn queue_commit_search_reveal(
        &mut self,
        tab: Entity<RepoTab>,
        oid: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        let scope = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone())
        };
        self.search_inputs.commit_search_reveal_generation += 1;
        let generation = self.search_inputs.commit_search_reveal_generation;
        let app = cx.weak_entity();
        cx.defer(move |cx| {
            app.update(cx, |app, cx| {
                let current_scope = app.active_tab().map(|tab| {
                    let tab = tab.read(cx);
                    (tab.id, tab.active_worktree.clone())
                });
                if app.search_inputs.commit_search_reveal_generation != generation
                    || current_scope.as_ref() != Some(&scope)
                {
                    return;
                }
                app.reveal_commit_search_match(oid, cx);
            })
            .ok();
        });
    }

    pub fn reveal_commit_search_match(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        self.center_commit_row(oid, cx);
    }

    pub fn focus_and_select_all_input(
        input: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_text = !input.read(cx).value().is_empty();
        input.update(cx, |input, cx| input.focus(window, cx));
        if has_text {
            let input_for_select = input.clone();
            cx.defer_in(window, move |_, window, cx| {
                input_for_select.update(cx, |input, cx| input.focus(window, cx));
                window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx);
            });
        }
    }

    pub fn is_left_sidebar_search_context(&self, window: &Window, cx: &App) -> bool {
        let sidebar_visible = self
            .active_tab()
            .is_some_and(|tab| !tab.read(cx).is_sidebar_collapsed());
        if !sidebar_visible {
            return false;
        }
        self.search_inputs.pointer_in_left_sidebar
            || self
                .search_inputs
                .sidebar_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .search_inputs
                .repo_files_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    pub fn focus_left_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = if self.active_sidebar_panel == settings::SidebarPanel::FileTree {
            self.search_inputs.repo_files_search_input.clone()
        } else {
            self.search_inputs.sidebar_search_input.clone()
        };
        Self::focus_and_select_all_input(input, window, cx);
        cx.notify();
    }

    pub fn focus_branch_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let was_collapsed = tab.read(cx).is_sidebar_collapsed();
        if self.active_sidebar_panel != settings::SidebarPanel::Local || was_collapsed {
            self.active_sidebar_panel = settings::SidebarPanel::Local;
            self.settings_form.settings.dock.sidebar_panel = settings::SidebarPanel::Local;
            self.settings_form.settings.dock.left_collapsed = false;
            self.save_settings();
            tab.update(cx, |tab, cx| {
                tab.set_sidebar_collapsed(false);
                cx.notify();
            });
            let width = self.sidebar_expanded_width;
            self.workspace_dock
                .set_sidebar_width(false, width, window, cx);
        }
        self.sync_sidebar_search_input(window, cx);
        let input = self.search_inputs.sidebar_search_input.clone();
        cx.notify();
        cx.defer_in(window, move |_, window, cx| {
            let has_text = !input.read(cx).value().is_empty();
            input.update(cx, |input, cx| input.focus(window, cx));
            if has_text {
                window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx);
            }
        });
    }

    pub fn focus_commit_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab().is_none() {
            return;
        }
        if self
            .active_tab()
            .is_some_and(|tab| tab.read(cx).center_view() == CenterView::Diff)
        {
            self.show_graph(cx);
        }
        self.search_inputs.commit_search_open = true;
        cx.notify();
        let input = self.search_inputs.commit_search_input.clone();
        let has_text = !input.read(cx).value().is_empty();
        cx.defer_in(window, move |_, window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
            if has_text {
                window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx);
            }
        });
    }

    pub fn clear_commit_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_inputs.commit_search_open = false;
        self.search_inputs
            .commit_search_input
            .update(cx, |input, cx| {
                input.set_value(String::new(), window, cx);
            });
        self.set_commit_search_query(String::new(), cx);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn sidebar_search_placeholder_for_group(group: SidebarGroup) -> String {
        match group {
            SidebarGroup::Local | SidebarGroup::Remote => {
                t!("sidebar.search_placeholder_branches").to_string()
            }
            SidebarGroup::Tags => t!("sidebar.search_placeholder_tags").to_string(),
            SidebarGroup::Stashes => t!("sidebar.search_placeholder_stashes").to_string(),
            SidebarGroup::Worktrees => t!("sidebar.search_placeholder_worktrees").to_string(),
            SidebarGroup::Submodules => t!("sidebar.search_placeholder_submodules").to_string(),
        }
    }

    fn active_sidebar_group(&self) -> SidebarGroup {
        self.active_sidebar_panel
            .sidebar_group()
            .unwrap_or(SidebarGroup::Local)
    }

    pub fn sync_sidebar_search_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let group = self.active_sidebar_group();
        let (scope, query) = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                (
                    Some((tab.id, tab.active_worktree.clone(), group)),
                    tab.sidebar_search_query(group).to_string(),
                )
            })
            .unwrap_or_default();
        let scope_changed = self.search_inputs.sidebar_search_input_scope != scope;
        let external_query_changed = self.search_inputs.sidebar_search_last_synced_query != query;
        if scope_changed || external_query_changed {
            if scope_changed {
                self.search_inputs.sidebar_search_debounce_gen = self
                    .search_inputs
                    .sidebar_search_debounce_gen
                    .wrapping_add(1);
                let placeholder = Self::sidebar_search_placeholder_for_group(group);
                self.search_inputs
                    .sidebar_search_input
                    .update(cx, |input, cx| {
                        input.set_placeholder(placeholder, window, cx);
                    });
            }
            self.search_inputs.sidebar_search_input_scope = scope;
            self.search_inputs.sidebar_search_last_synced_query = query.clone();
            if self
                .search_inputs
                .sidebar_search_input
                .read(cx)
                .value()
                .as_ref()
                != query.as_str()
            {
                self.search_inputs
                    .sidebar_search_input
                    .update(cx, |input, cx| {
                        input.set_value(query, window, cx);
                    });
            }
        }
    }

    pub fn set_sidebar_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        const SIDEBAR_SEARCH_DEBOUNCE_MS: u64 = 250;
        let Some(tab) = self.active_tab() else {
            return;
        };
        let group = self.active_sidebar_group();
        let scope = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone(), group)
        };
        if self.search_inputs.sidebar_search_input_scope.as_ref() != Some(&scope) {
            self.search_inputs.sidebar_search_input_scope = Some(scope.clone());
        }
        self.search_inputs.sidebar_search_debounce_gen = self
            .search_inputs
            .sidebar_search_debounce_gen
            .wrapping_add(1);
        let debounce_gen = self.search_inputs.sidebar_search_debounce_gen;
        if cfg!(any(test, feature = "test-support")) || query.trim().is_empty() {
            self.search_inputs.sidebar_search_last_synced_query = query.clone();
            tab.update(cx, |tab, _| {
                if group == SidebarGroup::Local {
                    tab.set_sidebar_search_query(SidebarGroup::Remote, query.clone());
                }
                tab.set_sidebar_search_query(group, query);
            });
            cx.notify();
            return;
        }
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(SIDEBAR_SEARCH_DEBOUNCE_MS))
                .await;
            app.update(cx, |app, cx| {
                if app.search_inputs.sidebar_search_debounce_gen != debounce_gen
                    || app.search_inputs.sidebar_search_input_scope.as_ref() != Some(&scope)
                {
                    return;
                }
                let Some(active) = app.active_tab() else {
                    return;
                };
                let active_scope = {
                    let tab = active.read(cx);
                    (
                        tab.id,
                        tab.active_worktree.clone(),
                        app.active_sidebar_group(),
                    )
                };
                if active_scope != scope {
                    return;
                }
                app.search_inputs.sidebar_search_last_synced_query = query.clone();
                active.update(cx, |tab, _| {
                    if group == SidebarGroup::Local {
                        tab.set_sidebar_search_query(SidebarGroup::Remote, query.clone());
                    }
                    tab.set_sidebar_search_query(group, query);
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn clear_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_inputs
            .sidebar_search_input
            .update(cx, |input, cx| {
                input.set_value(String::new(), window, cx);
            });
        self.set_sidebar_search_query(String::new(), cx);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }
}
