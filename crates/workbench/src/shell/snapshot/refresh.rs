use super::*;

impl AppShell {
    pub fn refresh_tab(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let scan_other_worktrees = true;
        self.refresh_tab_with_options(
            tab,
            cx,
            true,
            false,
            false,
            None,
            scan_other_worktrees,
            true,
            false,
            None,
        );
    }

    pub fn restart_auto_refresh_timer(&mut self, cx: &mut Context<Self>) {
        self.watcher.auto_refresh_generation = self.watcher.auto_refresh_generation.wrapping_add(1);
        let generation = self.watcher.auto_refresh_generation;
        if cfg!(any(test, feature = "test-support")) {
            return;
        }
        let Some(secs) = self
            .settings_form
            .settings
            .auto_refresh_interval_secs
            .filter(|&s| s > 0)
        else {
            return;
        };
        let interval = Duration::from_secs(u64::from(secs));
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                let keep_running = app
                    .update(cx, |app, cx| {
                        if app.watcher.auto_refresh_generation != generation {
                            return false;
                        }
                        app.trigger_auto_refresh_tick(cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep_running {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn trigger_auto_refresh_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(interval_secs) = self
            .settings_form
            .settings
            .auto_refresh_interval_secs
            .filter(|&s| s > 0)
        else {
            return false;
        };
        let started_bg_fetch = self.schedule_due_background_fetches(u64::from(interval_secs), cx);
        let Some(tab) = self.active_tab() else {
            return started_bg_fetch;
        };
        let (idle, origin, active_worktree, prev_git_stamp, prev_meta_stamp) = {
            let tab_ref = tab.read(cx);
            let idle = tab_ref.snapshot.is_some()
                && !tab_ref.loading
                && !tab_ref.refreshing
                && tab_ref.busy.is_none()
                && !tab_ref.is_working_tree_loading()
                && !tab_ref.is_local_refs_loading()
                && !tab_ref.is_remote_refs_loading();
            (
                idle,
                tab_ref.origin.clone(),
                tab_ref.active_worktree.clone(),
                tab_ref.last_git_stamp,
                tab_ref.last_git_meta_stamp,
            )
        };
        if !idle {
            return started_bg_fetch;
        }
        let scan_other_worktrees = self.active_sidebar_panel == settings::SidebarPanel::Worktrees;
        let watcher_active = self.watcher._watch_guard.is_some()
            && self.watcher.watched_key.as_ref()
                == Some(&(origin.connection_key(), active_worktree));
        self.refresh_tab_with_options(
            tab,
            cx,
            false,
            true,
            false,
            None,
            scan_other_worktrees,
            false,
            false,
            Some(RefreshSnapshotProbe {
                watcher_active,
                prev_git_stamp,
                prev_meta_stamp,
            }),
        );
        true
    }

    /// Incremental refresh driven by a watcher event or on-demand sidebar
    /// panel switch, avoiding full scans when only a subset of the repo changed.
    pub fn refresh_tab_scoped(
        &mut self,
        tab: Entity<RepoTab>,
        scope: WatchScope,
        scan_other_worktrees: bool,
        cx: &mut Context<Self>,
    ) {
        let invalidate_generation =
            scope.intersects(WatchScope::CONFIG.union(WatchScope::WORKTREES_META));
        self.refresh_tab_with_options(
            tab,
            cx,
            invalidate_generation,
            true,
            false,
            Some(scope),
            scan_other_worktrees,
            false,
            false,
            None,
        );
    }

    /// Lightweight post-auto-fetch refresh: probes `git_index_and_metadata_stamp`
    /// first and short-circuits with zero UI repaint when `git fetch` brought no
    /// ref changes; otherwise reloads only `REFS_OR_HEAD`.
    pub(crate) fn refresh_tab_after_auto_fetch(
        &mut self,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) {
        let (prev_git_stamp, prev_meta_stamp) = {
            let tab_ref = tab.read(cx);
            (tab_ref.last_git_stamp, tab_ref.last_git_meta_stamp)
        };
        self.refresh_tab_with_options(
            tab,
            cx,
            false,
            true,
            false,
            Some(WatchScope::REFS_OR_HEAD),
            false,
            false,
            false,
            Some(RefreshSnapshotProbe {
                watcher_active: true,
                prev_git_stamp,
                prev_meta_stamp,
            }),
        );
    }

    /// Lightweight post-push refresh: `git push` only updates remote-tracking
    /// refs and never modifies working-tree files, index, or `HEAD`. Keep
    /// `tab.generation` intact so in-flight or active diffs are never dropped
    /// or stuck in loading, and preserve any push notice/error message.
    pub(crate) fn refresh_tab_after_push(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        self.refresh_tab_with_options(
            tab,
            cx,
            false,
            true,
            false,
            Some(WatchScope::REFS_OR_HEAD),
            false,
            false,
            false,
            None,
        );
    }

    pub fn refresh_tab_manual(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        if tab.read(cx).repo_files_loaded() && !tab.read(cx).repo_files_loading() {
            self.load_repo_files(tab.clone(), cx);
        }
        self.refresh_tab_with_options(tab, cx, true, false, true, None, true, true, true, None);
    }

    pub(crate) fn refresh_tab_after_promoted_manual_fetch(
        &mut self,
        tab: Entity<RepoTab>,
        keep_messages: bool,
        cx: &mut Context<Self>,
    ) {
        self.refresh_tab_with_options(
            tab,
            cx,
            true,
            keep_messages,
            true,
            None,
            true,
            true,
            true,
            None,
        );
    }

    /// Reloads a tab after a Git command failed. The command may still have
    /// changed the repository (a rebase that stopped on a conflict, a
    /// cherry-pick waiting to be resolved), so the snapshot has to be re-read
    /// even though the action did not succeed — and the message that explains
    /// the failure must survive that reload.
    pub fn refresh_tab_after_failure(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let scan_other_worktrees = true;
        self.refresh_tab_with_options(
            tab,
            cx,
            true,
            true,
            false,
            None,
            scan_other_worktrees,
            true,
            false,
            None,
        );
    }

    pub fn refresh_tab_inner(
        &mut self,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
        invalidate_generation: bool,
        keep_messages: bool,
        force_history_reload: bool,
    ) {
        let scan_other_worktrees = true;
        self.refresh_tab_with_options(
            tab,
            cx,
            invalidate_generation,
            keep_messages,
            force_history_reload,
            None,
            scan_other_worktrees,
            true,
            false,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn refresh_tab_with_options(
        &mut self,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
        invalidate_generation: bool,
        keep_messages: bool,
        force_history_reload: bool,
        scope: Option<WatchScope>,
        scan_other_worktrees: bool,
        show_progress: bool,
        enforce_min_spin: bool,
        auto_refresh_probe: Option<RefreshSnapshotProbe>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let (id, path, parent_stack, generation, previous_snapshot) = tab.update(cx, |tab, _| {
            if invalidate_generation {
                tab.generation += 1;
            }
            (
                tab.id,
                tab.active_worktree.clone(),
                tab.parent_stack.clone(),
                tab.generation,
                tab.snapshot.clone(),
            )
        });
        let silent_start = !show_progress
            && !invalidate_generation
            && keep_messages
            && previous_snapshot.is_some();
        tab.update(cx, |tab, cx| {
            tab.loading = tab.snapshot.is_none();
            tab.refreshing = true;
            if show_progress {
                tab.manual_refreshing = true;
            }
            if !keep_messages {
                tab.error = None;
            }
            if invalidate_generation {
                tab.clear_commit_files_loading();
                if force_history_reload {
                    tab.invalidate_history_for_refresh();
                } else if tab.history_loading() {
                    // Incrementing `tab.generation` above rejects any in-flight
                    // history load; clear `history_loading` so the follow-up
                    // `history_needs_load()` check is never stranded.
                    tab.finish_history_load();
                }
            }
            if !silent_start {
                cx.notify();
            }
        });
        if !silent_start {
            cx.notify();
        }
        let started = Instant::now();
        let refresh_path = path.clone();
        let cancel = self.tab_cancel_token(id);
        let refresh_slot = self
            .git_slots
            .refresh_snapshot
            .entry(id)
            .or_default()
            .clone();
        let slot_gen = refresh_slot.next();
        let probe_watcher_active = auto_refresh_probe.is_some_and(|probe| probe.watcher_active);
        let request = RefreshSnapshotRequest {
            path,
            parent_stack,
            previous_snapshot,
            scope,
            scan_other_worktrees,
            allow_try_read_gate: !invalidate_generation && !show_progress,
            probe: auto_refresh_probe,
            cancel: cancel.clone(),
        };
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            const MIN_REFRESH_SPIN: Duration = Duration::from_millis(350);
            let outcome = bundle.read.refresh_snapshot_smart(request).await;
            if !refresh_slot.is_current(slot_gen) {
                return;
            }
            let result = match outcome {
                Ok(RefreshSnapshotSmartOutcome::Skipped) | Err(BackendError::Cancelled) => {
                    let _ = app.update(cx, |app, cx| {
                        if let Some(current) = app.repository_tab(id, cx) {
                            current.update(cx, |tab, cx| {
                                if tab.generation == generation {
                                    tab.refreshing = false;
                                    tab.manual_refreshing = false;
                                    if !silent_start {
                                        cx.notify();
                                    }
                                }
                            });
                        }
                    });
                    return;
                }
                other => other,
            };
            let remaining_spin = if enforce_min_spin {
                MIN_REFRESH_SPIN.checked_sub(started.elapsed())
            } else {
                None
            };
            let _ = app.update(cx, |app, cx| {
                if cancel.is_cancelled() {
                    return;
                }
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                if let Ok(RefreshSnapshotSmartOutcome::Unchanged {
                    git_stamp,
                    meta_stamp,
                }) = result
                {
                    current.update(cx, |tab, _| {
                        if tab.generation != generation {
                            return;
                        }
                        if remaining_spin.is_none() {
                            tab.refreshing = false;
                            tab.manual_refreshing = false;
                        }
                        tab.last_git_stamp = git_stamp;
                        tab.last_git_meta_stamp = meta_stamp;
                    });
                    return;
                }
                let mut applied = false;
                let mut unchanged_snapshot = false;
                let mut worktree_unchanged_refs_only = false;
                let mut switched_branch = false;
                let mut refreshed_common_dir = None;
                let mut had_conflicts = false;
                let mut had_merge = false;
                let mut had_in_progress_op = false;
                let mut should_notify = show_progress;
                current.update(cx, |tab, cx| {
                    if tab.generation != generation {
                        cx.notify();
                        return;
                    }
                    applied = true;
                    had_conflicts = tab.changes().iter().any(|c| c.is_conflict());
                    had_merge = tab.merge_head().is_some()
                        || tab.cherry_pick_head().is_some()
                        || tab.revert_head().is_some();
                    had_in_progress_op = had_merge
                        || tab.snapshot.as_ref().is_some_and(|s| s.rebase_in_progress);
                    if remaining_spin.is_none() {
                        tab.refreshing = false;
                        tab.manual_refreshing = false;
                    }
                    match result {
                        Ok(RefreshSnapshotSmartOutcome::Snapshot {
                            snapshot: mut_snapshot,
                            git_stamp,
                            meta_stamp,
                            queue_ms,
                            lock_ms,
                            stamp_ms,
                            timings,
                        }) => {
                            let mut snapshot = *mut_snapshot;
                            snapshot
                                .changes
                                .sort_by(|a, b| githunk_file_tree::compare_paths(&a.path, &b.path));
                            tab.last_git_stamp = git_stamp;
                            tab.last_git_meta_stamp = meta_stamp;
                            let unchanged = !force_history_reload
                                && tab
                                    .snapshot
                                    .as_ref()
                                    .is_some_and(|prev| prev.is_equivalent_to(&snapshot));
                            if unchanged {
                                unchanged_snapshot = true;
                                tab.clear_loading_flags();
                            } else {
                                should_notify = true;
                                app_log::timed(
                                    "repo",
                                    "refresh-snapshot",
                                    format!(
                                        "{} (branch={}, changes={}, queue={}ms, lock={}ms, stamp={}ms, {})",
                                        refresh_path.display(),
                                        snapshot.branch,
                                        snapshot.changes.len(),
                                        queue_ms,
                                        lock_ms,
                                        stamp_ms,
                                        timings.format_breakdown(),
                                    ),
                                    started,
                                );
                                let refs_only_scope = scope
                                    .is_some_and(|s| !s.intersects(WatchScope::WORKTREE_FILES));
                                let silent_bg_tick = scope.is_none() && !show_progress;
                                let worktree_unchanged =
                                    tab.snapshot.as_ref().is_some_and(|prev| {
                                        prev.head == snapshot.head
                                            && prev.merge_head == snapshot.merge_head
                                            && prev.cherry_pick_head == snapshot.cherry_pick_head
                                            && prev.revert_head == snapshot.revert_head
                                            && prev.rebase_in_progress
                                                == snapshot.rebase_in_progress
                                            && prev.changes == snapshot.changes
                                    });
                                worktree_unchanged_refs_only = (refs_only_scope || silent_bg_tick)
                                    && worktree_unchanged
                                    && !force_history_reload;
                                switched_branch = tab
                                    .snapshot
                                    .as_ref()
                                    .is_some_and(|prev| prev.branch != snapshot.branch);
                                refreshed_common_dir = Some(snapshot.context.common_dir.clone());
                                if worktree_unchanged_refs_only {
                                    tab.apply_refs_only_snapshot(snapshot);
                                } else {
                                    tab.apply_snapshot(snapshot);
                                }
                            }
                        }
                        Ok(
                            RefreshSnapshotSmartOutcome::Unchanged { .. }
                            | RefreshSnapshotSmartOutcome::Skipped,
                        ) => return,
                        Err(error) => {
                            should_notify = true;
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "repo",
                                "refresh-snapshot",
                                format!("{}: {error}", refresh_path.display()),
                                started,
                            );
                            tab.loading = false;
                            tab.error = Some(error.to_string());
                        }
                    }
                    if should_notify {
                        cx.notify();
                    }
                });
                if let Some(common_dir) = refreshed_common_dir {
                    app.sync_workspace_catalog(cx);
                    app.emit_plugin_event(
                        crate::plugin::WorkbenchEvent::RepoDataChanged { common_dir },
                        cx,
                    );
                }
                if switched_branch {
                    let (parent_origin_key, parent_worktree, parent_worktrees) = {
                        let tab_ref = current.read(cx);
                        (
                            tab_ref.origin.connection_key(),
                            tab_ref.active_worktree.clone(),
                            tab_ref
                                .snapshot
                                .as_ref()
                                .map(|s| s.worktrees.clone())
                                .unwrap_or_default(),
                        )
                    };
                    let other_tabs: Vec<Entity<RepoTab>> = app
                        .repository_tabs()
                        .filter(|other| {
                            let other_ref = other.read(cx);
                            other_ref.id != id
                                && other_ref.origin.connection_key() == parent_origin_key
                        })
                        .collect();
                    for other_tab in other_tabs {
                        let cleared = other_tab.update(cx, |tab, cx| {
                            let changed =
                                tab.clear_solo_under_parent(&parent_worktree, &parent_worktrees);
                            if changed {
                                cx.notify();
                            }
                            changed
                        });
                        if cleared && other_tab.read(cx).history_needs_load() {
                            app.load_history(other_tab, cx);
                        }
                    }
                }
                if applied && unchanged_snapshot {
                    if scope.is_none_or(|s| s.intersects(WatchScope::WORKTREE_FILES)) {
                        app.record_worktree_scan_duration(started.elapsed());
                    }
                    let reload_worktree_diff = (show_progress
                        || scope.is_some_and(|s| s.intersects(WatchScope::WORKTREE_FILES))
                        || (scope.is_none() && !probe_watcher_active))
                        && {
                            let tab_ref = current.read(cx);
                            !tab_ref.changes().is_empty()
                                && matches!(
                                    tab_ref.active_diff(),
                                    Some(
                                        ActiveDiff::WorkingTree { .. }
                                            | ActiveDiff::Comparison {
                                                comparison: Comparison::WorkingTree { .. },
                                                ..
                                            }
                                    )
                                )
                        };
                    if reload_worktree_diff {
                        app.refresh_active_worktree_diff(current.clone(), cx);
                    }
                    if current.read(cx).history_needs_load() {
                        app.load_history(current, cx);
                    }
                } else if applied && worktree_unchanged_refs_only {
                    // Background ref updates (such as auto-fetch updating remote
                    // tracking branches) did not touch HEAD or working-tree files:
                    // refresh commit history in the background without disrupting
                    // the active diff, file tree, or scroll position.
                    app.watch_active(cx);
                    app.dispatch_wip_relayout_if_needed(current.clone(), cx);
                    if current.read(cx).history_needs_load() {
                        app.load_history(current, cx);
                    }
                } else if applied {
                    if scope.is_none_or(|s| s.intersects(WatchScope::WORKTREE_FILES)) {
                        app.record_worktree_scan_duration(started.elapsed());
                    }
                    app.watch_active(cx);
                    let lfs_worktree = current.read(cx).active_worktree.clone();
                    app.check_repo_git_lfs_on_open(current.clone(), lfs_worktree, cx);
                    app.prefill_merge_commit_message_if_needed(&current, had_merge, cx);
                    app.file_tree_diff.file_tree_revision = None;
                    let wt = current.read(cx).active_worktree.clone();
                    let active_multi_key = app
                        .active_multi_file_key(cx)
                        .map(|(tab_id, worktree, scope, _)| (tab_id, worktree, scope));
                    retain_cached(&mut app.file_tree_diff.multi_file_diffs, |key| {
                        let is_stale_wt = key.0 == id
                            && key.1 == wt
                            && matches!(
                                key.2,
                                MultiFileDiffScope::Worktree { .. }
                                    | MultiFileDiffScope::Comparison(Comparison::WorkingTree { .. })
                            );
                        !is_stale_wt || active_multi_key.as_ref() == Some(key)
                    });
                    retain_cached(&mut app.file_tree_diff.multi_file_diff_states, |key| {
                        let is_stale_wt = key.0 == id
                            && key.1 == wt
                            && matches!(
                                key.2,
                                MultiFileDiffScope::Worktree { .. }
                                    | MultiFileDiffScope::Comparison(Comparison::WorkingTree { .. })
                            );
                        !is_stale_wt || active_multi_key.as_ref() == Some(key)
                    });
                    if app
                        .file_tree_diff
                        .multi_file_pending_scroll
                        .as_ref()
                        .is_some_and(|((tab, w, scope), _)| {
                            *tab == id
                                && *w == wt
                                && matches!(
                                    scope,
                                    MultiFileDiffScope::Worktree { .. }
                                        | MultiFileDiffScope::Comparison(
                                            Comparison::WorkingTree { .. }
                                        )
                                )
                        })
                    {
                        app.file_tree_diff.multi_file_pending_scroll = None;
                    }
                    app.sync_file_tree(cx);
                    app.sync_commit_file_tree(cx);
                    let (first_conflict, has_in_progress_op_now) = {
                        let tab_ref = current.read(cx);
                        let first = tab_ref
                            .changes()
                            .iter()
                            .find(|c| c.is_conflict())
                            .map(|c| c.path.clone());
                        let in_progress = tab_ref.merge_head().is_some()
                            || tab_ref.cherry_pick_head().is_some()
                            || tab_ref.revert_head().is_some()
                            || tab_ref
                                .snapshot
                                .as_ref()
                                .is_some_and(|s| s.rebase_in_progress);
                        (first, in_progress)
                    };
                    let external_conflict_exit = detect_external_conflict_exit(
                        !show_progress && !app.file_tree_diff.conflict_advance_after_resolve,
                        had_conflicts,
                        had_in_progress_op,
                        first_conflict.is_some(),
                        has_in_progress_op_now,
                    );
                    if external_conflict_exit {
                        app.clear_conflict_editor_state();
                        ui::clear_conflict_editor_caches();
                        current.update(cx, |tab, cx| {
                            if tab.notice.is_none() {
                                tab.notice = Some(t!("conflict.ended_externally").to_string());
                                cx.notify();
                            }
                        });
                    }
                    if app.file_tree_diff.conflict_advance_after_resolve {
                        app.file_tree_diff.conflict_advance_after_resolve = false;
                        if let Some(next_path) = first_conflict {
                            app.select_path_preserving_diff(next_path, false, cx);
                        } else {
                            app.refresh_active_worktree_diff(current.clone(), cx);
                        }
                    } else if !had_conflicts && let Some(first_path) = first_conflict {
                        app.select_path(first_path, false, cx);
                    } else if scope.is_none_or(|s| s.intersects(WatchScope::WORKTREE_FILES)) {
                        // Only working-tree diffs can change on disk; immutable
                        // commit / commit-pair diffs are never reloaded here.
                        app.refresh_active_worktree_diff(current.clone(), cx);
                    }
                    app.dispatch_wip_relayout_if_needed(current.clone(), cx);
                    if current.read(cx).history_needs_load() {
                        app.load_history(current, cx);
                    }
                }
                if should_notify {
                    cx.notify();
                }
                app.enforce_warm_repository_budget(cx);
            });
            if let Some(delay) = remaining_spin {
                cx.background_executor().timer(delay).await;
                let _ = app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, cx| {
                            if tab.generation == generation && tab.refreshing {
                                tab.refreshing = false;
                                tab.manual_refreshing = false;
                                cx.notify();
                            }
                        });
                        app.enforce_warm_repository_budget(cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}
