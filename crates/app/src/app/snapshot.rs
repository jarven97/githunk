use super::*;

#[derive(Clone, Copy)]
struct AutoRefreshProbe {
    watcher_active: bool,
    prev_git_stamp: Option<u64>,
    prev_meta_stamp: Option<u64>,
}

enum RefreshSnapshotOutcome {
    Unchanged {
        git_stamp: Option<u64>,
        meta_stamp: Option<u64>,
    },
    Snapshot {
        snapshot: Box<RepoSnapshot>,
        git_stamp: Option<u64>,
        meta_stamp: Option<u64>,
        queue_ms: u64,
        lock_ms: u64,
        stamp_ms: u64,
        timings: githunk_git_core::SnapshotRefreshTimings,
    },
}

impl GitHunk {
    pub(crate) fn start_repository_load(
        &mut self,
        id: u64,
        path: PathBuf,
        report_error: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(existing_tab) = self.repository_tab(id, cx) else {
            return;
        };
        if !self.tab_state.pending_repositories.insert(path.clone()) {
            return;
        }
        let generation = existing_tab.read(cx).generation;
        let parent_stack = existing_tab.read(cx).parent_stack.clone();
        let started = Instant::now();
        let cancel = self.reset_tab_cancel_token(id);
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let fast_path = path.clone();
            let cancel_worker = cancel.clone();
            let Some(Some(fast)) =
                run_git_task(cx, githunk_executor::GitExecutorPool::RepoLoad, move || {
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    let missing_err = || {
                        matches!(
                            std::fs::metadata(&fast_path),
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound
                        )
                    };
                    let result = match githunk_git_core::resolve_repository_target(&fast_path) {
                        Ok(resolved) => {
                            githunk_git_core::load_snapshot_head_only(&resolved.active_worktree)
                                .map(|snapshot| (resolved, snapshot))
                                .map_err(|error| (error.to_string(), missing_err()))
                        }
                        Err(error) => Err((error.to_string(), missing_err())),
                    };
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    Some(result)
                })
                .await
            else {
                app.update(cx, |app, _| {
                    app.tab_state.pending_repositories.remove(&path);
                });
                return;
            };
            app.update(cx, |app, cx| {
                let stale = cancel.is_cancelled()
                    || app
                        .repository_tab(id, cx)
                        .is_none_or(|tab| tab.read(cx).generation != generation);
                if stale {
                    app.tab_state.pending_repositories.remove(&path);
                    return;
                }
                match fast {
                    Ok((resolved, mut snapshot)) => {
                        let already_confirmed = app
                            .repository_tab(id, cx)
                            .is_some_and(|tab| tab.read(cx).session_confirmed);
                        let existing = (!already_confirmed && parent_stack.is_empty())
                            .then(|| {
                                app.repository_tabs().find(|tab| {
                                    let tab_ref = tab.read(cx);
                                    tab_ref.id != id
                                        && tab_ref.owns_worktree(&resolved.root_work_dir)
                                })
                            })
                            .flatten();
                        if let Some(existing) = existing {
                            let existing_id = existing.read(cx).id;
                            let (is_parked, still_loading) = {
                                let state = existing.read(cx);
                                (
                                    state.snapshot.is_none()
                                        && app.tab_state.restored_tabs.contains(&existing_id),
                                    state.loading && state.snapshot.is_none(),
                                )
                            };
                            if let Some(placeholder_index) =
                                app.app_tab_index(AppTabId::Repository(id))
                            {
                                app.close_tab(placeholder_index, cx);
                            }
                            if is_parked {
                                existing.update(cx, |tab, _| {
                                    tab.prepare_for_unpark_target(
                                        resolved.active_worktree.clone(),
                                        resolved.parent_stack.clone(),
                                    );
                                });
                                if report_error
                                    && let Some(index) =
                                        app.app_tab_index(AppTabId::Repository(existing_id))
                                {
                                    app.activate_app_tab(index, cx);
                                }
                            } else {
                                if report_error
                                    && let Some(index) =
                                        app.app_tab_index(AppTabId::Repository(existing_id))
                                {
                                    app.activate_app_tab(index, cx);
                                }
                                if !still_loading {
                                    if resolved.parent_stack.is_empty() {
                                        app.switch_worktree(
                                            existing_id,
                                            resolved.active_worktree,
                                            cx,
                                        );
                                    } else {
                                        app.switch_view(
                                            existing_id,
                                            resolved.active_worktree,
                                            resolved.parent_stack,
                                            cx,
                                        );
                                    }
                                }
                            }
                            app.tab_state.pending_repositories.remove(&path);
                            return;
                        }
                        if !already_confirmed
                            && parent_stack.is_empty()
                            && let Some(tab) = app.repository_tab(id, cx)
                        {
                            tab.update(cx, |tab, _| {
                                tab.set_resolved_root(resolved.root_work_dir.clone());
                            });
                        }
                        if !parent_stack.is_empty() {
                            snapshot.context.parent_stack = parent_stack;
                        } else if !resolved.parent_stack.is_empty() {
                            snapshot.context.parent_stack = resolved.parent_stack;
                        }
                        app_log::timed(
                            "repo",
                            "snapshot-head",
                            format!(
                                "{} (branch={}, remotes={})",
                                snapshot.context.work_dir.display(),
                                snapshot.branch,
                                snapshot.remotes.len()
                            ),
                            started,
                        );
                        app.paint_repository_tab(id, &path, snapshot, cx);
                    }
                    Err((error, missing)) => {
                        app_log::timed_level(
                            app_log::AppLogLevel::Error,
                            "repo",
                            "snapshot-fast",
                            format!("{}: {error}", path.display()),
                            started,
                        );
                        app.tab_state.pending_repositories.remove(&path);
                        let error = error.to_string();
                        app.fail_repository_load(id, &path, &error, missing, report_error, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Puts a tab on screen from the refs alone and starts its history.
    ///
    /// The refs-only snapshot is also parked for the working-tree half, so that
    /// read can start from it later without opening the repository and walking
    /// its refs a second time. It is parked before the history request is made:
    /// a history page that came back before the snapshot was recorded would
    /// otherwise leave the tab waiting for a working tree that never starts.
    pub(crate) fn paint_repository_tab(
        &mut self,
        id: u64,
        path: &Path,
        snapshot: RepoSnapshot,
        cx: &mut Context<Self>,
    ) {
        let existing = snapshot
            .context
            .parent_stack
            .is_empty()
            .then(|| {
                self.repository_tabs().find(|tab| {
                    let tab = tab.read(cx);
                    tab.id != id && tab.owns_repository(&snapshot.context.common_dir)
                })
            })
            .flatten();
        if let Some(existing) = existing {
            let existing_id = existing.read(cx).id;
            if let Some(placeholder_index) = self.app_tab_index(AppTabId::Repository(id)) {
                self.close_tab(placeholder_index, cx);
            }
            if let Some(index) = self.app_tab_index(AppTabId::Repository(existing_id)) {
                self.activate_app_tab(index, cx);
            }
            self.switch_worktree(existing_id, snapshot.context.work_dir, cx);
            self.tab_state.pending_repositories.remove(path);
            return;
        }
        let Some(tab) = self.repository_tab(id, cx) else {
            self.tab_state.pending_repositories.remove(path);
            return;
        };
        let carry = snapshot.clone();
        if tab.read(cx).last_active_seq == 0 {
            self.tab_state.tab_activation_seq += 1;
            let seq = self.tab_state.tab_activation_seq;
            tab.update(cx, |tab, _| tab.last_active_seq = seq);
        }
        tab.update(cx, |tab, cx| {
            tab.apply_head_only_snapshot(snapshot);
            cx.notify();
        });
        if self.active_tab().is_some_and(|active| active == tab)
            && tab.read(cx).center_view() == CenterView::FilePreview
            && tab.read(cx).file_preview().is_none()
            && let Some(preview_path) = tab.read(cx).file_preview_path().map(Path::to_path_buf)
        {
            self.open_repo_file(preview_path, cx);
        }
        if self.active_sidebar_panel == settings::SidebarPanel::FileTree
            && !tab.read(cx).is_sidebar_collapsed()
            && !tab.read(cx).repo_files_loaded()
            && !tab.read(cx).repo_files_loading()
        {
            self.load_repo_files(tab.clone(), cx);
        }
        // Start the working-tree status scan in parallel with the initial
        // history load so uncommitted changes (and the graph's WIP row) land
        // as early as possible instead of waiting behind `history-first-page`.
        self.start_working_tree_load(id, carry.clone(), cx);
        self.tab_state
            .deferred_working_tree
            .insert(id, carry.clone());
        // Sidebar refs and the file watcher wait until the graph's first page
        // is on screen. When history is already loaded, start them right away.
        if !self.load_history(tab, cx) {
            self.tab_state.deferred_working_tree.remove(&id);
            self.start_deferred_background_loads(id, carry, cx);
        }
        self.enforce_warm_repository_budget(cx);
        self.sync_recent_repositories(cx);
        cx.notify();
    }

    /// Reads the working-tree half of a tab that is already showing its graph.
    pub(crate) fn start_working_tree_load(
        &mut self,
        id: u64,
        snapshot: RepoSnapshot,
        cx: &mut Context<Self>,
    ) {
        let Some(existing_tab) = self.repository_tab(id, cx) else {
            self.tab_state
                .pending_repositories
                .remove(&snapshot.context.work_dir);
            return;
        };
        let generation = existing_tab.read(cx).generation;
        let started = Instant::now();
        let path = snapshot.context.work_dir.clone();
        let common_dir = snapshot.context.common_dir.clone();
        let scan_other_worktrees = self.active_sidebar_panel == settings::SidebarPanel::Worktrees;
        let cancel = self.tab_cancel_token(id);
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let full_path = path.clone();
            let cancel_worker = cancel.clone();
            let Some(Some(full)) =
                run_git_task(cx, githunk_executor::GitExecutorPool::RepoLoad, move || {
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    let output =
                        githunk_executor::MutationGate::global().with_read(&common_dir, || {
                            let result = load_working_tree_snapshot_with_options(
                                snapshot,
                                &cli,
                                scan_other_worktrees,
                            );
                            let stamps = result.as_ref().ok().map(|snap| {
                                (
                                    githunk_git_core::git_index_and_metadata_stamp(&snap.context),
                                    githunk_git_core::git_metadata_stamp(&snap.context),
                                )
                            });
                            (result, stamps)
                        });
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    Some(output)
                })
                .await
            else {
                app.update(cx, |app, _| {
                    app.tab_state.pending_repositories.remove(&full_path);
                });
                return;
            };
            let (full, stamps) = full;
            app.update(cx, |app, cx| {
                app.tab_state.pending_repositories.remove(&full_path);
                let stale = cancel.is_cancelled()
                    || app
                        .repository_tab(id, cx)
                        .is_none_or(|tab| tab.read(cx).generation != generation);
                if stale {
                    return;
                }
                let scan_elapsed = started.elapsed();
                app.record_worktree_scan_duration(scan_elapsed);
                match full {
                    Ok(snapshot) => {
                        app_log::timed(
                            "repo",
                            "working-tree-scan",
                            format!(
                                "{} (changes={}, stashes={}, worktrees={}, submodules={})",
                                snapshot.context.work_dir.display(),
                                snapshot.changes.len(),
                                snapshot.stashes.len(),
                                snapshot.worktrees.len(),
                                snapshot.submodules.len()
                            ),
                            started,
                        );
                        app.apply_working_tree_snapshot(id, snapshot, stamps, cx);
                    }
                    // The tab is already on screen with its graph; a working
                    // tree that cannot be read only costs it the change list.
                    Err(error) => {
                        app_log::timed_level(
                            app_log::AppLogLevel::Warn,
                            "repo",
                            "working-tree-scan",
                            format!("{}: {error}", full_path.display()),
                            started,
                        );
                        log::warn!(
                            "Could not read the working tree of {}: {error}",
                            full_path.display()
                        );
                        app.finish_working_tree_load(id, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Starts a deferred working-tree scan once the graph of that tab is up.
    pub(crate) fn after_history_first_page(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(snapshot) = self.tab_state.deferred_working_tree.remove(&id) else {
            return;
        };
        // The tab may have been switched to another worktree while its first
        // history page was in flight; reading that old checkout now would put
        // the wrong change list on screen.
        let still_current = self
            .repository_tab(id, cx)
            .is_some_and(|tab| tab.read(cx).active_worktree == snapshot.context.work_dir);
        if !still_current {
            self.tab_state
                .pending_repositories
                .remove(&snapshot.context.work_dir);
            return;
        }
        self.start_deferred_background_loads(id, snapshot, cx);
    }

    /// Launches local refs (`for-each-ref refs/heads`), remote/tag refs
    /// (`for-each-ref refs/remotes refs/tags`), and the file watcher once the
    /// graph's first page is already on screen.
    pub(crate) fn start_deferred_background_loads(
        &mut self,
        id: u64,
        snapshot: RepoSnapshot,
        cx: &mut Context<Self>,
    ) {
        let context = snapshot.context.clone();
        self.watch_active(cx);
        self.start_local_refs_load(id, context.clone(), cx);
        self.start_remote_and_tag_refs_load(id, context, cx);
    }

    fn start_local_refs_load(
        &mut self,
        id: u64,
        context: githunk_git_core::RepoContext,
        cx: &mut Context<Self>,
    ) {
        let Some(existing_tab) = self.repository_tab(id, cx) else {
            return;
        };
        let generation = existing_tab.read(cx).generation;
        let started = Instant::now();
        let work_dir = context.work_dir.clone();
        let cancel = self.tab_cancel_token(id);
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let cancel_worker = cancel.clone();
            let Some(Some((result, stamps))) =
                run_git_task(cx, githunk_executor::GitExecutorPool::RepoLoad, move || {
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    let result = githunk_git_core::load_local_refs(&context, &cli);
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    let stamps = result.is_ok().then(|| {
                        (
                            githunk_git_core::git_index_and_metadata_stamp(&context),
                            githunk_git_core::git_metadata_stamp(&context),
                        )
                    });
                    Some((result, stamps))
                })
                .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                if cancel.is_cancelled() {
                    return;
                }
                let Some(tab) = app.repository_tab(id, cx) else {
                    return;
                };
                if tab.read(cx).generation != generation || tab.read(cx).active_worktree != work_dir
                {
                    return;
                }
                match result {
                    Ok(local) => {
                        app_log::timed(
                            "repo",
                            "refs-local",
                            format!("{} (branches={})", work_dir.display(), local.branches.len()),
                            started,
                        );
                        tab.update(cx, |tab, cx| {
                            tab.apply_local_refs(local);
                            if let Some((git_stamp, meta_stamp)) = stamps {
                                tab.last_git_stamp = git_stamp;
                                tab.last_git_meta_stamp = meta_stamp;
                            }
                            cx.notify();
                        });
                    }
                    Err(error) => {
                        app_log::timed_level(
                            app_log::AppLogLevel::Warn,
                            "repo",
                            "refs-local",
                            format!("{}: {error}", work_dir.display()),
                            started,
                        );
                        tab.update(cx, |tab, cx| {
                            tab.finish_local_refs_load();
                            cx.notify();
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_remote_and_tag_refs_load(
        &mut self,
        id: u64,
        context: githunk_git_core::RepoContext,
        cx: &mut Context<Self>,
    ) {
        let Some(existing_tab) = self.repository_tab(id, cx) else {
            return;
        };
        let generation = existing_tab.read(cx).generation;
        let started = Instant::now();
        let work_dir = context.work_dir.clone();
        let cancel = self.tab_cancel_token(id);
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let cancel_worker = cancel.clone();
            let Some(Some((result, stamps))) =
                run_git_task(cx, githunk_executor::GitExecutorPool::RepoLoad, move || {
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    let result = githunk_git_core::load_remote_and_tag_refs(&context, &cli);
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    let stamps = result.is_ok().then(|| {
                        (
                            githunk_git_core::git_index_and_metadata_stamp(&context),
                            githunk_git_core::git_metadata_stamp(&context),
                        )
                    });
                    Some((result, stamps))
                })
                .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                if cancel.is_cancelled() {
                    return;
                }
                let Some(tab) = app.repository_tab(id, cx) else {
                    return;
                };
                if tab.read(cx).generation != generation || tab.read(cx).active_worktree != work_dir
                {
                    return;
                }
                match result {
                    Ok(remote_tags) => {
                        app_log::timed(
                            "repo",
                            "refs-remote-tags",
                            format!(
                                "{} (remotes={}, tags={})",
                                work_dir.display(),
                                remote_tags.remote_branches.len(),
                                remote_tags.tags.len()
                            ),
                            started,
                        );
                        tab.update(cx, |tab, cx| {
                            tab.apply_remote_and_tag_refs(remote_tags);
                            if let Some((git_stamp, meta_stamp)) = stamps {
                                tab.last_git_stamp = git_stamp;
                                tab.last_git_meta_stamp = meta_stamp;
                            }
                            cx.notify();
                        });
                    }
                    Err(error) => {
                        app_log::timed_level(
                            app_log::AppLogLevel::Warn,
                            "repo",
                            "refs-remote-tags",
                            format!("{}: {error}", work_dir.display()),
                            started,
                        );
                        tab.update(cx, |tab, cx| {
                            tab.finish_remote_refs_load();
                            cx.notify();
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Fills in the working-tree half of a tab that is already on screen.
    pub(crate) fn apply_working_tree_snapshot(
        &mut self,
        id: u64,
        snapshot: RepoSnapshot,
        stamps: Option<(Option<u64>, Option<u64>)>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.repository_tab(id, cx) else {
            return;
        };
        // Reading a large checkout takes long enough that the tab can be
        // switched to another worktree in the meantime; that result describes
        // the checkout that is no longer shown.
        if tab.read(cx).active_worktree != snapshot.context.work_dir {
            return;
        }
        tab.update(cx, |tab, cx| {
            tab.merge_working_tree_snapshot(snapshot);
            if let Some((git_stamp, meta_stamp)) = stamps {
                tab.last_git_stamp = git_stamp;
                tab.last_git_meta_stamp = meta_stamp;
            }
            cx.notify();
        });
        self.dispatch_wip_relayout_if_needed(tab.clone(), cx);
        self.prefill_merge_commit_message_if_needed(&tab, false, cx);
        self.file_tree_diff.file_tree_revision = None;
        self.file_tree_diff.commit_file_tree_revision = None;
        self.sync_file_tree(cx);
        self.sync_commit_file_tree(cx);
        let first_conflict = tab
            .read(cx)
            .changes()
            .iter()
            .find(|c| c.is_conflict())
            .map(|c| c.path.clone());
        if let Some(first_path) = first_conflict
            && tab.read(cx).selected_path().is_none()
        {
            self.select_path(first_path, false, cx);
        } else {
            self.load_active_diff(tab.clone(), cx);
        }
        self.enforce_warm_repository_budget(cx);
        self.sync_recent_repositories(cx);
        cx.notify();
    }

    pub(crate) fn prefill_merge_commit_message_if_needed(
        &mut self,
        tab: &Entity<RepoTab>,
        had_merge: bool,
        cx: &mut Context<Self>,
    ) {
        let (should_fill, merge_msg_path, conflict_paths) = {
            let tab_ref = tab.read(cx);
            let should_fill = tab_ref.merge_head().is_some()
                && (!had_merge || tab_ref.commit_message().trim().is_empty());
            let merge_msg_path = tab_ref
                .snapshot
                .as_ref()
                .map(|s| s.context.git_dir.join("MERGE_MSG"));
            let conflict_paths: Vec<String> = if should_fill {
                tab_ref
                    .changes()
                    .iter()
                    .filter(|c| c.is_conflict())
                    .map(|c| c.path.display().to_string())
                    .collect()
            } else {
                Vec::new()
            };
            (should_fill, merge_msg_path, conflict_paths)
        };
        if !should_fill {
            return;
        }
        let Some(merge_msg_path) = merge_msg_path else {
            let message = format_merge_commit_message(None, &conflict_paths);
            tab.update(cx, |tab, cx| {
                tab.set_commit_message(message);
                cx.notify();
            });
            return;
        };
        let tab_weak = tab.downgrade();
        cx.spawn(async move |_, cx| {
            let merge_msg = cx
                .background_executor()
                .spawn(async move { std::fs::read_to_string(merge_msg_path).ok() })
                .await;
            let message = format_merge_commit_message(merge_msg.as_deref(), &conflict_paths);
            let _ = tab_weak.update(cx, |tab, cx| {
                if tab.merge_head().is_some()
                    && (!had_merge || tab.commit_message().trim().is_empty())
                {
                    tab.set_commit_message(message);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Releases the sidebar skeleton of a tab whose working tree failed to load.
    pub(crate) fn finish_working_tree_load(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(tab) = self.repository_tab(id, cx) {
            tab.update(cx, |tab, cx| {
                tab.finish_working_tree_load();
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Drops the placeholder of a repository that could not be read.
    pub(crate) fn fail_repository_load(
        &mut self,
        id: u64,
        path: &Path,
        error: &str,
        missing: bool,
        report_error: bool,
        cx: &mut Context<Self>,
    ) {
        log::warn!("Could not load repository {}: {error}", path.display());
        // Closing the placeholder clears the last active repository. When
        // restoring a previous session (`!report_error`) for a directory that
        // still exists, keep it recorded; when the user explicitly tries to
        // open an invalid path (`report_error`) or the path is missing, never
        // keep it in recent repositories.
        let last_active = self.tab_state.last_active_repository.clone();
        if let Some(index) = self.app_tab_index(AppTabId::Repository(id)) {
            self.close_tab(index, cx);
        }
        if !missing && !report_error && self.tab_state.last_active_repository.is_none() {
            self.tab_state.last_active_repository = last_active;
        }
        if missing || report_error {
            self.tab_state.workspaces.remove_repository(path);
            if self.tab_state.last_active_repository.as_deref() == Some(path) {
                self.tab_state.last_active_repository = None;
            }
            self.save_workspaces(cx);
        }
        if report_error {
            let full_error = format!("{}: {error}", path.display());
            self.tab_state.open_error = Some(full_error.clone());
            if let Some(welcome_index) = self.app_tab_index(AppTabId::Hub) {
                self.activate_app_tab(welcome_index, cx);
            } else if let Some(active_tab) = self.active_tab() {
                let message = t!("hub.open_error", error = full_error).to_string();
                active_tab.update(cx, |tab, cx| {
                    tab.error = Some(message);
                    cx.notify();
                });
            } else {
                self.show_initial_hub(cx);
            }
        }
        if self.repository_tabs().next().is_none()
            && !matches!(
                self.active_app_tab().map(|tab| tab.id),
                Some(AppTabId::Settings | AppTabId::Activity)
            )
        {
            self.show_initial_hub(cx);
        }
        cx.notify();
    }

    pub(crate) fn refresh_tab(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let scan_other_worktrees = self.active_sidebar_panel == settings::SidebarPanel::Worktrees;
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

    pub(crate) fn restart_auto_refresh_timer(&mut self, cx: &mut Context<Self>) {
        self.watcher.auto_refresh_generation = self.watcher.auto_refresh_generation.wrapping_add(1);
        let generation = self.watcher.auto_refresh_generation;
        if cfg!(test) {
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

    pub(crate) fn trigger_auto_refresh_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(interval_secs) = self
            .settings_form
            .settings
            .auto_refresh_interval_secs
            .filter(|&s| s > 0)
        else {
            return false;
        };
        let started_bg_fetch =
            self.schedule_due_background_fetches(u64::from(interval_secs), cx);
        let Some(tab) = self.active_tab() else {
            return started_bg_fetch;
        };
        let (idle, active_worktree, prev_git_stamp, prev_meta_stamp) = {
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
                tab_ref.active_worktree.clone(),
                tab_ref.last_git_stamp,
                tab_ref.last_git_meta_stamp,
            )
        };
        if !idle {
            return started_bg_fetch;
        }
        let scan_other_worktrees = self.active_sidebar_panel == settings::SidebarPanel::Worktrees;
        let watcher_active = self.watcher._watcher.is_some()
            && self.watcher.watched_worktree.as_deref() == Some(active_worktree.as_path());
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
            Some(AutoRefreshProbe {
                watcher_active,
                prev_git_stamp,
                prev_meta_stamp,
            }),
        );
        true
    }

    /// Incremental refresh driven by a watcher event or on-demand sidebar
    /// panel switch, avoiding full scans when only a subset of the repo changed.
    pub(crate) fn refresh_tab_scoped(
        &mut self,
        tab: Entity<RepoTab>,
        scope: githunk_git_core::WatchScope,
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

    /// Explicit user-triggered local refresh (e.g. Changed Files panel):
    /// reloads the local snapshot, commit graph history, and repo file tree.
    /// Silent background refresh that keeps diff scroll/fold state and avoids
    /// disrupting active user focus.
    pub(super) fn refresh_tab_silent(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        self.refresh_tab_with_options(
            tab, cx, false, true, false, None, false, false, false, None,
        );
    }

    pub(crate) fn refresh_tab_manual(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        if tab.read(cx).repo_files_loaded() && !tab.read(cx).repo_files_loading() {
            self.load_repo_files(tab.clone(), cx);
        }
        self.refresh_tab_with_options(tab, cx, true, false, true, None, true, true, true, None);
    }

    /// Schedules non-interactive background fetches for open, non-parked,
    /// non-submodule tabs whose persistent `last_fetched_at` is due.
    fn schedule_due_background_fetches(
        &mut self,
        interval_secs: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        let now_unix = sync_registry::now_unix_secs();
        let candidates: Vec<(PathBuf, githunk_git_core::RepoContext)> = self
            .repository_tabs()
            .filter_map(|tab| {
                let t = tab.read(cx);
                if !t.parent_stack.is_empty()
                    || self.tab_state.restored_tabs.contains(&t.id)
                    || t.loading
                    || t.refreshing
                    || t.busy.is_some()
                {
                    return None;
                }
                let snapshot = t.snapshot.as_ref()?;
                if snapshot.remotes.is_empty() {
                    return None;
                }
                Some((t.root_repo_path.clone(), snapshot.context.clone()))
            })
            .collect();

        let mut seen_repo_ids = HashSet::new();
        let mut started_any = false;
        for (root_repo_path, context) in candidates {
            let repo_id = self.tab_state.workspaces.ensure_repository(&root_repo_path);
            if !seen_repo_ids.insert(repo_id.clone()) {
                continue;
            }
            if !self
                .tab_state
                .workspaces
                .is_fetch_due(&repo_id, now_unix, interval_secs)
            {
                continue;
            }
            if self
                .sync_registry
                .try_begin(&repo_id, sync_registry::SyncTrigger::Auto)
                != sync_registry::SyncBeginOutcome::Started
            {
                continue;
            }
            started_any = true;
            let cli = self.cli.clone();
            let app = cx.entity();
            let started = Instant::now();
            cx.spawn(async move |_, cx| {
                let result = run_git_task(
                    cx,
                    githunk_executor::GitExecutorPool::DiffAndMetadata,
                    move || {
                        githunk_executor::MutationGate::global().with_write(
                            &context.common_dir,
                            || githunk_git_core::fetch_all_background(&cli, &context),
                        )
                    },
                )
                .await;

                app.update(cx, |app, cx| {
                    let err_msg = match &result {
                        Some(Ok(())) => None,
                        Some(Err(e)) => Some(e.to_string()),
                        None => Some("background fetch cancelled".to_owned()),
                    };
                    let final_trigger = app.sync_registry.finish(&repo_id, err_msg.clone());
                    let promoted_to_manual =
                        final_trigger == Some(sync_registry::SyncTrigger::Manual);

                    if matches!(result, Some(Ok(()))) {
                        app_log::timed(
                            "git",
                            "auto-fetch-all",
                            root_repo_path.display().to_string(),
                            started,
                        );
                        app.tab_state.workspaces.record_fetch_timestamp(
                            &repo_id,
                            sync_registry::now_unix_secs(),
                        );
                        app.schedule_workspaces_save(cx);
                        app.refresh_hub_repo_badge_for_path(root_repo_path.clone(), cx);
                        app.suppress_watcher_after_internal_op();
                    } else if let Some(err) = &err_msg {
                        app_log::warn(
                            "git",
                            "auto-fetch-all",
                            format!("{}: {err}", root_repo_path.display()),
                        );
                    }

                    let matching_tabs: Vec<Entity<RepoTab>> = app
                        .repository_tabs()
                        .filter(|tab| {
                            let t = tab.read(cx);
                            t.parent_stack.is_empty()
                                && !app.tab_state.restored_tabs.contains(&t.id)
                                && app
                                    .tab_state
                                    .workspaces
                                    .repo_id_for_path(&t.root_repo_path)
                                    == Some(repo_id.as_str())
                        })
                        .collect();

                    for tab in matching_tabs {
                        if promoted_to_manual {
                            let mut keep_messages = false;
                            tab.update(cx, |t, cx| {
                                t.refreshing = false;
                                t.manual_refreshing = false;
                                t.busy = None;
                                if let Some(err) = &err_msg {
                                    t.error = Some(err.clone());
                                    keep_messages = true;
                                }
                                cx.notify();
                            });
                            if tab.read(cx).repo_files_loaded()
                                && !tab.read(cx).repo_files_loading()
                            {
                                app.load_repo_files(tab.clone(), cx);
                            }
                            app.refresh_tab_with_options(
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
                        } else if matches!(result, Some(Ok(()))) {
                            let idle = {
                                let t = tab.read(cx);
                                t.snapshot.is_some()
                                    && !t.loading
                                    && !t.refreshing
                                    && t.busy.is_none()
                            };
                            if idle {
                                app.refresh_tab_with_options(
                                    tab, cx, false, true, false, None, false, false, false, None,
                                );
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        started_any
    }

    /// Top-right toolbar refresh button & `Cmd+R`: syncs remote tracking
    /// branches (`git fetch --all --prune --no-prune-tags`) when remotes are
    /// configured, then reloads the local snapshot, commit graph, and file tree
    /// (matching GitKraken / GitComet refresh behavior).
    pub(crate) fn refresh_tab_with_fetch(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some((id, context, worktree, root_repo_path, is_submodule_view, has_remotes)) = tab
            .update(cx, |tab, _| {
                if tab.busy.is_some() || tab.refreshing {
                    return None;
                }
                let snapshot = tab.snapshot.as_ref()?;
                Some((
                    tab.id,
                    snapshot.context.clone(),
                    tab.active_worktree.clone(),
                    tab.root_repo_path.clone(),
                    !tab.parent_stack.is_empty(),
                    !snapshot.remotes.is_empty(),
                ))
            })
        else {
            return;
        };

        if !has_remotes {
            self.refresh_tab_manual(tab, cx);
            return;
        }

        // Submodule views stay isolated from the parent repository's sync registry.
        let tracked_repo_id = if !is_submodule_view {
            let repo_id = self.tab_state.workspaces.ensure_repository(&root_repo_path);
            match self
                .sync_registry
                .try_begin(&repo_id, sync_registry::SyncTrigger::Manual)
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
                sync_registry::SyncBeginOutcome::Started => Some(repo_id),
            }
        } else {
            None
        };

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
        let cli = self.cli.clone();
        githunk_git_core::oplog::repo_action(&worktree, "git-op", "refresh-fetch-all");
        let app = cx.entity();
        git_ops::spawn_log_refresh_while_busy(id, operation_generation, app.clone(), cx);

        cx.spawn(async move |_, cx| {
            let result = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || {
                    githunk_executor::MutationGate::global().with_write(&context.common_dir, || {
                        githunk_git_core::fetch_all(&cli, &context)
                    })
                },
            )
            .await;

            app.update(cx, |app, cx| {
                let err_for_registry = match &result {
                    Some(Ok(())) => None,
                    Some(Err(e)) => Some(e.to_string()),
                    None => Some("fetch cancelled".to_owned()),
                };
                if let Some(repo_id) = &tracked_repo_id {
                    app.sync_registry.finish(repo_id, err_for_registry);
                    if matches!(result, Some(Ok(()))) {
                        app.tab_state.workspaces.record_fetch_timestamp(
                            repo_id,
                            sync_registry::now_unix_secs(),
                        );
                        app.schedule_workspaces_save(cx);
                        app.refresh_hub_repo_badge_for_path(root_repo_path.clone(), cx);
                    }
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
                            tab.error = Some(error.to_string());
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
    pub(crate) fn refresh_tab_after_failure(
        &mut self,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) {
        let scan_other_worktrees = self.active_sidebar_panel == settings::SidebarPanel::Worktrees;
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

    pub(crate) fn refresh_tab_inner(
        &mut self,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
        invalidate_generation: bool,
        keep_messages: bool,
        force_history_reload: bool,
    ) {
        let scan_other_worktrees = self.active_sidebar_panel == settings::SidebarPanel::Worktrees;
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
    fn refresh_tab_with_options(
        &mut self,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
        invalidate_generation: bool,
        keep_messages: bool,
        force_history_reload: bool,
        scope: Option<githunk_git_core::WatchScope>,
        scan_other_worktrees: bool,
        show_progress: bool,
        enforce_min_spin: bool,
        auto_refresh_probe: Option<AutoRefreshProbe>,
    ) {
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
        let cli = self.cli.clone();
        let refresh_slot = self
            .git_slots
            .refresh_snapshot
            .entry(id)
            .or_default()
            .clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            const MIN_REFRESH_SPIN: Duration = Duration::from_millis(350);
            let cancel_worker = cancel.clone();
            let Some(maybe_result) = run_git_latest(
                cx,
                githunk_executor::GitExecutorPool::RepoLoad,
                &refresh_slot,
                move || {
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    let queue_ms = started.elapsed().as_millis() as u64;
                    // Always gate on the active repository's own `common_dir` rather
                    // than `tab.common_dir`: submodules have an independent git dir
                    // under `.git/modules/...` and must not block on a parent repo
                    // mutation (such as a long-running `git commit` hook).
                    let has_live_snapshot = previous_snapshot
                        .as_ref()
                        .is_some_and(|prev| prev.context.work_dir == path);
                    let gate_dir = if let Some(prev) = previous_snapshot.as_ref()
                        && prev.context.work_dir == path
                    {
                        prev.context.common_dir.clone()
                    } else {
                        githunk_git_core::RepoContext::open(&path)
                            .map(|ctx| ctx.common_dir)
                            .unwrap_or_else(|_| path.clone())
                    };
                    let lock_started = Instant::now();
                    let run_refresh = || {
                        let lock_ms = lock_started.elapsed().as_millis() as u64;
                        let mut stamp_ms = 0u64;
                        let mut effective_scope = scope;
                        if let (Some(probe), Some(prev)) =
                            (auto_refresh_probe, previous_snapshot.as_ref())
                            && prev.context.work_dir == path
                        {
                            let stamp_started = Instant::now();
                            let current_meta_stamp =
                                githunk_git_core::git_metadata_stamp(&prev.context);
                            let current_git_stamp =
                                githunk_git_core::git_index_and_metadata_stamp(&prev.context);
                            stamp_ms += stamp_started.elapsed().as_millis() as u64;
                            if probe.watcher_active
                                && probe.prev_git_stamp.is_some()
                                && current_git_stamp == probe.prev_git_stamp
                            {
                                return Ok::<
                                    RefreshSnapshotOutcome,
                                    githunk_git_core::SnapshotError,
                                >(
                                    RefreshSnapshotOutcome::Unchanged {
                                        git_stamp: current_git_stamp,
                                        meta_stamp: current_meta_stamp,
                                    },
                                );
                            }
                            if !scan_other_worktrees
                                && probe.prev_meta_stamp.is_some()
                                && current_meta_stamp == probe.prev_meta_stamp
                            {
                                effective_scope =
                                    Some(githunk_git_core::WatchScope::WORKTREE_FILES);
                            }
                        }
                        let (snapshot, timings) = match (previous_snapshot, effective_scope) {
                            (Some(prev), Some(watch_scope)) if prev.context.work_dir == path => {
                                githunk_git_core::refresh_snapshot_scoped_with_timings(
                                    &prev,
                                    watch_scope,
                                    scan_other_worktrees,
                                    &cli,
                                )?
                            }
                            (Some(prev), None)
                                if !scan_other_worktrees && prev.context.work_dir == path =>
                            {
                                githunk_git_core::refresh_snapshot_scoped_with_timings(
                                    &prev,
                                    githunk_git_core::WatchScope::ALL,
                                    false,
                                    &cli,
                                )?
                            }
                            _ => githunk_git_core::load_snapshot_with_parents_with_timings(
                                &path,
                                parent_stack,
                                &cli,
                            )?,
                        };
                        let post_stamp_started = Instant::now();
                        let git_stamp =
                            githunk_git_core::git_index_and_metadata_stamp(&snapshot.context);
                        let meta_stamp = githunk_git_core::git_metadata_stamp(&snapshot.context);
                        stamp_ms += post_stamp_started.elapsed().as_millis() as u64;
                        Ok(RefreshSnapshotOutcome::Snapshot {
                            snapshot: Box::new(snapshot),
                            git_stamp,
                            meta_stamp,
                            queue_ms,
                            lock_ms,
                            stamp_ms,
                            timings,
                        })
                    };
                    let output = if has_live_snapshot && !invalidate_generation && !show_progress {
                        // Avoid parking a RepoLoad worker thread behind a long-running
                        // write (e.g. pre-commit hooks) during silent watcher/background
                        // probes when we already have a snapshot on screen; explicit
                        // refreshes (after branch switch, commit, or manual refresh)
                        // wait on `with_read` so they are never silently dropped.
                        githunk_executor::MutationGate::global()
                            .try_with_read(&gate_dir, run_refresh)
                    } else {
                        Some(
                            githunk_executor::MutationGate::global()
                                .with_read(&gate_dir, run_refresh),
                        )
                    };
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    output
                },
            )
            .await
            else {
                return;
            };
            let Some(result) = maybe_result else {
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
                if let Ok(RefreshSnapshotOutcome::Unchanged {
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
                let mut refreshed_common_dir = None;
                let mut had_conflicts = false;
                let mut had_merge = false;
                let mut should_notify = show_progress;
                current.update(cx, |tab, cx| {
                    if tab.generation != generation {
                        cx.notify();
                        return;
                    }
                    applied = true;
                    had_conflicts = tab.changes().iter().any(|c| c.is_conflict());
                    had_merge = tab.merge_head().is_some();
                    if remaining_spin.is_none() {
                        tab.refreshing = false;
                        tab.manual_refreshing = false;
                    }
                    match result {
                        Ok(RefreshSnapshotOutcome::Snapshot {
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
                                refreshed_common_dir = Some(snapshot.context.common_dir.clone());
                                tab.apply_snapshot(snapshot);
                            }
                        }
                        Ok(RefreshSnapshotOutcome::Unchanged { .. }) => unreachable!(),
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
                if applied && unchanged_snapshot {
                    if scope
                        .is_none_or(|s| s.intersects(githunk_git_core::WatchScope::WORKTREE_FILES))
                    {
                        app.record_worktree_scan_duration(started.elapsed());
                    }
                    let reload_worktree_diff = scope
                        .is_none_or(|s| s.intersects(githunk_git_core::WatchScope::WORKTREE_FILES))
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
                } else if applied {
                    if scope
                        .is_none_or(|s| s.intersects(githunk_git_core::WatchScope::WORKTREE_FILES))
                    {
                        app.record_worktree_scan_duration(started.elapsed());
                    }
                    app.watch_active(cx);
                    app.prefill_merge_commit_message_if_needed(&current, had_merge, cx);
                    app.file_tree_diff.file_tree_revision = None;
                    app.sync_file_tree(cx);
                    app.sync_commit_file_tree(cx);
                    let first_conflict = current
                        .read(cx)
                        .changes()
                        .iter()
                        .find(|c| c.is_conflict())
                        .map(|c| c.path.clone());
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

    pub(crate) fn suppress_watcher_after_internal_op(&mut self) {
        self.watcher.watch_suppress_until = Some(Instant::now() + Duration::from_millis(750));
    }

    pub(crate) fn record_worktree_scan_duration(&mut self, elapsed: Duration) {
        self.watcher.last_worktree_scan_duration = elapsed;
        let cooldown_ms = (elapsed.as_millis() as u64)
            .saturating_mul(3)
            .clamp(300, 5_000);
        self.watcher.next_worktree_refresh_after =
            Some(Instant::now() + Duration::from_millis(cooldown_ms));
    }

    pub(crate) fn watch_active(&mut self, cx: &mut Context<Self>) {
        use futures::{FutureExt as _, StreamExt as _};

        let Some(path) = self.active_tab().and_then(|tab| {
            tab.read(cx)
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.context.work_dir.clone())
        }) else {
            self.watcher.watch_generation += 1;
            self.watcher._watcher = None;
            self.watcher.watch_task = None;
            self.watcher.watched_worktree = None;
            self.watcher.next_worktree_refresh_after = None;
            self.watcher.pending_worktree_refresh_scope = None;
            return;
        };
        if self.watcher.watched_worktree.as_ref() == Some(&path) && self.watcher._watcher.is_some()
        {
            return;
        }
        self.watcher.watch_generation += 1;
        let generation = self.watcher.watch_generation;
        let old_watcher = self.watcher._watcher.take();
        self.watcher.watch_task = None;
        self.watcher.watched_worktree = Some(path.clone());
        self.watcher.next_worktree_refresh_after = None;
        self.watcher.pending_worktree_refresh_scope = None;
        // Never spawn real OS FSEvents/notify watcher threads under GPUI's
        // deterministic `TestScheduler`: waking a local GPUI foreground task
        // from an external OS thread triggers a non-determinism panic/SIGABRT.
        if cfg!(test) {
            drop(old_watcher);
            return;
        }
        let app = cx.entity();
        self.watcher.watch_task = Some(cx.spawn(async move |_, cx| {
            let (tx, mut rx) = futures::channel::mpsc::unbounded::<WatchEvent>();
            let Some(watcher_result) =
                run_git_task(cx, githunk_executor::GitExecutorPool::RepoLoad, move || {
                    drop(old_watcher);
                    spawn_watcher_with_callback(vec![path], move |event| {
                        tx.unbounded_send(event).is_ok()
                    })
                })
                .await
            else {
                return;
            };
            let watcher = match watcher_result {
                Ok(watcher) => watcher,
                Err(error) => {
                    app_log::warn("repo", "watcher-init", error.to_string());
                    return;
                }
            };
            let attached = app.update(cx, |app_cx, _| {
                if app_cx.watcher.watch_generation != generation {
                    return false;
                }
                app_cx.watcher._watcher = Some(watcher);
                true
            });
            if !attached {
                return;
            }
            let mut pending_cooldown_wait: Option<Duration> = None;
            loop {
                // Pure event-driven wait when idle (0 timers, 0 main-thread wakeups).
                // Only arm a one-shot timer when a worktree-files refresh was
                // deferred by the adaptive scan cooldown.
                let first_event: Option<WatchEvent> =
                    if let Some(wait) = pending_cooldown_wait.take() {
                        let mut next_fut = rx.next().fuse();
                        let mut timer_fut = cx.background_executor().timer(wait).fuse();
                        futures::select_biased! {
                            ev = next_fut => {
                                let Some(ev) = ev else { break; };
                                Some(ev)
                            }
                            _ = timer_fut => None,
                        }
                    } else {
                        let Some(ev) = rx.next().await else {
                            break;
                        };
                        Some(ev)
                    };

                let mut incoming_scope = githunk_git_core::WatchScope::EMPTY;
                let mut failed_error = None;
                if let Some(ev) = first_event {
                    match ev {
                        WatchEvent::Changed(scope) => {
                            incoming_scope = incoming_scope.union(scope);
                        }
                        WatchEvent::Failed(error) => {
                            failed_error = Some(error);
                        }
                    }
                }
                if failed_error.is_none() {
                    while let Ok(ev) = rx.try_recv() {
                        match ev {
                            WatchEvent::Changed(scope) => {
                                incoming_scope = incoming_scope.union(scope);
                            }
                            WatchEvent::Failed(error) => {
                                failed_error = Some(error);
                                break;
                            }
                        }
                    }
                }

                let (running, changed_scope, retry_watcher, next_cooldown) =
                    app.update(cx, |app_cx, cx| {
                        if app_cx.watcher.watch_generation != generation {
                            return (false, githunk_git_core::WatchScope::EMPTY, false, None);
                        }
                        if let Some(error) = failed_error {
                            let message = t!("commit.file_watcher", error = error).to_string();
                            if let Some(tab) = app_cx.active_tab() {
                                tab.update(cx, |tab, _| tab.notice = Some(message));
                            }
                            app_cx.watcher._watcher = None;
                            app_cx.watcher.watched_worktree = None;
                            app_cx.watcher.pending_worktree_refresh_scope = None;
                            return (true, githunk_git_core::WatchScope::EMPTY, true, None);
                        }

                        let now = Instant::now();
                        let suppressed = app_cx
                            .watcher
                            .watch_suppress_until
                            .is_some_and(|until| now < until);
                        if !suppressed {
                            app_cx.watcher.watch_suppress_until = None;
                        }
                        if suppressed {
                            incoming_scope = githunk_git_core::WatchScope::EMPTY;
                        }
                        let cooldown_remaining = app_cx
                            .watcher
                            .next_worktree_refresh_after
                            .and_then(|until| until.checked_duration_since(now));
                        if !incoming_scope.is_empty() {
                            if incoming_scope.is_worktree_files_only()
                                && let Some(rem) = cooldown_remaining
                            {
                                let merged = app_cx
                                    .watcher
                                    .pending_worktree_refresh_scope
                                    .unwrap_or(githunk_git_core::WatchScope::EMPTY)
                                    .union(incoming_scope);
                                app_cx.watcher.pending_worktree_refresh_scope = Some(merged);
                                (true, githunk_git_core::WatchScope::EMPTY, false, Some(rem))
                            } else {
                                let pending = app_cx
                                    .watcher
                                    .pending_worktree_refresh_scope
                                    .take()
                                    .unwrap_or(githunk_git_core::WatchScope::EMPTY);
                                (true, incoming_scope.union(pending), false, None)
                            }
                        } else if cooldown_remaining.is_none()
                            && let Some(pending) =
                                app_cx.watcher.pending_worktree_refresh_scope.take()
                        {
                            (true, pending, false, None)
                        } else {
                            let rem = if app_cx.watcher.pending_worktree_refresh_scope.is_some() {
                                cooldown_remaining
                            } else {
                                None
                            };
                            (true, githunk_git_core::WatchScope::EMPTY, false, rem)
                        }
                    });
                if !running {
                    break;
                }
                pending_cooldown_wait = next_cooldown;
                if !changed_scope.is_empty() {
                    let keep_watching = app.update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
                            let path = tab.read(cx).active_worktree.display().to_string();
                            app_log::info(
                                "watcher",
                                "repo-changed",
                                format!("{path} ({changed_scope:?})"),
                            );
                            let scan_other_worktrees = app.active_sidebar_panel
                                == settings::SidebarPanel::Worktrees
                                && changed_scope
                                    .intersects(githunk_git_core::WatchScope::WORKTREES_META);
                            app.refresh_tab_scoped(tab, changed_scope, scan_other_worktrees, cx);
                            true
                        } else {
                            false
                        }
                    });
                    if !keep_watching {
                        break;
                    }
                }
                if retry_watcher {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    app.update(cx, |app, cx| {
                        if app.watcher.watch_generation == generation {
                            app.watch_active(cx);
                        }
                    });
                    break;
                }
            }
        }));
    }
}

fn format_merge_commit_message(merge_msg: Option<&str>, conflict_paths: &[String]) -> String {
    let summary = merge_msg
        .and_then(|raw| {
            raw.lines()
                .map(str::trim)
                .find(|line| !line.is_empty() && !line.starts_with('#'))
        })
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| "Merge branch".to_owned());
    let description = if conflict_paths.is_empty() {
        String::new()
    } else {
        format!("Conflicts:\n{}", conflict_paths.join("\n"))
    };
    ui::join_commit_message(&summary, &description)
}

#[cfg(test)]
mod tests {
    use super::format_merge_commit_message;

    #[test]
    fn format_merge_commit_message_skips_comments_and_lists_conflicts() {
        let raw = "# comment\n\nMerge branch 'feature/x' into main\n# Conflicts:\n";
        let conflicts = vec!["src/a.rs".to_owned(), "src/b.rs".to_owned()];
        let msg = format_merge_commit_message(Some(raw), &conflicts);
        assert!(msg.starts_with("Merge branch 'feature/x' into main"));
        assert!(msg.contains("Conflicts:\nsrc/a.rs\nsrc/b.rs"));
    }

    #[test]
    fn format_merge_commit_message_falls_back_when_missing() {
        let msg = format_merge_commit_message(None, &[]);
        assert_eq!(msg, "Merge branch");
    }
}
