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
        let invalidate_generation = !scope.is_worktree_files_only();
        self.refresh_tab_with_options(
            tab,
            cx,
            invalidate_generation,
            false,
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

    /// Enqueues non-interactive background fetches into the sliding-window
    /// scheduler for all open repository tabs (including parked background tabs)
    /// whose root repository's persistent `last_fetched_at` is due.
    ///
    /// When a tab is currently viewing a submodule (`!t.parent_stack.is_empty()`),
    /// the parent root repository (`t.root_repo_path`) is still checked and
    /// fetched silently under its standard `repo_id` via `RepoContext::open`,
    /// while the submodule itself is never auto-fetched in the background.
    pub(crate) fn schedule_due_background_fetches(
        &mut self,
        interval_secs: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        // Allow up to 2s of timer wakeup / sub-second truncation jitter so a
        // periodic timer aligned to `interval_secs` never skips an entire cycle.
        const AUTO_FETCH_JITTER_TOLERANCE_SECS: u64 = 2;
        let due_interval_secs = interval_secs
            .saturating_sub(AUTO_FETCH_JITTER_TOLERANCE_SECS)
            .max(1);
        let now_unix = sync_registry::now_unix_secs();
        let candidates: Vec<(githunk_core::RepoOrigin, PathBuf, PathBuf)> = self
            .repository_tabs()
            .filter_map(|tab| {
                let t = tab.read(cx);
                let is_parked = self.tab_state.restored_tabs.contains(&t.id);
                if is_parked {
                    if t.busy.is_some() {
                        return None;
                    }
                    let worktree_path = t
                        .parent_stack
                        .first()
                        .cloned()
                        .unwrap_or_else(|| t.root_repo_path.clone());
                    return Some((t.origin.clone(), t.root_repo_path.clone(), worktree_path));
                }
                if t.loading || t.refreshing || t.busy.is_some() {
                    return None;
                }
                let snapshot = t.snapshot.as_ref()?;
                if t.parent_stack.is_empty()
                    && snapshot.remotes.is_empty()
                    && snapshot.submodules.is_empty()
                {
                    return None;
                }
                let worktree_path = t
                    .parent_stack
                    .first()
                    .cloned()
                    .unwrap_or_else(|| t.active_worktree.clone());
                Some((t.origin.clone(), t.root_repo_path.clone(), worktree_path))
            })
            .collect();

        let mut seen_repo_ids = HashSet::new();
        let mut enqueued_any = false;
        for (origin, root_repo_path, worktree_path) in candidates {
            if origin.is_remote() && self.bundle_for_origin(&origin).is_none() {
                continue;
            }
            let host = &self.host;
            let repo_id = self.tab_state.workspaces.ensure_repository_with_origin(
                origin.clone(),
                &root_repo_path,
                |p| {
                    if origin.is_local() {
                        host.normalize_path(p)
                    } else {
                        githunk_platform::normalize_lexical_path(p)
                    }
                },
            );
            if !seen_repo_ids.insert(repo_id.clone()) {
                continue;
            }
            if !self
                .tab_state
                .workspaces
                .is_fetch_due(&repo_id, now_unix, due_interval_secs)
            {
                continue;
            }
            if self.sync_registry.is_auto_backed_off(&repo_id, now_unix) {
                continue;
            }
            if self.sync_registry.enqueue_background(
                repo_id,
                root_repo_path,
                Some(worktree_path),
                sync_registry::SyncTrigger::Auto,
                None,
            ) == sync_registry::EnqueueOutcome::Queued
            {
                enqueued_any = true;
            }
        }
        if enqueued_any {
            self.pump_background_fetch_queue(cx);
        }
        enqueued_any
    }

    /// Top-right toolbar refresh button & `Cmd+R`: syncs remote tracking
    /// branches (`git fetch --all --prune --no-prune-tags`) when remotes are
    /// configured, then reloads the local snapshot, commit graph, and file tree
    /// (matching GitKraken / GitComet refresh behavior).
    ///
    /// In submodule views, deduplicates under an ephemeral
    /// `sub:<canonical_git_dir>` key so the parent repository's `repo_id`,
    /// `last_fetched_at`, and Hub card remain untouched.
    pub fn refresh_tab_with_fetch(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some((origin, context, has_remotes, has_submodules)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() || tab.refreshing {
                return None;
            }
            let snapshot = tab.snapshot.as_ref()?;
            Some((
                tab.origin.clone(),
                snapshot.context.clone(),
                !snapshot.remotes.is_empty(),
                !snapshot.submodules.is_empty(),
            ))
        }) else {
            return;
        };

        if !has_remotes && !has_submodules {
            self.refresh_tab_manual(tab, cx);
            return;
        }
        if !has_remotes {
            let Some(bundle) = self.bundle_for_origin(&origin) else {
                self.refresh_tab_manual(tab, cx);
                return;
            };
            let tab_weak = tab.downgrade();
            let app = cx.entity();
            cx.spawn(async move |_, cx| {
                let can_fetch = bundle
                    .read
                    .repo_has_fetchable_submodules(context)
                    .await
                    .unwrap_or(false);
                app.update(cx, |app, cx| {
                    let Some(tab) = tab_weak.upgrade() else {
                        return;
                    };
                    if can_fetch {
                        app.start_refresh_tab_with_fetch(tab, cx);
                    } else {
                        app.refresh_tab_manual(tab, cx);
                    }
                });
            })
            .detach();
            return;
        }

        self.start_refresh_tab_with_fetch(tab, cx);
    }

    pub(crate) fn start_refresh_tab_with_fetch(
        &mut self,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) {
        let Some((id, origin, context, worktree, root_repo_path, is_submodule_view)) =
            tab.update(cx, |tab, _| {
                if tab.busy.is_some() || tab.refreshing {
                    return None;
                }
                let snapshot = tab.snapshot.as_ref()?;
                Some((
                    tab.id,
                    tab.origin.clone(),
                    snapshot.context.clone(),
                    tab.active_worktree.clone(),
                    tab.root_repo_path.clone(),
                    !tab.parent_stack.is_empty(),
                ))
            })
        else {
            return;
        };
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            self.refresh_tab_manual(tab, cx);
            return;
        };

        let (sync_key, updates_parent_timestamp) = if is_submodule_view {
            (sync_registry::submodule_sync_key(&context.git_dir), false)
        } else {
            let host = &self.host;
            (
                self.tab_state.workspaces.ensure_repository_with_origin(
                    origin.clone(),
                    &root_repo_path,
                    |p| {
                        if origin.is_local() {
                            host.normalize_path(p)
                        } else {
                            githunk_platform::normalize_lexical_path(p)
                        }
                    },
                ),
                true,
            )
        };

        match self
            .sync_registry
            .try_begin(&sync_key, sync_registry::SyncTrigger::Manual)
        {
            sync_registry::SyncBeginOutcome::PromotedToManual => {
                tab.update(cx, |tab, cx| {
                    tab.refreshing = true;
                    tab.manual_refreshing = true;
                    tab.busy = Some(t!("commit.fetching").to_string());
                    tab.error = None;
                    tab.notice = None;
                    cx.notify();
                });
                cx.notify();
                return;
            }
            sync_registry::SyncBeginOutcome::AlreadyInFlight => {
                return;
            }
            sync_registry::SyncBeginOutcome::Started => {}
        }

        let operation_generation = tab.update(cx, |tab, cx| {
            tab.refreshing = true;
            tab.manual_refreshing = true;
            tab.busy = Some(t!("commit.fetching").to_string());
            tab.error = None;
            tab.notice = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        cx.notify();

        let started = Instant::now();
        oplog::repo_action(&worktree, "git-op", "refresh-fetch-all");
        let app = cx.entity();
        git_ops::spawn_log_refresh_while_busy(id, operation_generation, app.clone(), cx);

        cx.spawn(async move |_, cx| {
            let result = match bundle.write.fetch_all(context).await {
                Ok(()) => Some(Ok(())),
                Err(BackendError::Cancelled) => None,
                Err(err) => Some(Err(err)),
            };

            app.update(cx, |app, cx| {
                let err_for_registry = match &result {
                    Some(Ok(())) => None,
                    Some(Err(e)) => Some(e.to_string()),
                    None => Some("fetch cancelled".to_owned()),
                };
                app.sync_registry.finish(&sync_key, err_for_registry);
                if updates_parent_timestamp && matches!(result, Some(Ok(()))) {
                    app.tab_state
                        .workspaces
                        .record_fetch_timestamp(&sync_key, sync_registry::now_unix_secs());
                    app.schedule_workspaces_save(cx);
                    app.refresh_hub_repo_badge_for_path(root_repo_path.clone(), cx);
                }

                let Some(result) = result else {
                    cx.notify();
                    return;
                };
                let Some(current) = app.repository_tab(id, cx) else {
                    cx.notify();
                    return;
                };
                let mut keep_messages = false;
                let accepted = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                        || !tab.finish_operation(operation_generation)
                    {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed(
                                "git",
                                "refresh-fetch-all",
                                worktree.display().to_string(),
                                started,
                            );
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "refresh-fetch-all",
                                format!("{}: {error}", worktree.display()),
                                started,
                            );
                            tab.error = Some(super::git_ops::format_git_remote_error(
                                &error.to_string(),
                                &tab.origin,
                            ));
                            keep_messages = true;
                        }
                    }
                    cx.notify();
                    true
                });
                if accepted {
                    app.suppress_watcher_after_internal_op();
                    if current.read(cx).repo_files_loaded()
                        && !current.read(cx).repo_files_loading()
                    {
                        app.load_repo_files(current.clone(), cx);
                    }
                    app.refresh_tab_with_options(
                        current,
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
                cx.notify();
            });
        })
        .detach();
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
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            const MIN_REFRESH_SPIN: Duration = Duration::from_millis(350);
            let outcome = bundle.read.refresh_snapshot_smart(request).await;
            if !refresh_slot.is_current(slot_gen) {
                return;
            }
            let result = match outcome {
                Ok(RefreshSnapshotSmartOutcome::Skipped) | Err(BackendError::Cancelled) => {
                    app.update(cx, |app, cx| {
                        if let Some(current) = app.repository_tab(id, cx) {
                            current.update(cx, |tab, cx| {
                                if tab.generation == generation {
                                    tab.refreshing = false;
                                    tab.manual_refreshing = false;
                                    cx.notify();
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
            app.update(cx, |app, cx| {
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
                                worktree_unchanged_refs_only =
                                    refs_only_scope && worktree_unchanged && !force_history_reload;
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
                        ) => unreachable!(),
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
                    app.invalidate_activity_repo(&common_dir, cx);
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
                    let reload_worktree_diff = scope
                        .is_none_or(|s| s.intersects(WatchScope::WORKTREE_FILES))
                        && {
                            let tab_ref = current.read(cx);
                            !tab_ref.changes().is_empty()
                                && matches!(
                                    tab_ref.active_diff(),
                                    Some(ActiveDiff::Worktree { .. })
                                )
                        };
                    if reload_worktree_diff {
                        app.load_active_diff(current.clone(), cx);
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
                    let lfs_worktree = current.read(cx).path.clone();
                    app.check_repo_git_lfs_on_open(current.clone(), lfs_worktree, cx);
                    app.prefill_merge_commit_message_if_needed(&current, had_merge, cx);
                    app.file_tree_diff.file_tree_revision = None;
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
                            app.load_active_diff(current.clone(), cx);
                        }
                    } else if !had_conflicts && let Some(first_path) = first_conflict {
                        app.select_path(first_path, false, cx);
                    } else {
                        app.load_active_diff(current.clone(), cx);
                    }
                    app.dispatch_wip_relayout_if_needed(current.clone(), cx);
                    if current.read(cx).history_needs_load() {
                        app.load_history(current, cx);
                    }
                }
                if should_notify {
                    cx.notify();
                }
            });
            if let Some(delay) = remaining_spin {
                cx.background_executor().timer(delay).await;
                app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, cx| {
                            if tab.generation == generation && tab.refreshing {
                                tab.refreshing = false;
                                tab.manual_refreshing = false;
                                cx.notify();
                            }
                        });
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}
