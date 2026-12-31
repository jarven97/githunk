use super::*;

impl AppShell {
    pub(crate) fn has_unsaved_conflict_override_for_tab(&self, tab_id: u64) -> bool {
        self.file_tree_diff
            .conflict_model_key
            .as_ref()
            .is_some_and(|key| key.0 == tab_id)
            && self
                .file_tree_diff
                .conflict_model
                .as_ref()
                .is_some_and(|model| model.manual_override.is_some())
    }

    /// Shared helper retaining only per-tab UI/diff/combobox/override caches
    /// matching `keep_tab`.
    fn prune_tab_ui_caches(&mut self, keep_tab: impl Fn(u64) -> bool, cx: &mut Context<Self>) {
        retain_cached(&mut self.file_tree_diff.diff_states, |(id, _, _)| {
            keep_tab(*id)
        });
        retain_cached(&mut self.file_tree_diff.code_cursors, |(id, _, _)| {
            keep_tab(*id)
        });
        retain_cached(
            &mut self.file_tree_diff.comparison_diff_states,
            |(id, _, _, _)| keep_tab(*id),
        );
        retain_cached(
            &mut self.file_tree_diff.comparison_diffs,
            |(id, _, _, _)| keep_tab(*id),
        );
        retain_cached(
            &mut self.file_tree_diff.multi_file_diff_states,
            |(id, _, _)| keep_tab(*id),
        );
        retain_cached(&mut self.file_tree_diff.multi_file_diffs, |(id, _, _)| {
            keep_tab(*id)
        });
        if self
            .file_tree_diff
            .active_plugin_center_view
            .as_ref()
            .is_some_and(|active| !keep_tab(active.tab_id))
        {
            self.file_tree_diff.active_plugin_center_view = None;
        }
        retain_cached(&mut self.file_tree_diff.blame_cache, |(id, _, _, _)| {
            keep_tab(*id)
        });
        retain_cached(
            &mut self.file_tree_diff.inline_blame_detail_cache,
            |(id, _, _)| keep_tab(*id),
        );
        retain_cached(
            &mut self.file_tree_diff.file_history_cache,
            |(id, _, _, _)| keep_tab(*id),
        );
        self.file_tree_diff
            .comparison_file_requests
            .retain(|key| keep_tab(key.0));
        self.search_inputs
            .commit_author_filter_comboboxes
            .retain(|key, _| keep_tab(key.0));
        self.search_inputs
            .commit_author_filter_subscriptions
            .retain(|key, _| keep_tab(key.0));
        self.search_inputs
            .commit_author_filter_authors
            .retain(|key, _| keep_tab(key.0));
        self.search_inputs
            .branch_switcher_comboboxes
            .retain(|key, _| keep_tab(key.0));
        self.search_inputs
            .branch_switcher_subscriptions
            .retain(|key, _| keep_tab(key.0));
        self.search_inputs
            .branch_switcher_revisions
            .retain(|key, _| keep_tab(key.0));
        self.git_slots
            .refresh_snapshot
            .retain(|id, _| keep_tab(*id));
        let _ = cx;
    }

    /// Evicts per-tab UI/diff/combobox caches without closing terminal sessions.
    pub(crate) fn evict_tab_ui_caches(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        self.prune_tab_ui_caches(|id| id != tab_id, cx);
        self.graph_ui
            .commit_graph_view
            .update(cx, |view, cx| view.clear_if_tab(tab_id, cx));
        if self
            .file_tree_diff
            .file_preview_editor_key
            .as_ref()
            .is_none_or(|key| key.0 == tab_id)
        {
            self.clear_file_preview_editor();
        }
        if self
            .file_tree_diff
            .conflict_model_key
            .as_ref()
            .is_some_and(|key| key.0 == tab_id)
            && !self.has_unsaved_conflict_override_for_tab(tab_id)
        {
            self.clear_conflict_editor_state();
        }
        self.file_tree_diff
            .diff_center_view
            .update(cx, |view, _| view.clear_if_tab(tab_id));
        if self
            .file_tree_diff
            .commit_detail_decorations_cache
            .borrow()
            .as_ref()
            .is_some_and(|cache| cache.tab_id == tab_id)
        {
            *self
                .file_tree_diff
                .commit_detail_decorations_cache
                .borrow_mut() = None;
        }
        if self
            .active_tab()
            .is_none_or(|active| active.read(cx).id == tab_id)
        {
            self.search_inputs.diff_search.clear_results();
            ui::clear_diff_viewer_caches();
            ui::clear_conflict_editor_caches();
            ui::clear_image_viewer_cache();
            self.file_tree_diff.custom_diff_view.clear();
            self.file_tree_diff.custom_preview_view.clear();
        }
    }

