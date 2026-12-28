use super::*;

impl AppShell {
    /// Re-inspects a single repository's Hub badge status after a fetch or
    /// background sync finishes so Hub cards stay fresh without rescanning
    /// every other repository.
    pub fn refresh_hub_repo_badge_for_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(entry) = self.hub_repo_entry_for_path(&path) else {
            return;
        };
        let Some(bundle) = self.bundle_for_origin(&entry.origin) else {
            return;
        };
        let canonical_path = entry.path;
        cx.spawn(async move |this, cx| {
            let Ok(status) = bundle
                .read
                .inspect_repo_badge_status(canonical_path.clone())
                .await
            else {
                return;
            };
            let completed_at = Instant::now();
            let _ = this.update(cx, |app, cx| {
                if app.hub_repo_entry_for_path(&canonical_path).is_some() {
                    app.tab_state.hub_repo_statuses.insert(
                        canonical_path,
                        (ui::HubRepoBadgeState::Loaded(status), completed_at),
                    );
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Pumps the sliding-window background fetch queue up to
    /// `MAX_CONCURRENT_BG_FETCHES` (3) on the isolated `BackgroundFetch`
    /// thread pool. Whenever a fetch finishes, immediately backfills the freed
    /// slot from the priority queue (`HubBatch` ahead of `Auto`).
    pub fn pump_background_fetch_queue(&mut self, cx: &mut Context<Self>) {
        while let Some(req) = self.sync_registry.pop_next_runnable() {
            let origin = self
                .tab_state
                .workspaces
                .repo_entry(&req.repo_id)
                .map(|entry| entry.origin.clone())
                .unwrap_or_else(|| self.default_origin());
            let Some(bundle) = self.bundle_for_origin(&origin) else {
                self.sync_registry
                    .finish(&req.repo_id, Some("backend unavailable".to_owned()));
                continue;
            };
            let auth_resolution = self
                .repository_tabs()
                .find_map(|tab| {
                    let t = tab.read(cx);
                    if t.session_id == req.repo_id || t.root_repo_path == req.repo_path {
                        Some(self.resolve_https_auth_for_tab_remote(&tab, None, cx))
                    } else {
                        None
                    }
                })
                .unwrap_or(githunk_plugin_api::BoundRemoteAuthResolution::UseSystemGit);
            let resolved_auth = match auth_resolution {
                githunk_plugin_api::BoundRemoteAuthResolution::UseSystemGit => None,
                githunk_plugin_api::BoundRemoteAuthResolution::Inject(resolved) => Some(resolved),
                githunk_plugin_api::BoundRemoteAuthResolution::Blocked(_) => {
                    // Explicitly bound HTTPS remote has an expired/signed-out account:
                    // skip background fetch silently without falling back to system GCM or popping a dialog.
                    self.sync_registry.finish(&req.repo_id, None);
                    continue;
                }
            };
            let bg_write = super::git_ops::remote_auth::write_service_for_ephemeral_auth(
                &bundle,
                resolved_auth.as_ref(),
            );
            let app = cx.weak_entity();
            let queued_started = Instant::now();
            cx.spawn(async move |_, cx| {
                let scan_path = req.repo_path.clone();
                let fetch_path = req.fetch_worktree_path.clone();
                let is_hub_batch = req.trigger == sync_registry::SyncTrigger::HubBatch;
                let (fetch_result, fetch_started) =
                    match bundle.read.open_repo_context(fetch_path).await {
                        Ok(ctx) => {
                            let has_remotes = bundle
                                .read
                                .repo_has_remotes(ctx.clone())
                                .await
                                .unwrap_or(false);
                            let has_submodules = if has_remotes {
                                false
                            } else {
                                bundle
                                    .read
                                    .repo_has_fetchable_submodules(ctx.clone())
                                    .await
                                    .unwrap_or(false)
                            };
                            if has_remotes || has_submodules {
                                let fetch_started = Instant::now();
                                let result = bg_write
                                    .fetch_all_background(ctx)
                                    .await
                                    .map_err(|e| e.to_string());
                                (Some(result), fetch_started)
                            } else {
                                (None, queued_started)
                            }
                        }
                        Err(_) => (None, queued_started),
                    };
                let status = if is_hub_batch {
                    bundle.read.inspect_repo_badge_status(scan_path).await.ok()
                } else {
                    None
                };

                let completed_at = Instant::now();
                let _ = app.update(cx, |app, cx| {
                    let had_prev_sync_error = app.sync_registry.last_error(&req.repo_id).is_some();
                    let fetch_err = match &fetch_result {
                        Some(Err(msg)) => Some(msg.clone()),
                        _ => None,
                    };
                    let final_trigger = app.sync_registry.finish(&req.repo_id, fetch_err.clone());
                    let promoted_to_manual =
                        final_trigger == Some(sync_registry::SyncTrigger::Manual);

                    if matches!(fetch_result, Some(Ok(()))) {
                        let op_name = if is_hub_batch {
                            "hub-fetch-all"
                        } else {
                            "auto-fetch-all"
                        };
                        let prep_ms = fetch_started
                            .saturating_duration_since(queued_started)
                            .as_millis();
                        let detail = if prep_ms >= 50 {
                            format!("{} (prep={}ms)", req.repo_path.display(), prep_ms)
                        } else {
                            req.repo_path.display().to_string()
                        };
                        app_log::timed("git", op_name, detail, fetch_started);
                        let recorded_at = if !is_hub_batch && !promoted_to_manual {
                            req.enqueued_at_unix
                        } else {
                            sync_registry::now_unix_secs()
                        };
                        app.tab_state
                            .workspaces
                            .record_fetch_timestamp(&req.repo_id, recorded_at);
                        app.schedule_workspaces_save(cx);
                        if !is_hub_batch {
                            if app
                                .active_app_tab()
                                .is_some_and(|tab| tab.id == AppTabId::Hub)
                            {
                                app.refresh_hub_repo_badge_for_path(req.repo_path.clone(), cx);
                            } else {
                                app.tab_state.hub_repo_statuses.remove(&req.repo_path);
                            }
                        }
                        app.suppress_watcher_after_internal_op();
                    } else if let Some(err) = &fetch_err {
                        if let Some(resolved) = resolved_auth.as_ref() {
                            // Background fetch never pops up login dialogs: marks TokenExpired silently.
                            app.handle_ephemeral_http_auth_failure(
                                None,
                                resolved,
                                err,
                                promoted_to_manual,
                                cx,
                            );
                        }
                        let op_name = if is_hub_batch {
                            "hub-fetch-all"
                        } else {
                            "auto-fetch-all"
                        };
                        let failures = app.sync_registry.consecutive_failures(&req.repo_id);
                        app_log::warn(
                            "git",
                            op_name,
                            format!("{} (failures={failures}): {err}", req.repo_path.display()),
                        );
                    }

                    if is_hub_batch
                        && req.hub_scan_generation == Some(app.tab_state.hub_status_scan_generation)
                        && let Some(status) = status
                    {
                        app.tab_state.hub_repo_statuses.insert(
                            req.repo_path.clone(),
                            (ui::HubRepoBadgeState::Loaded(status), completed_at),
                        );
                    }

                    // Update matching open tabs (including submodule views inside that worktree).
                    let matching_tabs: Vec<Entity<RepoTab>> = app
                        .repository_tabs()
                        .filter(|tab| {
                            let t = tab.read(cx);
                            !app.tab_state.restored_tabs.contains(&t.id)
                                && (t.session_id == req.repo_id
                                    || app.tab_state.workspaces.repo_id_for_origin_and_path_with(
                                        &t.origin,
                                        &t.root_repo_path,
                                        |p| {
                                            if t.origin.is_local() {
                                                app.host.normalize_path(p)
                                            } else {
                                                githunk_platform::normalize_lexical_path(p)
                                            }
                                        },
                                    ) == Some(req.repo_id.as_str()))
                        })
                        .collect();

                    for tab in matching_tabs {
                        if promoted_to_manual {
                            let mut keep_messages = false;
                            tab.update(cx, |t, cx| {
                                t.refreshing = false;
                                t.manual_refreshing = false;
                                t.busy = None;
                                if let Some(err) = &fetch_err {
                                    t.error = Some(super::git_ops::format_git_remote_error(
                                        err, &t.origin,
                                    ));
                                    keep_messages = true;
                                }
                                cx.notify();
                            });
                            if tab.read(cx).repo_files_loaded()
                                && !tab.read(cx).repo_files_loading()
                            {
                                app.load_repo_files(tab.clone(), cx);
                            }
                            app.refresh_tab_after_promoted_manual_fetch(tab, keep_messages, cx);
                        } else if matches!(fetch_result, Some(Ok(()))) {
                            let idle = {
                                let t = tab.read(cx);
                                t.snapshot.is_some()
                                    && !t.loading
                                    && !t.refreshing
                                    && t.busy.is_none()
                            };
                            if idle {
                                app.refresh_tab_after_auto_fetch(tab, cx);
                            }
                        }
                    }

                    let is_hub_active = app
                        .active_app_tab()
                        .is_some_and(|tab| tab.id == AppTabId::Hub);
                    let is_active_repo = app.active_tab().is_some_and(|tab| {
                        let t = tab.read(cx);
                        t.session_id == req.repo_id
                            || app.tab_state.workspaces.repo_id_for_origin_and_path_with(
                                &t.origin,
                                &t.root_repo_path,
                                |p| {
                                    if t.origin.is_local() {
                                        app.host.normalize_path(p)
                                    } else {
                                        githunk_platform::normalize_lexical_path(p)
                                    }
                                },
                            ) == Some(req.repo_id.as_str())
                    });
                    app.pump_background_fetch_queue(cx);
                    if is_hub_active
                        || promoted_to_manual
                        || (is_active_repo && (fetch_err.is_some() || had_prev_sync_error))
                    {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    /// Triggered by the Hub top-right Refresh button: enqueues all Hub root
    /// repositories into the sliding-window background fetch queue (max
    /// concurrency = 3, `HubBatch` priority ahead of `Auto`). Clicking again
    /// while a Hub batch is in progress cancels all queued (Pending) tasks.
    pub fn refresh_hub_repositories_with_fetch(&mut self, cx: &mut Context<Self>) {
        if self.sync_registry.is_any_hub_batch_syncing() {
            let cancelled = self.sync_registry.cancel_pending_hub_batch();
            if !cancelled.is_empty() {
                app_log::info(
                    "git",
                    "hub-fetch-batch-cancel",
                    format!("cancelled {} pending repositories", cancelled.len()),
                );
                for req in cancelled {
                    if matches!(
                        self.tab_state.hub_repo_statuses.get(&req.repo_path),
                        Some((ui::HubRepoBadgeState::Loading, _))
                    ) {
                        self.tab_state.hub_repo_statuses.remove(&req.repo_path);
                    }
                }
                cx.notify();
            }
            return;
        }

        if self.tab_state.hub_status_scan_task.is_some() {
            self.tab_state.hub_status_scan_task = None;
        }

        let all_paths = self
            .tab_state
            .workspaces
            .hub_display_order_repository_paths();
        let active_set: HashSet<&Path> = all_paths.iter().map(PathBuf::as_path).collect();
        self.tab_state
            .hub_repo_statuses
            .retain(|path, _| active_set.contains(path.as_path()));
        self.tab_state
            .hub_batch_pull_states
            .retain(|path, _| active_set.contains(path.as_path()));

        if all_paths.is_empty() {
            return;
        }

        self.tab_state.hub_status_scan_generation =
            self.tab_state.hub_status_scan_generation.wrapping_add(1);
        let generation = self.tab_state.hub_status_scan_generation;
        let now = Instant::now();

        for path in all_paths {
            let repo_id = if let Some(entry) = self.hub_repo_entry_for_path(&path) {
                if entry.origin.is_remote() && self.bundle_for_origin(&entry.origin).is_none() {
                    continue;
                }
                entry.id
            } else {
                let host = &self.host;
                self.tab_state
                    .workspaces
                    .ensure_repository_with(&path, |p| host.normalize_path(p))
            };
            let outcome = self.sync_registry.enqueue_background(
                repo_id,
                path.clone(),
                None,
                sync_registry::SyncTrigger::HubBatch,
                Some(generation),
            );
            if matches!(
                outcome,
                sync_registry::EnqueueOutcome::Queued
                    | sync_registry::EnqueueOutcome::UpgradedPending
            ) {
                self.tab_state
                    .hub_repo_statuses
                    .insert(path, (ui::HubRepoBadgeState::Loading, now));
            }
        }
        self.pump_background_fetch_queue(cx);
        cx.notify();
    }

    pub fn ensure_hub_repo_statuses(&mut self, force: bool, cx: &mut Context<Self>) {
        if !force && self.sync_registry.is_any_hub_batch_syncing() {
            return;
        }
        const HUB_STATUS_TTL: Duration = Duration::from_secs(15);
        const HUB_STATUS_SCAN_CONCURRENCY: usize = 2;
        const HUB_STATUS_INITIAL_DELAY: Duration = Duration::from_millis(200);

        let all_paths = self
            .tab_state
            .workspaces
            .hub_display_order_repository_paths();
        let active_set: HashSet<&Path> = all_paths.iter().map(PathBuf::as_path).collect();
        self.tab_state
            .hub_repo_statuses
            .retain(|path, _| active_set.contains(path.as_path()));
        self.tab_state
            .hub_batch_pull_states
            .retain(|path, _| active_set.contains(path.as_path()));

        let target_paths = if force {
            all_paths
        } else {
            self.tab_state.workspaces.visible_hub_repository_paths()
        };

        let now = Instant::now();
        let default_origin = self.default_origin();
        let mut to_scan = Vec::new();
        for path in target_paths {
            let needs_scan = match self.tab_state.hub_repo_statuses.get(&path) {
                None => true,
                Some((ui::HubRepoBadgeState::Loading, _)) => force,
                Some((ui::HubRepoBadgeState::Loaded(_), updated_at)) => {
                    force || now.saturating_duration_since(*updated_at) >= HUB_STATUS_TTL
                }
            };
            if needs_scan {
                let origin = self
                    .hub_repo_entry_for_path(&path)
                    .map(|entry| entry.origin)
                    .unwrap_or_else(|| default_origin.clone());
                if let Some(bundle) = self.bundle_for_origin(&origin) {
                    to_scan.push((path, bundle));
                }
            }
        }

        if to_scan.is_empty() {
            return;
        }

        if force {
            self.tab_state.hub_status_scan_generation =
                self.tab_state.hub_status_scan_generation.wrapping_add(1);
        }
        let generation = self.tab_state.hub_status_scan_generation;

        for (path, _) in &to_scan {
            self.tab_state
                .hub_repo_statuses
                .insert(path.clone(), (ui::HubRepoBadgeState::Loading, now));
        }
        if force {
            cx.notify();
        }

        let initial_delay = (!force && !cfg!(any(test, feature = "test-support")))
            .then_some(HUB_STATUS_INITIAL_DELAY);
        self.tab_state.hub_status_scan_task = Some(cx.spawn(async move |this, cx| {
            if let Some(delay) = initial_delay {
                cx.background_executor().timer(delay).await;
            }
            for chunk in to_scan.chunks(HUB_STATUS_SCAN_CONCURRENCY) {
                let futures = chunk.iter().cloned().map(|(path, bundle)| async move {
                    let status = bundle
                        .read
                        .inspect_repo_badge_status(path.clone())
                        .await
                        .ok();
                    (path, status)
                });
                let results = futures::future::join_all(futures).await;
                let completed_at = Instant::now();
                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.tab_state.hub_status_scan_generation != generation {
                            return false;
                        }
                        for (path, status) in results {
                            if let Some(status) = status {
                                app.tab_state.hub_repo_statuses.insert(
                                    path,
                                    (ui::HubRepoBadgeState::Loaded(status), completed_at),
                                );
                            } else {
                                app.tab_state.hub_repo_statuses.remove(&path);
                            }
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    return;
                }
            }
            let _ = this.update(cx, |app, cx| {
                if app.tab_state.hub_status_scan_generation == generation {
                    app.tab_state.hub_status_scan_task = None;
                    cx.notify();
                }
            });
        }));
    }

    pub fn batch_pull_workspace(
        &mut self,
        workspace_id: &str,
        strategy: githunk_core::BatchPullStrategy,
        cx: &mut Context<Self>,
    ) {
        const BATCH_PULL_CONCURRENCY: usize = 3;

        if self
            .tab_state
            .hub_batch_pull_tasks
            .contains_key(workspace_id)
        {
            return;
        }
        let Some(repos) = self
            .tab_state
            .workspaces
            .get(workspace_id)
            .map(|ws| self.tab_state.workspaces.workspace_repo_paths(ws))
        else {
            return;
        };
        let default_origin = self.default_origin();
        let pull_targets: Vec<(PathBuf, std::rc::Rc<githunk_backend::RepoServiceBundle>)> = repos
            .into_iter()
            .filter_map(|path| {
                let origin = self
                    .hub_repo_entry_for_path(&path)
                    .map(|entry| entry.origin)
                    .unwrap_or_else(|| default_origin.clone());
                self.bundle_for_origin(&origin).map(|bundle| (path, bundle))
            })
            .collect();
        if pull_targets.is_empty() {
            return;
        }

        for (path, _) in &pull_targets {
            self.tab_state
                .hub_batch_pull_states
                .insert(path.clone(), ui::HubBatchPullState::Queued);
        }
        cx.notify();

        let ws_id = workspace_id.to_owned();
        let ws_id_for_task = ws_id.clone();

        let task = cx.spawn(async move |this, cx| {
            for chunk in pull_targets.chunks(BATCH_PULL_CONCURRENCY) {
                let chunk_targets: Vec<(PathBuf, std::rc::Rc<githunk_backend::RepoServiceBundle>)> =
                    chunk.to_vec();
                let _ = this.update(cx, |app, cx| {
                    for (path, _) in &chunk_targets {
                        app.tab_state
                            .hub_batch_pull_states
                            .insert(path.clone(), ui::HubBatchPullState::Pulling);
                    }
                    cx.notify();
                });

                let futures = chunk_targets.into_iter().map(|(path, bundle)| async move {
                    let res = bundle
                        .write
                        .batch_pull_repository(path.clone(), strategy)
                        .await
                        .ok();
                    (path, res)
                });
                let results = futures::future::join_all(futures).await;
                let completed_at = Instant::now();
                let _ = this.update(cx, |app, cx| {
                    for (path, res) in results {
                        if let Some((outcome, badge_status)) = res {
                            app.tab_state
                                .hub_batch_pull_states
                                .insert(path.clone(), ui::HubBatchPullState::Done(outcome));
                            app.tab_state.hub_repo_statuses.insert(
                                path,
                                (ui::HubRepoBadgeState::Loaded(badge_status), completed_at),
                            );
                        }
                    }
                    cx.notify();
                });
            }
            let _ = this.update(cx, |app, cx| {
                app.tab_state.hub_batch_pull_tasks.remove(&ws_id_for_task);
                cx.notify();
            });
        });

        self.tab_state.hub_batch_pull_tasks.insert(ws_id, task);
    }
}
