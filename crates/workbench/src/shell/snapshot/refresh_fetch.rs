use super::*;

impl AppShell {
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
            let app = cx.weak_entity();
            cx.spawn(async move |_, cx| {
                let can_fetch = bundle
                    .read
                    .repo_has_fetchable_submodules(context)
                    .await
                    .unwrap_or(false);
                let _ = app.update(cx, |app, cx| {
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
        let app = cx.weak_entity();
        git_ops::spawn_log_refresh_while_busy(id, operation_generation, app.clone(), cx);

        cx.spawn(async move |_, cx| {
            let result = match bundle.write.fetch_all(context).await {
                Ok(()) => Some(Ok(())),
                Err(BackendError::Cancelled) => None,
                Err(err) => Some(Err(err)),
            };

            let _ = app.update(cx, |app, cx| {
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
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, cx| {
                            if tab.active_worktree == worktree
                                && tab.accepts_operation(operation_generation)
                            {
                                tab.finish_operation(operation_generation);
                                tab.refreshing = false;
                                tab.manual_refreshing = false;
                                tab.busy = None;
                                cx.notify();
                            }
                        });
                        app.enforce_warm_repository_budget(cx);
                    }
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
}
