use super::*;

impl AppShell {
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
            tab.configure_history_pagination(bundle.capabilities.history_page_step);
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
        let app = cx.weak_entity();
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
                    .map_or(githunk_core::HISTORY_FIRST_PAGE_SIZE, |limit| {
                        limit.min(githunk_core::HISTORY_FIRST_PAGE_SIZE)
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
                })
                .unwrap_or(false);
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
            let _ = app.update(cx, |app, cx| {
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
                app.enforce_warm_repository_budget(cx);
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
        let app = cx.weak_entity();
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
            let _ = app.update(cx, |app, cx| {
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
        // Re-run active commit search asynchronously for huge histories, or reveal
        // a match that only became available after an escalated full-history load.
        // Background refreshes (such as merging, committing, or watcher updates)
        // must preserve the user's current scroll position and selection even
        // when the commit search bar remains open.
        let (
            tab_id,
            worktree,
            query,
            deferred_search,
            history_complete,
            history_loading,
            match_oid,
        ) = {
            let tab_ref = current.read(cx);
            let q = tab_ref.commit_search_query().to_owned();
            let huge = tab_ref.history().is_some_and(|h| h.commits.len() > 5_000);
            let deferred =
                !cfg!(any(test, feature = "test-support")) && huge && !q.trim().is_empty();
            let history_complete = tab_ref.history().is_some_and(|h| h.is_complete());
            (
                tab_ref.id,
                tab_ref.active_worktree.clone(),
                q,
                deferred,
                history_complete,
                tab_ref.history_loading(),
                tab_ref.commit_search_match_oid(),
            )
        };
        let pending_matches_current = prev_search_match.is_none()
            && !query.trim().is_empty()
            && self
                .search_inputs
                .pending_commit_search_reveal
                .as_ref()
                .is_some_and(|(pending_tab, pending_wt, pending_q)| {
                    *pending_tab == tab_id && *pending_wt == worktree && *pending_q == query
                });
        if deferred_search {
            let should_reveal = pending_matches_current;
            if should_reveal {
                self.search_inputs.pending_commit_search_reveal = None;
            }
            self.refresh_commit_search_after_history_load(
                current.clone(),
                query,
                prev_search_match,
                should_reveal,
                cx,
            );
        } else if pending_matches_current {
            if let Some(oid) = match_oid {
                self.search_inputs.pending_commit_search_reveal = None;
                current.update(cx, |tab, cx| {
                    tab.select_commit(oid);
                    cx.notify();
                });
                self.activate_commit_search_match(current.clone(), Some(oid), cx);
            } else if !history_loading && history_complete {
                self.search_inputs.pending_commit_search_reveal = None;
            }
        }
        // A commit picked in the sidebar may only have become addressable now
        // that the page (or the full history) holding it has arrived.
        self.apply_pending_reveal(cx);
        let (
            center_view,
            active_diff_loaded,
            comparison_target,
            comparison_files_loaded,
            comparison_diff_loaded,
            selected_commit,
            commit_files_loaded,
            preview_to_reload,
        ) = {
            let tab = current.read(cx);
            let comparison_target = tab.comparison_target();
            let selected_commit = tab.selected_commit();
            let active_diff_loaded = match tab.active_diff_target() {
                Some(ActiveDiff::Comparison { .. }) => tab.comparison_diff().is_some(),
                Some(ActiveDiff::WorkingTree { .. } | ActiveDiff::Commit { .. }) => {
                    tab.diff().is_some()
                }
                None => true,
            };
            let comparison_files_loaded =
                comparison_target.is_some_and(|target| tab.comparison_files(target).is_some());
            let comparison_diff_loaded = tab.comparison_diff().is_some();
            let commit_files_loaded =
                selected_commit.is_some_and(|oid| tab.commit_files(oid).is_some());
            let preview_to_reload = (tab.center_view() == CenterView::FilePreview
                && tab.file_preview().is_none())
            .then(|| tab.file_preview_path().map(Path::to_path_buf))
            .flatten();
            (
                tab.center_view(),
                active_diff_loaded,
                comparison_target,
                comparison_files_loaded,
                comparison_diff_loaded,
                selected_commit,
                commit_files_loaded,
                preview_to_reload,
            )
        };
        if center_view == CenterView::Diff {
            if !active_diff_loaded {
                self.load_active_diff(current.clone(), cx);
            }
        } else if let Some(path) = preview_to_reload
            && self.active_tab().is_some_and(|active| active == current)
        {
            self.open_repo_file(path, cx);
        }
        if let Some(target) = comparison_target {
            if !comparison_files_loaded {
                self.load_comparison_files(current.clone(), target, cx);
                self.sync_commit_file_tree(cx);
            }
            if center_view != CenterView::Diff && !comparison_diff_loaded {
                self.load_comparison_diff(current, cx);
            }
        } else if let Some(oid) = selected_commit
            && !commit_files_loaded
        {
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
        if (self.graph_ui.commit_graph_offset_y - offset_y).abs() > 0.5 {
            self.search_inputs.pending_commit_search_reveal = None;
            self.search_inputs.commit_search_reveal_generation = self
                .search_inputs
                .commit_search_reveal_generation
                .wrapping_add(1);
        }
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

    pub fn load_more_history(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let can_expand = {
            let tab_ref = tab.read(cx);
            !tab_ref.history_loading() && tab_ref.history_is_truncated()
        };
        if can_expand && tab.update(cx, |tab, _| tab.request_more_history()) {
            self.load_history(tab, cx);
            return true;
        }
        false
    }

    pub(crate) fn commit_graph_top_row(&self) -> usize {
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

    pub(crate) fn escalate_truncated_history_for_search(
        &mut self,
        tab: &Entity<RepoTab>,
        query: &str,
        cx: &mut Context<Self>,
    ) {
        if query.trim().is_empty() {
            return;
        }
        let (matches_oid_in_window, truncated, has_match, tab_id, worktree) = {
            let tab_ref = tab.read(cx);
            (
                tab_ref.commit_search_matches_specific_oid_in_window(query),
                tab_ref.history_is_truncated(),
                tab_ref.commit_search_match_oid().is_some(),
                tab_ref.id,
                tab_ref.active_worktree.clone(),
            )
        };
        if matches_oid_in_window {
            return;
        }
        if truncated && tab.update(cx, |tab, _| tab.request_full_history()) {
            if !has_match {
                self.search_inputs.pending_commit_search_reveal =
                    Some((tab_id, worktree, query.to_owned()));
            }
            self.load_history(tab.clone(), cx);
        }
    }
}
