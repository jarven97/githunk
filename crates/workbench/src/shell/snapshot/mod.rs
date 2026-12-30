mod refresh;
mod refresh_fetch;
#[cfg(test)]
mod tests;
mod watcher;
use watcher::*;

use githunk_backend::{
    BackendError, RefreshSnapshotProbe, RefreshSnapshotRequest, RefreshSnapshotSmartOutcome,
};
use githunk_core::{RepoContext, WatchScope};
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
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let fast_path = path.clone();
            let fast = if cancel.is_cancelled() {
                None
            } else {
                let bundle = match existing_bundle {
                    Some(bundle) => Ok(bundle),
                    None => {
                        let connect_fut = router.connect(origin.clone());
                        let _ = app.update(cx, |app, cx| {
                            app.sync_remote_connection_badge(cx);
                        });
                        let connected = connect_fut.await;
                        let _ = app.update(cx, |app, cx| {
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
                let _ = app.update(cx, |app, _| {
                    app.tab_state.pending_repositories.remove(&pending_key);
                });
                return;
            };
            let _ = app.update(cx, |app, cx| {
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
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let full_path = path.clone();
            if cancel.is_cancelled() {
                let _ = app.update(cx, |app, _| {
                    app.tab_state.pending_repositories.remove(&pending_key);
                });
                return;
            }
            let full = bundle
                .read
                .load_working_tree_snapshot(snapshot, scan_other_worktrees)
                .await;
            if cancel.is_cancelled() {
                let _ = app.update(cx, |app, _| {
                    app.tab_state.pending_repositories.remove(&pending_key);
                });
                return;
            }
            let stamps = if let Ok(snap) = &full {
                bundle.read.git_stamps(snap.context.clone()).await.ok()
            } else {
                None
            };
            let _ = app.update(cx, |app, cx| {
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

    pub(crate) fn start_local_refs_load(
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
        let app = cx.weak_entity();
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
            let _ = app.update(cx, |app, cx| {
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
                app.enforce_warm_repository_budget(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn start_remote_and_tag_refs_load(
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
        let app = cx.weak_entity();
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
            let _ = app.update(cx, |app, cx| {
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
                app.enforce_warm_repository_budget(cx);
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
        let (
            fallback_summary,
            context_opt,
            origin,
            conflict_paths,
            expected_worktree,
            expected_generation,
        ) = {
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
                tab_ref.active_worktree.clone(),
                tab_ref.generation,
            )
        };
        let Some(fallback_summary) = fallback_summary else {
            tab.update(cx, |tab, cx| {
                if tab.clear_stale_tx_commit_message() {
                    cx.notify();
                }
            });
            return;
        };
        let Some(context) = context_opt else {
            let message = format_merge_commit_message(None, &conflict_paths, fallback_summary);
            tab.update(cx, |tab, cx| {
                tab.set_tx_commit_message(message);
                cx.notify();
            });
            return;
        };
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            let message = format_merge_commit_message(None, &conflict_paths, fallback_summary);
            tab.update(cx, |tab, cx| {
                tab.set_tx_commit_message(message);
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
                if tab.active_worktree == expected_worktree
                    && tab.generation == expected_generation
                    && tab.has_commit_tx()
                    && (tab.commit_message().trim().is_empty() || tab.is_tx_commit_message())
                {
                    tab.set_tx_commit_message(message);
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
            if origin.is_local()
                && self
                    .tab_state
                    .last_active_repository
                    .as_deref()
                    .is_some_and(|p| githunk_platform::paths_equivalent(p, path))
            {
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
                Some(AppTabId::Settings | AppTabId::Plugin(_))
            )
        {
            self.show_initial_hub(cx);
        }
        cx.notify();
    }
}
