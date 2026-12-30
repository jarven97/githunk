use super::*;

impl AppShell {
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
        self.search_inputs.pending_commit_search_reveal = None;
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
                        githunk_core::matching_commit_indexes_with_options(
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
        options: githunk_core::SearchOptions,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if tab.read(cx).commit_search_options() == options {
            return;
        }
        self.search_inputs.pending_commit_search_reveal = None;
        let oid = tab.update(cx, |tab, _| tab.set_commit_search_options(options));
        self.activate_commit_search_match(tab, oid, cx);
        cx.notify();
    }

    pub fn step_commit_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.search_inputs.pending_commit_search_reveal = None;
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

    pub(crate) fn refresh_commit_search_after_history_load(
        &mut self,
        tab: Entity<RepoTab>,
        query: String,
        preferred_oid: Option<[u8; 20]>,
        reveal_match: bool,
        cx: &mut Context<Self>,
    ) {
        let (tab_id, worktree, history, options) = {
            let tab_ref = tab.read(cx);
            (
                tab_ref.id,
                tab_ref.active_worktree.clone(),
                tab_ref.history().cloned(),
                tab_ref.commit_search_options(),
            )
        };
        let Some(history) = history else {
            return;
        };
        let reveal_gen = self.search_inputs.commit_search_reveal_generation;
        let slot = self.git_slots.commit_search.clone();
        let slot_gen = slot.next();
        cx.spawn(async move |app, cx| {
            let query_for_task = query.clone();
            let matches = cx
                .background_executor()
                .spawn(async move {
                    githunk_core::matching_commit_indexes_with_options(
                        &history,
                        &query_for_task,
                        options,
                    )
                })
                .await;
            if !slot.is_current(slot_gen) {
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(tab_id, cx) else {
                    return;
                };
                let matches_scope = {
                    let tab_ref = current.read(cx);
                    tab_ref.active_worktree == worktree
                        && tab_ref.commit_search_query() == query.as_str()
                        && tab_ref.commit_search_options() == options
                };
                if !matches_scope {
                    return;
                }
                let should_reveal = reveal_match
                    && app.search_inputs.commit_search_reveal_generation == reveal_gen
                    && app.active_tab().is_some_and(|active| active == current);
                let oid = current.update(cx, |tab, cx| {
                    let oid = tab.refresh_commit_search_matches(
                        query.clone(),
                        matches,
                        preferred_oid,
                        should_reveal,
                    );
                    cx.notify();
                    oid
                });
                if should_reveal {
                    app.activate_commit_search_match(current, oid, cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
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
        self.reveal_commit_row(oid, cx);
    }

    pub fn focus_and_select_all_input(
        input: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            if !input.value().is_empty() {
                input.select_all(window, cx);
            }
        });
        let input_for_select = input.clone();
        cx.defer_in(window, move |_, window, cx| {
            input_for_select.update(cx, |input, cx| {
                input.focus(window, cx);
                if !input.value().is_empty() {
                    input.select_all(window, cx);
                }
            });
        });
    }

    pub fn is_left_sidebar_search_context(&self, window: &Window, cx: &App) -> bool {
        if self.active_plugin_sidebar_view.is_some() {
            return false;
        }
        let sidebar_visible = self
            .active_tab()
            .is_some_and(|tab| !tab.read(cx).is_sidebar_collapsed() || self.nav_popover.open);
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
        if let Some(tab) = self.active_tab() {
            let (tab_id, worktree, was_collapsed) = {
                let tab_ref = tab.read(cx);
                (
                    tab_ref.id,
                    tab_ref.active_worktree.clone(),
                    tab_ref.is_sidebar_collapsed(),
                )
            };
            let was_plugin_view = self.active_plugin_sidebar_view.take().is_some();
            if self.active_sidebar_panel == settings::SidebarPanel::Tabs {
                self.active_sidebar_panel = settings::SidebarPanel::Local;
                self.sidebar_panel_overrides
                    .insert((tab_id, worktree), settings::SidebarPanel::Local);
            }
            if was_collapsed {
                // Keep the sidebar collapsed and focus search inside the floating popover.
                self.cancel_nav_popover_hover_tasks();
                self.nav_popover.open = true;
                if self.active_sidebar_panel == settings::SidebarPanel::FileTree {
                    if !tab.read(cx).repo_files_loaded() && !tab.read(cx).repo_files_loading() {
                        self.load_repo_files(tab, cx);
                    } else {
                        self.sync_repo_file_tree(cx);
                    }
                } else {
                    self.sidebar_view.update(cx, |_, cx| cx.notify());
                }
            } else if was_plugin_view {
                self.cancel_nav_popover_hover_tasks();
                self.nav_popover.open = false;
                self.sidebar_view.update(cx, |_, cx| cx.notify());
            }
        } else if self.active_sidebar_panel == settings::SidebarPanel::Tabs {
            self.active_sidebar_panel = settings::SidebarPanel::Local;
            self.sidebar_view.update(cx, |_, cx| cx.notify());
        }
        let input = if self.active_sidebar_panel == settings::SidebarPanel::FileTree {
            self.search_inputs.repo_files_search_input.clone()
        } else {
            self.sync_sidebar_search_input(window, cx);
            self.search_inputs.sidebar_search_input.clone()
        };
        Self::focus_and_select_all_input(input, window, cx);
        cx.notify();
    }

    pub fn focus_branch_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (tab_id, worktree, was_collapsed) = {
            let tab_ref = tab.read(cx);
            (
                tab_ref.id,
                tab_ref.active_worktree.clone(),
                tab_ref.is_sidebar_collapsed(),
            )
        };
        let was_plugin_view = self.active_plugin_sidebar_view.take().is_some();
        if was_collapsed {
            // Keep the sidebar collapsed and open branch search inside the floating popover.
            self.cancel_nav_popover_hover_tasks();
            self.active_sidebar_panel = settings::SidebarPanel::Local;
            self.sidebar_panel_overrides
                .insert((tab_id, worktree), settings::SidebarPanel::Local);
            self.nav_popover.open = true;
            self.sidebar_view.update(cx, |_, cx| cx.notify());
        } else if self.active_sidebar_panel != settings::SidebarPanel::Local || was_plugin_view {
            self.cancel_nav_popover_hover_tasks();
            self.nav_popover.open = false;
            self.active_sidebar_panel = settings::SidebarPanel::Local;
            self.sidebar_panel_overrides
                .insert((tab_id, worktree), settings::SidebarPanel::Local);
            self.settings_form.settings.dock.sidebar_panel = settings::SidebarPanel::Local;
            self.save_settings();
            self.sidebar_view.update(cx, |_, cx| cx.notify());
        }
        self.sync_sidebar_search_input(window, cx);
        let input = self.search_inputs.sidebar_search_input.clone();
        Self::focus_and_select_all_input(input, window, cx);
        cx.notify();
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
        let input = self.search_inputs.commit_search_input.clone();
        Self::focus_and_select_all_input(input, window, cx);
        cx.notify();
    }

    pub fn clear_commit_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_inputs.commit_search_open = false;
        self.search_inputs.pending_commit_search_reveal = None;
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

    pub(crate) fn active_sidebar_group(&self) -> SidebarGroup {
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
        let was_empty = self
            .search_inputs
            .sidebar_search_input
            .read(cx)
            .value()
            .is_empty();
        self.search_inputs
            .sidebar_search_input
            .update(cx, |input, cx| {
                input.set_value(String::new(), window, cx);
            });
        self.set_sidebar_search_query(String::new(), cx);
        self.focus_handle.focus(window, cx);
        if was_empty && self.is_nav_popover_active(cx) {
            self.dismiss_nav_popover_sidebar(window, cx);
            return;
        }
        cx.notify();
    }
}
