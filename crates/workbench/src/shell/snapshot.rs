use githunk_backend::{
    BackendError, RefreshSnapshotProbe, RefreshSnapshotRequest, RefreshSnapshotSmartOutcome,
};
use githunk_git_types::{RepoContext, WatchScope};
use githunk_logger::oplog;

use super::*;

impl AppShell {
    pub fn start_repository_load(
        &mut self,
        id: u64,
        path: PathBuf,
        report_error: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(existing_tab) = self.repository_tab(id, cx) else {
            return;
        };
        let (generation, origin, parent_stack) = {
            let tab_ref = existing_tab.read(cx);
            (
                tab_ref.generation,
                tab_ref.origin.clone(),
                tab_ref.parent_stack.clone(),
            )
        };
        let origin_key = origin.connection_key();
        let pending_key = (origin_key.clone(), path.clone());
        let existing_bundle = self.bundle_for_origin(&origin);
        let router = std::rc::Rc::clone(&self.services.router);
        if !self
            .tab_state
            .pending_repositories
            .insert(pending_key.clone())
        {
            return;
        }
        let started = Instant::now();
        let cancel = self.reset_tab_cancel_token(id);
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let fast_path = path.clone();
            let fast = if cancel.is_cancelled() {
                None
            } else {
                let bundle = match existing_bundle {
                    Some(bundle) => Ok(bundle),
                    None => {
                        let connect_fut = router.connect(origin.clone());
                        app.update(cx, |app, cx| {
                            app.sync_remote_connection_badge(cx);
                        });
                        let connected = connect_fut.await;
                        app.update(cx, |app, cx| {
                            app.sync_remote_connection_badge(cx);
                        });
                        connected
                    }
                };
                match bundle {
                    Ok(bundle) => {
                        if cancel.is_cancelled() {
                            None
                        } else {
                            match bundle.read.resolve_repository_target(fast_path).await {
                                Ok(resolved) => {
                                    if cancel.is_cancelled() {
                                        None
                                    } else {
                                        let res = bundle
                                            .read
                                            .load_snapshot_head_only(
                                                resolved.active_worktree.clone(),
                                            )
                                            .await
                                            .map(|snapshot| (resolved, snapshot))
                                            .map_err(|error| {
                                                let missing =
                                                    matches!(&error, BackendError::NotFound(_));
                                                (error.to_string(), missing)
                                            });
                                        Some(res)
                                    }
                                }
                                Err(error) => {
                                    let missing = matches!(&error, BackendError::NotFound(_));
                                    Some(Err((error.to_string(), missing)))
                                }
                            }
                        }
                    }
                    Err(error) => {
                        let missing = matches!(&error, BackendError::NotFound(_));
                        Some(Err((error.to_string(), missing)))
                    }
                }
            };
            let Some(fast) = fast else {
                app.update(cx, |app, _| {
                    app.tab_state.pending_repositories.remove(&pending_key);
                });
                return;
            };
            app.update(cx, |app, cx| {
                let stale = cancel.is_cancelled()
                    || app
                        .repository_tab(id, cx)
                        .is_none_or(|tab| tab.read(cx).generation != generation);
                if stale {
                    app.tab_state.pending_repositories.remove(&pending_key);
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
                                        && (tab_ref.owns_origin_and_worktree(
                                            &origin,
                                            &resolved.root_work_dir,
                                        ) || tab_ref.owns_origin_and_repository(
                                            &origin,
                                            &resolved.common_dir,
                                        ))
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
                            app.tab_state.pending_repositories.remove(&pending_key);
                            return;
                        }
                        if parent_stack.is_empty()
                            && let Some(tab) = app.repository_tab(id, cx)
                        {
                            let normalized_root =
                                app.normalize_path_for_origin(&origin, &resolved.root_work_dir);
                            let preferred_id = tab.read(cx).session_id.clone();
                            let host = Arc::clone(&app.host);
                            let canonical_id =
                                app.tab_state.workspaces.record_repository_with_origin(
                                    origin.clone(),
                                    &normalized_root,
                                    Some(&preferred_id),
                                    |p| {
                                        if origin.is_local() {
                                            host.normalize_path(p)
                                        } else {
                                            githunk_platform::normalize_lexical_path(p)
                                        }
                                    },
                                );
                            tab.update(cx, |tab, _| {
                                if !already_confirmed {
                                    tab.set_resolved_root(normalized_root);
                                }
                                tab.common_dir = Some(resolved.common_dir.clone());
                                tab.set_session_id(canonical_id);
                                tab.mark_session_confirmed();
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
                        app.tab_state.pending_repositories.remove(&pending_key);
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
    pub fn paint_repository_tab(
        &mut self,
        id: u64,
        path: &Path,
        snapshot: RepoSnapshot,
        cx: &mut Context<Self>,
    ) {
        let tab_origin = self
            .repository_tab(id, cx)
            .map(|tab| tab.read(cx).origin.clone())
            .unwrap_or_else(|| self.default_origin());
        let tab_origin_key = tab_origin.connection_key();
        let existing = snapshot
            .context
            .parent_stack
            .is_empty()
            .then(|| {
                self.repository_tabs().find(|tab| {
                    let tab = tab.read(cx);
                    tab.id != id
                        && tab.owns_origin_and_repository(&tab_origin, &snapshot.context.common_dir)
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
            self.tab_state
                .pending_repositories
                .remove(&(tab_origin_key, path.to_path_buf()));
            return;
        }
        let Some(tab) = self.repository_tab(id, cx) else {
            self.tab_state
                .pending_repositories
                .remove(&(tab_origin_key, path.to_path_buf()));
            return;
        };
        if snapshot.context.work_dir != path {
            self.tab_state
                .pending_repositories
                .remove(&(tab_origin_key.clone(), path.to_path_buf()));
            self.tab_state
                .pending_repositories
                .insert((tab_origin_key, snapshot.context.work_dir.clone()));
        }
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
        self.check_repo_git_lfs_on_open(tab.clone(), carry.context.work_dir.clone(), cx);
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
    pub fn start_working_tree_load(
        &mut self,
        id: u64,
        snapshot: RepoSnapshot,
        cx: &mut Context<Self>,
    ) {
        let Some(existing_tab) = self.repository_tab(id, cx) else {
            return;
        };
        let (generation, origin_key) = {
            let tab_ref = existing_tab.read(cx);
            (tab_ref.generation, tab_ref.origin.connection_key())
        };
        let pending_key = (origin_key, snapshot.context.work_dir.clone());
        let Some(bundle) = self.bundle_for_tab(&existing_tab, cx) else {
            self.tab_state.pending_repositories.remove(&pending_key);
            self.finish_working_tree_load(id, cx);
            return;
        };
        let started = Instant::now();
        let path = snapshot.context.work_dir.clone();
        // Always scan other worktrees so commit graph branch badges display accurate
        // uncommitted counts even before switching to the Worktrees sidebar panel.
        // Single-worktree repos incur zero extra work because the current worktree is skipped.
        let scan_other_worktrees = true;
        let cancel = self.tab_cancel_token(id);
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let full_path = path.clone();
            if cancel.is_cancelled() {
                app.update(cx, |app, _| {
                    app.tab_state.pending_repositories.remove(&pending_key);
                });
                return;
            }
            let full = bundle
                .read
                .load_working_tree_snapshot(snapshot, scan_other_worktrees)
                .await;
            if cancel.is_cancelled() {
                app.update(cx, |app, _| {
                    app.tab_state.pending_repositories.remove(&pending_key);
                });
                return;
            }
            let stamps = if let Ok(snap) = &full {
                bundle.read.git_stamps(snap.context.clone()).await.ok()
            } else {
                None
            };
            app.update(cx, |app, cx| {
                app.tab_state.pending_repositories.remove(&pending_key);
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
    pub fn after_history_first_page(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(snapshot) = self.tab_state.deferred_working_tree.remove(&id) else {
            return;
        };
        // The tab may have been switched to another worktree while its first
        // history page was in flight; reading that old checkout now would put
        // the wrong change list on screen.
        let (still_current, origin_key) = self
            .repository_tab(id, cx)
            .map(|tab| {
                let tab_ref = tab.read(cx);
                (
                    tab_ref.active_worktree == snapshot.context.work_dir,
                    tab_ref.origin.connection_key(),
                )
            })
            .unwrap_or_else(|| (false, self.default_origin().connection_key()));
        if !still_current {
            self.tab_state
                .pending_repositories
                .remove(&(origin_key, snapshot.context.work_dir));
            return;
        }
        self.start_deferred_background_loads(id, snapshot, cx);
    }

    /// Launches local refs (`for-each-ref refs/heads`), remote/tag refs
    /// (`for-each-ref refs/remotes refs/tags`), and the file watcher once the
    /// graph's first page is already on screen.
    pub fn start_deferred_background_loads(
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

    fn start_local_refs_load(&mut self, id: u64, context: RepoContext, cx: &mut Context<Self>) {
        let Some(existing_tab) = self.repository_tab(id, cx) else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&existing_tab, cx) else {
            return;
        };
        let generation = existing_tab.read(cx).generation;
        let started = Instant::now();
        let work_dir = context.work_dir.clone();
        let cancel = self.tab_cancel_token(id);
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            if cancel.is_cancelled() {
                return;
            }
            let result = bundle.read.load_local_refs(context.clone()).await;
            if cancel.is_cancelled() {
                return;
            }
            let stamps = if result.is_ok() {
                bundle.read.git_stamps(context).await.ok()
            } else {
                None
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
        context: RepoContext,
        cx: &mut Context<Self>,
    ) {
        let Some(existing_tab) = self.repository_tab(id, cx) else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&existing_tab, cx) else {
            return;
        };
        let generation = existing_tab.read(cx).generation;
        let started = Instant::now();
        let work_dir = context.work_dir.clone();
        let cancel = self.tab_cancel_token(id);
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            if cancel.is_cancelled() {
                return;
            }
            let result = bundle.read.load_remote_and_tag_refs(context.clone()).await;
            if cancel.is_cancelled() {
                return;
            }
            let stamps = if result.is_ok() {
                bundle.read.git_stamps(context).await.ok()
            } else {
                None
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
    pub fn apply_working_tree_snapshot(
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

    pub fn prefill_merge_commit_message_if_needed(
        &mut self,
        tab: &Entity<RepoTab>,
        had_merge: bool,
        cx: &mut Context<Self>,
    ) {
        let (fallback_summary, context_opt, origin, conflict_paths) = {
            let tab_ref = tab.read(cx);
            let fallback_summary = if tab_ref.merge_head().is_some() {
                Some("Merge branch")
            } else if tab_ref.cherry_pick_head().is_some() {
                Some("Cherry-pick commit")
            } else if tab_ref.revert_head().is_some() {
                Some("Revert commit")
            } else {
                None
            };
            let should_fill = fallback_summary.is_some()
                && (!had_merge || tab_ref.commit_message().trim().is_empty());
            let context_opt = tab_ref.snapshot.as_ref().map(|s| s.context.clone());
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
            (
                should_fill.then_some(fallback_summary).flatten(),
                context_opt,
                tab_ref.origin.clone(),
                conflict_paths,
            )
        };
        let Some(fallback_summary) = fallback_summary else {
            return;
        };
        let Some(context) = context_opt else {
            let message = format_merge_commit_message(None, &conflict_paths, fallback_summary);
            tab.update(cx, |tab, cx| {
                tab.set_commit_message(message);
                cx.notify();
            });
            return;
        };
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            let message = format_merge_commit_message(None, &conflict_paths, fallback_summary);
            tab.update(cx, |tab, cx| {
                tab.set_commit_message(message);
                cx.notify();
            });
            return;
        };
        let tab_weak = tab.downgrade();
        cx.spawn(async move |_, cx| {
            let merge_msg = bundle.read.load_merge_message(context).await.ok().flatten();
            let message = format_merge_commit_message(
                merge_msg.as_deref(),
                &conflict_paths,
                fallback_summary,
            );
            let _ = tab_weak.update(cx, |tab, cx| {
                let has_tx = tab.merge_head().is_some()
                    || tab.cherry_pick_head().is_some()
                    || tab.revert_head().is_some();
                if has_tx && (!had_merge || tab.commit_message().trim().is_empty()) {
                    tab.set_commit_message(message);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Releases the sidebar skeleton of a tab whose working tree failed to load.
    pub fn finish_working_tree_load(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(tab) = self.repository_tab(id, cx) {
            tab.update(cx, |tab, cx| {
                tab.finish_working_tree_load();
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Drops the placeholder of a repository that could not be read.
    pub fn fail_repository_load(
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
        let origin = self
            .repository_tab(id, cx)
            .map(|tab| tab.read(cx).origin.clone())
            .unwrap_or_else(|| self.default_origin());
        let last_active = self.tab_state.last_active_repository.clone();
        if let Some(index) = self.app_tab_index(AppTabId::Repository(id)) {
            self.close_tab(index, cx);
        }
        if !missing && !report_error && self.tab_state.last_active_repository.is_none() {
            self.tab_state.last_active_repository = last_active;
        }
        if missing || report_error {
            let host = &self.host;
            self.tab_state
                .workspaces
                .remove_repository_with_origin(&origin, path, |p| {
                    if origin.is_local() {
                        host.normalize_path(p)
                    } else {
                        githunk_platform::normalize_lexical_path(p)
                    }
                });
            if origin.is_local() && self.tab_state.last_active_repository.as_deref() == Some(path) {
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
    pub(super) fn refresh_tab_after_auto_fetch(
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

    pub(super) fn refresh_tab_after_promoted_manual_fetch(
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
    fn schedule_due_background_fetches(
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
        let candidates: Vec<(githunk_git_types::RepoOrigin, PathBuf, PathBuf)> = self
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

    fn start_refresh_tab_with_fetch(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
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
    fn refresh_tab_with_options(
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
                                refreshed_common_dir = Some(snapshot.context.common_dir.clone());
                                tab.apply_snapshot(snapshot);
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

    pub fn suppress_watcher_after_internal_op(&mut self) {
        self.watcher.watch_suppress_until = Some(Instant::now() + Duration::from_millis(750));
    }

    pub fn record_worktree_scan_duration(&mut self, elapsed: Duration) {
        self.watcher.last_worktree_scan_duration = elapsed;
        let cooldown_ms = (elapsed.as_millis() as u64)
            .saturating_mul(3)
            .clamp(300, 5_000);
        self.watcher.next_worktree_refresh_after =
            Some(Instant::now() + Duration::from_millis(cooldown_ms));
    }

    pub fn watch_active(&mut self, cx: &mut Context<Self>) {
        use futures::{FutureExt as _, StreamExt as _};

        let Some((origin, path)) = self.active_tab().and_then(|tab| {
            let tab_ref = tab.read(cx);
            tab_ref
                .snapshot
                .as_ref()
                .map(|snapshot| (tab_ref.origin.clone(), snapshot.context.work_dir.clone()))
        }) else {
            self.watcher.watch_generation += 1;
            let old_guard = self.watcher._watch_guard.take();
            drop_watch_guard_in_background(old_guard, cx.background_executor());
            self.watcher.watch_task = None;
            self.watcher.watched_key = None;
            self.watcher.next_worktree_refresh_after = None;
            self.watcher.pending_worktree_refresh_scope = None;
            return;
        };
        let watch_key = (origin.connection_key(), path.clone());
        if self.watcher.watched_key.as_ref() == Some(&watch_key)
            && self.watcher._watch_guard.is_some()
        {
            return;
        }
        self.watcher.watch_generation += 1;
        let generation = self.watcher.watch_generation;
        let old_guard = self.watcher._watch_guard.take();
        drop_watch_guard_in_background(old_guard, cx.background_executor());
        self.watcher.watch_task = None;
        self.watcher.watched_key = Some(watch_key);
        self.watcher.next_worktree_refresh_after = None;
        self.watcher.pending_worktree_refresh_scope = None;
        // Never spawn real OS FSEvents/notify watcher threads under GPUI's
        // deterministic `TestScheduler`: waking a local GPUI foreground task
        // from an external OS thread triggers a non-determinism panic/SIGABRT.
        if cfg!(any(test, feature = "test-support")) {
            return;
        }
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            return;
        };
        if !bundle.capabilities.supports_watch {
            return;
        }
        let app = cx.entity();
        self.watcher.watch_task = Some(cx.spawn(async move |_, cx| {
            let subscription = match bundle.watch.subscribe(vec![path]).await {
                Ok(sub) => sub,
                Err(error) => {
                    app_log::warn("repo", "watcher-init", error.to_string());
                    return;
                }
            };
            let (mut rx, guard) = subscription.into_parts();
            let mut guard_slot = Some(guard);
            let attached = app.update(cx, |app_cx, _| {
                if app_cx.watcher.watch_generation != generation {
                    return false;
                }
                app_cx.watcher._watch_guard = guard_slot.take();
                true
            });
            if !attached {
                drop_watch_guard_in_background(guard_slot.take(), cx.background_executor());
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

                let mut incoming_scope = WatchScope::EMPTY;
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
                            return (false, WatchScope::EMPTY, false, None);
                        }
                        if let Some(error) = failed_error {
                            let message = t!("commit.file_watcher", error = error).to_string();
                            if let Some(tab) = app_cx.active_tab() {
                                tab.update(cx, |tab, _| tab.notice = Some(message));
                            }
                            let failed_guard = app_cx.watcher._watch_guard.take();
                            drop_watch_guard_in_background(failed_guard, cx.background_executor());
                            app_cx.watcher.watched_key = None;
                            app_cx.watcher.pending_worktree_refresh_scope = None;
                            return (true, WatchScope::EMPTY, true, None);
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
                            incoming_scope = WatchScope::EMPTY;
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
                                    .unwrap_or(WatchScope::EMPTY)
                                    .union(incoming_scope);
                                app_cx.watcher.pending_worktree_refresh_scope = Some(merged);
                                (true, WatchScope::EMPTY, false, Some(rem))
                            } else {
                                let pending = app_cx
                                    .watcher
                                    .pending_worktree_refresh_scope
                                    .take()
                                    .unwrap_or(WatchScope::EMPTY);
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
                            (true, WatchScope::EMPTY, false, rem)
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
                            let scan_other_worktrees =
                                changed_scope.intersects(WatchScope::WORKTREES_META);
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

/// Drops an OS file-watcher guard on a background thread so macOS FSEvents
/// teardown (`FSEventStreamStop` / `Invalidate`) never stalls the GPUI main
/// thread during tab switches or window teardown.
fn drop_watch_guard_in_background(
    guard: Option<githunk_backend::WatchGuard>,
    executor: &gpui_kit::BackgroundExecutor,
) {
    let Some(guard) = guard else {
        return;
    };
    #[cfg(all(not(target_family = "wasm"), not(any(test, feature = "test-support"))))]
    {
        executor
            .spawn(async move {
                drop(guard);
            })
            .detach();
    }
    #[cfg(any(target_family = "wasm", test, feature = "test-support"))]
    {
        let _ = executor;
        drop(guard);
    }
}

fn format_merge_commit_message(
    merge_msg: Option<&str>,
    conflict_paths: &[String],
    fallback_summary: &str,
) -> String {
    let summary = merge_msg
        .and_then(|raw| {
            raw.lines()
                .map(str::trim)
                .find(|line| !line.is_empty() && !line.starts_with('#'))
        })
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| fallback_summary.to_owned());
    let description = if conflict_paths.is_empty() {
        String::new()
    } else {
        format!("Conflicts:\n{}", conflict_paths.join("\n"))
    };
    ui::join_commit_message(&summary, &description)
}

/// Returns `true` when an active merge/rebase/cherry-pick/revert conflict
/// session ended externally (e.g. completed or aborted in another client or
/// terminal) during a background/watcher refresh.
fn detect_external_conflict_exit(
    is_external_refresh: bool,
    had_conflicts: bool,
    had_in_progress_op: bool,
    has_conflicts_now: bool,
    has_in_progress_op_now: bool,
) -> bool {
    is_external_refresh
        && (had_conflicts || had_in_progress_op)
        && !has_conflicts_now
        && !has_in_progress_op_now
}

#[cfg(test)]
mod tests {
    use super::{detect_external_conflict_exit, format_merge_commit_message};

    #[test]
    fn format_merge_commit_message_skips_comments_and_lists_conflicts() {
        let raw = "# comment\n\nMerge branch 'feature/x' into main\n# Conflicts:\n";
        let conflicts = vec!["src/a.rs".to_owned(), "src/b.rs".to_owned()];
        let msg = format_merge_commit_message(Some(raw), &conflicts, "Merge branch");
        assert!(msg.starts_with("Merge branch 'feature/x' into main"));
        assert!(msg.contains("Conflicts:\nsrc/a.rs\nsrc/b.rs"));
    }

    #[test]
    fn format_merge_commit_message_falls_back_when_missing() {
        assert_eq!(
            format_merge_commit_message(None, &[], "Merge branch"),
            "Merge branch"
        );
        assert_eq!(
            format_merge_commit_message(None, &[], "Cherry-pick commit"),
            "Cherry-pick commit"
        );
        assert_eq!(
            format_merge_commit_message(None, &[], "Revert commit"),
            "Revert commit"
        );
    }

    #[test]
    fn detect_external_conflict_exit_triggers_only_on_external_completion_or_abort() {
        assert!(detect_external_conflict_exit(
            true, true, true, false, false
        ));
        assert!(detect_external_conflict_exit(
            true, false, true, false, false
        ));
        // Still in merge/rebase (e.g. user resolved last file, waiting for Complete Merge).
        assert!(!detect_external_conflict_exit(
            true, true, true, false, true
        ));
        // Local user-initiated refresh (not external).
        assert!(!detect_external_conflict_exit(
            false, true, true, false, false
        ));
        // No prior conflict or merge/rebase operation.
        assert!(!detect_external_conflict_exit(
            true, false, false, false, false
        ));
    }
}