    /// Returns the active cooperative cancellation token for `tab_id`.
    pub fn tab_cancel_token(&mut self, tab_id: u64) -> githunk_executor::CancellationToken {
        self.tab_state
            .tab_cancel_tokens
            .entry(tab_id)
            .or_default()
            .clone()
    }

    /// Cancels any in-flight background scans for `tab_id` and installs a fresh
    /// token for upcoming work.
    pub fn reset_tab_cancel_token(&mut self, tab_id: u64) -> githunk_executor::CancellationToken {
        if let Some(previous) = self.tab_state.tab_cancel_tokens.remove(&tab_id) {
            previous.cancel();
        }
        let next = githunk_executor::CancellationToken::new();
        self.tab_state
            .tab_cancel_tokens
            .insert(tab_id, next.clone());
        next
    }

    /// Cancels and removes the cancellation token for `tab_id`.
    pub fn cancel_tab_token(&mut self, tab_id: u64) {
        if let Some(token) = self.tab_state.tab_cancel_tokens.remove(&tab_id) {
            token.cancel();
        }
    }

    /// Parks a single idle inactive repository tab, releasing its snapshot and
    /// caches while marking it for transparent lazy reload on next activation.
    pub fn park_repository_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) -> bool {
        if self.has_unsaved_conflict_override_for_tab(tab_id) {
            return false;
        }
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return false;
        };
        let (origin, worktree_path, common_dir) = {
            let state = tab.read(cx);
            if !state.is_parkable() {
                return false;
            }
            (
                state.origin.clone(),
                state.active_worktree.clone(),
                state.common_dir.clone().or_else(|| {
                    state
                        .snapshot
                        .as_ref()
                        .map(|s| s.context.common_dir.clone())
                }),
            )
        };
        self.cancel_tab_token(tab_id);
        tab.update(cx, |tab, cx| {
            tab.park();
            cx.notify();
        });
        if let Some(bundle) = self.bundle_for_origin(&origin) {
            bundle
                .read
                .evict_repo_cache(&worktree_path, common_dir.as_deref());
        }
        if let Some(snapshot) = self.tab_state.deferred_working_tree.remove(&tab_id) {
            self.tab_state
                .pending_repositories
                .remove(&(origin.connection_key(), snapshot.context.work_dir));
        }
        self.tab_state.restored_tabs.insert(tab_id);
        self.evict_tab_ui_caches(tab_id, cx);
        app_log::info(
            "repo",
            "park-tab",
            format!("{} (tab_id={})", worktree_path.display(), tab_id),
        );
        true
    }

    /// Enforces the MRU warm inactive repository budgets independently for
    /// local repositories (`warm_inactive_repo_budget`) and remote repositories
    /// that advertise `prefers_warm_cache` (`warm_inactive_remote_repo_budget`).
    pub fn enforce_warm_repository_budget(&mut self, cx: &mut Context<Self>) {
        let active_repo_id = self.active_tab().map(|tab| tab.read(cx).id);
        let local_budget = self.tab_state.warm_inactive_repo_budget;
        let remote_budget = self.tab_state.warm_inactive_remote_repo_budget;
        let inactive_warm: Vec<(u64, u64, bool)> = self
            .repository_tabs()
            .filter_map(|tab| {
                let state = tab.read(cx);
                if Some(state.id) == active_repo_id || state.snapshot.is_none() {
                    return None;
                }
                let prefers_warm = self
                    .capabilities_for_origin(&state.origin)
                    .prefers_warm_cache;
                Some((state.id, state.last_active_seq, prefers_warm))
            })
            .collect();
        for tab_id in select_tabs_to_park(&inactive_warm, local_budget, remote_budget) {
            self.park_repository_tab(tab_id, cx);
        }
    }

    /// Parks warm inactive repository tabs that have been untouched beyond
    /// their idle TTL (`WARM_INACTIVE_REMOTE_REPO_IDLE_TTL` for remote
    /// `prefers_warm_cache` backends, `WARM_INACTIVE_REPO_IDLE_TTL` otherwise),
    /// returning how many were parked.
    pub fn park_idle_inactive_repositories(
        &mut self,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> usize {
        let active_repo_id = self.active_tab().map(|tab| tab.read(cx).id);
        let expired: Vec<u64> = self
            .repository_tabs()
            .filter_map(|tab| {
                let state = tab.read(cx);
                if Some(state.id) == active_repo_id || state.snapshot.is_none() {
                    return None;
                }
                let ttl = if self
                    .capabilities_for_origin(&state.origin)
                    .prefers_warm_cache
                {
                    WARM_INACTIVE_REMOTE_REPO_IDLE_TTL
                } else {
                    WARM_INACTIVE_REPO_IDLE_TTL
                };
                (now.saturating_duration_since(state.last_active_at) >= ttl).then_some(state.id)
            })
            .collect();
        let mut parked = 0;
        for tab_id in expired {
            if self.park_repository_tab(tab_id, cx) {
                parked += 1;
            }
        }
        parked += self.plugins.evict_idle_views(now, cx);
        parked
    }

    pub fn start_idle_repo_park_timer(&self, cx: &mut Context<Self>) {
        if cfg!(any(test, feature = "test-support")) {
            return;
        }
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor()
                    .timer(IDLE_PARK_SWEEP_INTERVAL)
                    .await;
                let keep_running = app
                    .update(cx, |app, cx| {
                        app.park_idle_inactive_repositories(Instant::now(), cx);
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

    pub fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tab_state.tabs.len() {
            return;
        }
        let was_active = self.tab_state.active_tab == Some(index);
        let closed = self.tab_state.tabs.remove(index);
        if let AppTabId::Plugin(plugin_id) = closed.id {
            if plugin_id == detached_diff::COMPARE_TAB_PLUGIN_ID {
                self.handle_detached_window_closed(cx);
            }
            self.emit_plugin_event(
                crate::plugin::WorkbenchEvent::PluginTabClosed {
                    plugin_id: plugin_id.to_owned(),
                },
                cx,
            );
        } else if closed.id == AppTabId::Settings {
            self.reset_settings_view_state();
        }
        let return_tab = self.tab_state.tool_return_tabs.get(&closed.id).copied();
        if let Some(ref repository) = closed.repository {
            let (tab_id, closed_origin, closed_path, closed_common_dir) = {
                let tab = repository.read(cx);
                (
                    tab.id,
                    tab.origin.clone(),
                    tab.active_worktree.clone(),
                    tab.common_dir
                        .clone()
                        .or_else(|| tab.snapshot.as_ref().map(|s| s.context.common_dir.clone())),
                )
            };
            let shared_common_dir = closed_common_dir.as_ref().is_some_and(|cd| {
                self.repository_tabs()
                    .any(|tab| tab.read(cx).owns_origin_and_repository(&closed_origin, cd))
            });
            if let Some(bundle) = self.bundle_for_origin(&closed_origin) {
                bundle.read.evict_repo_cache(
                    &closed_path,
                    (!shared_common_dir)
                        .then_some(closed_common_dir.as_deref())
                        .flatten(),
                );
            }
            let closed_origin_still_open = self
                .repository_tabs()
                .any(|tab| tab.read(cx).origin == closed_origin);
            if !closed_origin_still_open
                && matches!(closed_origin, githunk_core::RepoOrigin::Virtual { .. })
            {
                self.services.router.disconnect(&closed_origin);
            }
            app_log::info("repo", "close-tab", closed_path.display().to_string());
            self.cancel_tab_token(tab_id);
            self.tab_state.restored_tabs.remove(&tab_id);
            // A tab that is closed before its working-tree scan started would
            // otherwise keep its path in `pending_repositories` forever, and
            // reopening that repository would be ignored as "already loading".
            if let Some(snapshot) = self.tab_state.deferred_working_tree.remove(&tab_id) {
                self.tab_state
                    .pending_repositories
                    .remove(&(closed_origin.connection_key(), snapshot.context.work_dir));
            }
            let open_tab_ids = self
                .repository_tabs()
                .map(|tab| tab.read(cx).id)
                .collect::<HashSet<_>>();
            self.prune_tab_ui_caches(|id| open_tab_ids.contains(&id), cx);
            self.sidebar_panel_overrides
                .retain(|(id, _), _| open_tab_ids.contains(id));
            let open_worktrees = self
                .repository_tabs()
                .map(|tab| tab.read(cx).active_worktree.clone())
                .collect::<HashSet<_>>();
            let open_git_dirs = self
                .repository_tabs()
                .filter_map(|tab| {
                    tab.read(cx)
                        .snapshot
                        .as_ref()
                        .map(|s| s.context.git_dir.clone())
                })
                .collect::<HashSet<_>>();
            self.remote_auth_ui_cache
                .borrow_mut()
                .retain_git_dirs(&open_git_dirs);
            self.git_lfs_checked_repos
                .retain(|path| open_worktrees.contains(path));
            if self
                .file_tree_diff
                .commit_detail_decorations_cache
                .borrow()
                .as_ref()
                .is_some_and(|cache| cache.tab_id == tab_id)
            {
                *self
                    .file_tree_diff
                    .commit_detail_decorations_cache
                    .borrow_mut() = None;
            }
            self.handle_repo_tab_closed_for_detached_diff(tab_id, cx);
            self.emit_plugin_event(
                crate::plugin::WorkbenchEvent::RepositoryTabClosed {
                    tab_id,
                    remaining_tab_ids: open_tab_ids.into_iter().collect(),
                },
                cx,
            );
            self.graph_ui
                .commit_graph_view
                .update(cx, |view, cx| view.clear_if_tab(tab_id, cx));
            if self
                .file_tree_diff
                .file_preview_editor_key
                .as_ref()
                .is_none_or(|key| key.0 == tab_id)
            {
                self.clear_file_preview_editor();
            }
            if self
                .file_tree_diff
                .conflict_model_key
                .as_ref()
                .is_none_or(|key| key.0 == tab_id)
            {
                self.clear_conflict_editor_state();
            }
            if self
                .tab_state
                .last_active_repository
                .as_ref()
                .is_some_and(|path| {
                    let tab_ref = repository.read(cx);
                    tab_ref.origin.is_local() && tab_ref.owns_worktree(path)
                })
            {
                self.tab_state.last_active_repository = None;
            }
            if was_active || self.repository_tabs().next().is_none() {
                self.file_tree_diff
                    .diff_center_view
                    .update(cx, |view, _| view.clear());
                self.search_inputs.diff_search.clear_results();
                self.file_tree_diff.expanded_tree_items.clear();
                self.file_tree_diff.repo_file_expanded_items.clear();
                ui::clear_diff_viewer_caches();
                ui::clear_conflict_editor_caches();
                ui::clear_image_viewer_cache();
                self.file_tree_diff.custom_diff_view.clear();
                self.file_tree_diff.custom_preview_view.clear();
            }
            log::debug!("Closed repository tab {tab_id}");
        }
        self.tab_state
            .tool_return_tabs
            .retain(|_, return_tab| self.tab_state.tabs.iter().any(|tab| tab.id == *return_tab));
        if was_active {
            if closed.repository.is_some() && self.repository_tabs().next().is_none() {
                self.show_initial_hub(cx);
            } else if let Some(return_tab) = return_tab.and_then(|id| self.app_tab_index(id)) {
                self.activate_app_tab(return_tab, cx);
            } else if self.tab_state.tabs.is_empty() {
                self.show_initial_hub(cx);
            } else {
                let next = index.min(self.tab_state.tabs.len() - 1);
                self.activate_app_tab(next, cx);
            }
        } else if let Some(active) = self.tab_state.active_tab {
            self.tab_state.active_tab = Some(active.saturating_sub(usize::from(active > index)));
        }
        self.sync_file_tree(cx);
        self.sync_commit_file_tree(cx);
        self.sync_repo_file_tree(cx);
        self.sync_recent_repositories(cx);
        self.sync_remote_connection_badge(cx);
        self.sync_bottom_panel_visibility(cx);
        cx.notify();
    }

    pub fn switch_worktree(&mut self, tab_id: u64, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        let origin = tab.read(cx).origin.clone();
        let canonical_target = self.normalize_path_for_origin(&origin, &path);
        let (is_already_current, next_parent_stack) =
            {
                let tab_ref = tab.read(cx);
                let canonical_active =
                    self.normalize_path_for_origin(&origin, &tab_ref.active_worktree);
                if canonical_active == canonical_target {
                    (true, Vec::new())
                } else if !tab_ref.parent_stack.is_empty() {
                    // If switching worktrees while inside a submodule, preserve the
                    // parent stack unless the target is one of the parent repositories.
                    if let Some(pos) = tab_ref.parent_stack.iter().position(|p| {
                        self.normalize_path_for_origin(&origin, p) == canonical_target
                    }) {
                        (false, tab_ref.parent_stack[..pos].to_vec())
                    } else {
                        (false, tab_ref.parent_stack.clone())
                    }
                } else {
                    (false, Vec::new())
                }
            };
        if is_already_current {
            return;
        }
        self.switch_view(tab_id, canonical_target, next_parent_stack, cx);
        self.emit_git_operation_event(githunk_plugin_api::GitOperationKind::WorktreeSwitched, cx);
    }

    pub fn resolve_submodule_entry_path(
        host: &dyn githunk_platform::AppHost,
        origin: &githunk_core::RepoOrigin,
        active_worktree: &std::path::Path,
        path: &std::path::Path,
    ) -> Option<PathBuf> {
        if path.as_os_str().is_empty() {
            return None;
        }
        if origin.is_local() {
            let canonical_worktree = host.normalize_path(active_worktree);
            let canonical = if path.is_absolute() {
                host.normalize_path(path)
            } else {
                if path.components().any(|component| {
                    matches!(
                        component,
                        std::path::Component::ParentDir
                            | std::path::Component::RootDir
                            | std::path::Component::Prefix(_)
                    )
                }) {
                    return None;
                }
                host.normalize_path(&canonical_worktree.join(path))
            };
            return (host.is_dir(&canonical)
                && canonical != canonical_worktree
                && canonical.starts_with(&canonical_worktree)
                && host.path_exists(&canonical.join(".git")))
            .then_some(canonical);
        }

        let norm_worktree = githunk_platform::normalize_lexical_path(active_worktree);
        // Remote/virtual origins commonly use Unix-rooted paths (e.g. `/demo/...`),
        // where `Path::is_absolute()` is `false` on Windows without a drive prefix.
        let norm_target = if path.is_absolute() || path.has_root() {
            githunk_platform::normalize_lexical_path(path)
        } else {
            if path.components().any(|component| {
                matches!(
                    component,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            }) {
                return None;
            }
            githunk_platform::normalize_lexical_path(&norm_worktree.join(path))
        };
        (norm_target != norm_worktree && norm_target.starts_with(&norm_worktree))
            .then_some(norm_target)
    }

    pub fn enter_submodule(&mut self, tab_id: u64, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        let (origin, active_worktree) = {
            let tab_ref = tab.read(cx);
            (tab_ref.origin.clone(), tab_ref.active_worktree.clone())
        };
        let Some(path) = Self::resolve_submodule_entry_path(
            self.host.as_ref(),
            &origin,
            &active_worktree,
            &path,
        ) else {
            return;
        };
        let current = self.normalize_path_for_origin(&origin, &active_worktree);
        let chain = tab.update(cx, |tab, _| {
            if current == path {
                return None;
            }
            let mut chain = tab.parent_stack.clone();
            chain.push(tab.active_worktree.clone());
            Some(chain)
        });
        let Some(chain) = chain else {
            return;
        };
        self.switch_view(tab_id, path, chain, cx);
        self.emit_git_operation_event(githunk_plugin_api::GitOperationKind::SubmoduleEntered, cx);
    }

    pub fn switch_view(
        &mut self,
        tab_id: u64,
        path: PathBuf,
        parent_stack: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        if !tab.update(cx, |tab, _| {
            if tab.begin_context_switch(path.clone(), parent_stack.clone()) {
                tab.evict_inactive_review_histories();
                true
            } else {
                false
            }
        }) {
            return;
        }
        self.reset_tab_cancel_token(tab_id);
        let origin_key = tab.read(cx).origin.connection_key();
        if let Some(stale) = self.tab_state.deferred_working_tree.remove(&tab_id) {
            self.tab_state
                .pending_repositories
                .remove(&(origin_key, stale.context.work_dir));
        }
        self.file_tree_diff.file_tree_revision = None;
        self.file_tree_diff.commit_file_tree_revision = None;
        let action = if parent_stack.is_empty() {
            "switch-worktree"
        } else {
            "enter-submodule"
        };
        app_log::info("repo", action, path.display().to_string());
        if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id)) {
            self.activate_app_tab(index, cx);
        }
        // On a cache miss, reuse the fast `snapshot-head` -> parallel
        // `history-first-page` + `working-tree-scan` flow instead of serializing
        // `history-first-page` behind a full `refresh-snapshot`.
        if tab.read(cx).snapshot.is_none() {
            self.start_repository_load(tab_id, path, false, cx);
        } else {
            self.refresh_tab_inner(tab, cx, false, false, false);
        }
        cx.notify();
    }
}
