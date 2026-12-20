use super::*;

impl AppShell {
    pub fn select_sidebar_panel(
        &mut self,
        panel: settings::SidebarPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        let next_collapsed = if was_collapsed || was_plugin_view {
            false
        } else {
            self.active_sidebar_panel == panel
        };
        self.active_sidebar_panel = panel;
        self.sidebar_panel_overrides
            .insert((tab_id, worktree), panel);
        self.settings_form.settings.dock.left_collapsed = next_collapsed;
        self.save_settings();

        tab.update(cx, |tab, cx| {
            tab.set_sidebar_collapsed(next_collapsed);
            cx.notify();
        });
        let width = self.sidebar_expanded_width;
        self.workspace_dock
            .set_sidebar_width(next_collapsed, width, window, cx);

        if !next_collapsed && panel == settings::SidebarPanel::FileTree {
            if !tab.read(cx).repo_files_loaded() && !tab.read(cx).repo_files_loading() {
                self.load_repo_files(tab, cx);
            } else {
                self.sync_repo_file_tree(cx);
            }
        } else {
            if !next_collapsed
                && panel == settings::SidebarPanel::Worktrees
                && tab
                    .read(cx)
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.worktrees.len() > 1)
            {
                self.refresh_tab_scoped(
                    tab,
                    githunk_git_types::WatchScope::WORKTREES_META,
                    true,
                    cx,
                );
            }
            self.sidebar_view.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    pub fn select_activity_bar_item(
        &mut self,
        target: ui::ActivityBarTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            ui::ActivityBarTarget::Builtin(panel) => self.select_sidebar_panel(panel, window, cx),
            ui::ActivityBarTarget::PluginView(view_id) => {
                self.toggle_plugin_sidebar_view(&view_id, window, cx);
            }
        }
    }

    pub fn open_plugin_sidebar_view(
        &mut self,
        view_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.notify_plugin_view_opened(view_id);
        self.active_plugin_sidebar_view = Some(view_id.to_owned());
        self.settings_form.settings.dock.left_collapsed = false;
        self.save_settings();
        tab.update(cx, |tab, cx| {
            tab.set_sidebar_collapsed(false);
            cx.notify();
        });
        let width = self.sidebar_expanded_width;
        self.workspace_dock
            .set_sidebar_width(false, width, window, cx);
        cx.notify();
    }

    pub fn toggle_plugin_sidebar_view(
        &mut self,
        view_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let was_collapsed = tab.read(cx).is_sidebar_collapsed();
        let same_view = self.active_plugin_sidebar_view.as_deref() == Some(view_id);
        let next_collapsed = if was_collapsed { false } else { same_view };
        self.notify_plugin_view_opened(view_id);
        self.active_plugin_sidebar_view = Some(view_id.to_owned());
        self.settings_form.settings.dock.left_collapsed = next_collapsed;
        self.save_settings();
        tab.update(cx, |tab, cx| {
            tab.set_sidebar_collapsed(next_collapsed);
            cx.notify();
        });
        let width = self.sidebar_expanded_width;
        self.workspace_dock
            .set_sidebar_width(next_collapsed, width, window, cx);
        cx.notify();
    }

    pub fn build_activity_bar_items(&self) -> Vec<ui::ActivityBarItem> {
        let builtin_tooltips = [
            (
                settings::SidebarPanel::Local,
                t!("sidebar.branches").to_string(),
            ),
            (
                settings::SidebarPanel::Stashes,
                t!("sidebar.stashes").to_string(),
            ),
            (settings::SidebarPanel::Tags, t!("sidebar.tags").to_string()),
            (
                settings::SidebarPanel::Worktrees,
                t!("sidebar.worktrees").to_string(),
            ),
            (
                settings::SidebarPanel::Submodules,
                t!("sidebar.submodules").to_string(),
            ),
            (
                settings::SidebarPanel::FileTree,
                t!("sidebar.activity_file_tree").to_string(),
            ),
        ];

        let mut by_id: HashMap<String, ui::ActivityBarItem> = HashMap::new();
        let mut available_ids: Vec<String> = Vec::new();
        for (panel, tooltip) in builtin_tooltips {
            let id = panel.activity_bar_id().to_owned();
            let active =
                self.active_plugin_sidebar_view.is_none() && self.active_sidebar_panel == panel;
            available_ids.push(id.clone());
            by_id.insert(
                id.clone(),
                ui::ActivityBarItem {
                    id,
                    icon: ui::builtin_activity_bar_icon(panel),
                    tooltip,
                    target: ui::ActivityBarTarget::Builtin(panel),
                    active,
                },
            );
        }

        for view in self.plugin_views_for_slot(crate::plugin::ViewSlot::SidebarSection) {
            let id = format!("plugin-sidebar:{}", view.id);
            let active = self.active_plugin_sidebar_view.as_deref() == Some(view.id);
            available_ids.push(id.clone());
            by_id.insert(
                id.clone(),
                ui::ActivityBarItem {
                    id,
                    icon: view.icon,
                    tooltip: view.title,
                    target: ui::ActivityBarTarget::PluginView(view.id.to_owned()),
                    active,
                },
            );
        }

        let ordered_ids = settings::merge_activity_bar_order(
            &self.settings_form.settings.dock.activity_bar_order,
            &available_ids,
        );
        ordered_ids
            .into_iter()
            .filter_map(|id| by_id.remove(&id))
            .collect()
    }

    pub fn reorder_activity_bar_item(
        &mut self,
        dragged_id: String,
        target_id: String,
        edge: ui::ActivityBarDropEdge,
        cx: &mut Context<Self>,
    ) {
        let current_ids: Vec<String> = self
            .build_activity_bar_items()
            .into_iter()
            .map(|item| item.id)
            .collect();
        let next = settings::reorder_activity_bar_ids(
            &current_ids,
            &dragged_id,
            &target_id,
            edge == ui::ActivityBarDropEdge::After,
        );
        self.activity_bar_drag_indicator = None;
        if next != current_ids {
            self.settings_form.settings.dock.activity_bar_order = next;
            self.save_settings();
        }
        cx.notify();
    }

    pub fn load_repo_files(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree, generation)) = tab.update(cx, |tab, cx| {
            if tab.repo_files_loading() {
                return None;
            }
            let context = tab.snapshot.as_ref()?.context.clone();
            tab.set_repo_files_loading(true);
            cx.notify();
            Some((tab.id, context, tab.active_worktree.clone(), tab.generation))
        }) else {
            return;
        };
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.read.list_repository_files(context).await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, cx| {
                            if tab.active_worktree == worktree && tab.generation == generation {
                                tab.set_repo_files_loading(false);
                                cx.notify();
                            }
                        });
                    }
                });
                return;
            }
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let accepted = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree || tab.generation != generation {
                        tab.set_repo_files_loading(false);
                        return false;
                    }
                    match result {
                        Ok(files) => {
                            tab.set_repo_files(files);
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            tab.set_repo_files_loading(false);
                            tab.error = Some(error.to_string());
                            cx.notify();
                            false
                        }
                    }
                });
                if accepted {
                    app.sync_repo_file_tree(cx);
                }
            });
        })
        .detach();
    }

    pub fn sync_repo_file_tree(&mut self, cx: &mut Context<Self>) {
        const REPO_FILE_TREE_ASYNC_THRESHOLD: usize = 2_000;
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (id, worktree, files_len) = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone(), tab.repo_files().len())
        };
        let view = self.file_tree_diff.repo_file_tree_view;
        let query = self.search_inputs.repo_files_search_query.clone();
        let options = self.search_inputs.repo_files_search_options;
        let revision = (id, worktree, files_len, view, query.clone(), options);
        if self.file_tree_diff.repo_file_tree_revision.as_ref() == Some(&revision) {
            return;
        }
        self.file_tree_diff.repo_file_tree_revision = Some(revision.clone());
        let files = tab.read(cx).repo_files_arc();
        if cfg!(any(test, feature = "test-support")) || files_len <= REPO_FILE_TREE_ASYNC_THRESHOLD
        {
            match githunk_file_tree::build_repo_file_items_with_options(
                &files,
                &self.file_tree_diff.repo_file_expanded_items,
                view,
                &query,
                options,
            ) {
                Ok(items) => {
                    self.search_inputs.repo_files_search_error = None;
                    self.file_tree_diff.repo_files_all_expanded =
                        githunk_file_tree::repo_items_all_expanded(
                            &files,
                            &self.file_tree_diff.repo_file_expanded_items,
                        );
                    self.file_tree_diff.repo_file_tree.update(cx, |tree, cx| {
                        set_tree_items_preserving_scroll(tree, items, cx);
                    });
                }
                Err(err) => {
                    self.search_inputs.repo_files_search_error = Some(err);
                    self.file_tree_diff.repo_file_tree.update(cx, |tree, cx| {
                        tree.set_items(Vec::new(), cx);
                    });
                }
            }
            cx.notify();
            return;
        }
        let expanded = self.file_tree_diff.repo_file_expanded_items.clone();
        let slot = self.git_slots.repo_file_tree.clone();
        let slot_gen = slot.next();
        cx.spawn(async move |app, cx| {
            let prepared = cx
                .background_executor()
                .spawn(async move {
                    githunk_file_tree::prepare_repo_file_tree_with_options(
                        &files, &expanded, view, &query, options,
                    )
                })
                .await;
            if !slot.is_current(slot_gen) {
                return;
            }
            app.update(cx, |app, cx| {
                if app.file_tree_diff.repo_file_tree_revision.as_ref() != Some(&revision) {
                    return;
                }
                match prepared {
                    Ok(prepared) => {
                        app.search_inputs.repo_files_search_error = None;
                        let all_expanded = prepared.all_expanded;
                        let items = prepared.into_tree_items();
                        app.file_tree_diff.repo_files_all_expanded = all_expanded;
                        app.file_tree_diff.repo_file_tree.update(cx, |tree, cx| {
                            set_tree_items_preserving_scroll(tree, items, cx);
                        });
                    }
                    Err(err) => {
                        app.search_inputs.repo_files_search_error = Some(err);
                        app.file_tree_diff.repo_file_tree.update(cx, |tree, cx| {
                            tree.set_items(Vec::new(), cx);
                        });
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn ensure_repo_files_status_maps(
        &mut self,
        cx: &Context<Self>,
    ) -> Arc<ui::ChangeStatusMaps> {
        let Some(tab) = self.active_tab() else {
            self.file_tree_diff.repo_files_status_revision = None;
            self.file_tree_diff.repo_files_status_maps = Arc::default();
            return Arc::clone(&self.file_tree_diff.repo_files_status_maps);
        };
        let revision = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone(), tab.generation)
        };
        if self.file_tree_diff.repo_files_status_revision.as_ref() != Some(&revision) {
            let maps = ui::build_change_status_maps(tab.read(cx).changes());
            self.file_tree_diff.repo_files_status_maps = Arc::new(maps);
            self.file_tree_diff.repo_files_status_revision = Some(revision);
        }
        Arc::clone(&self.file_tree_diff.repo_files_status_maps)
    }

    pub fn set_repo_file_tree_view(&mut self, view: ui::FileTreeView, cx: &mut Context<Self>) {
        if self.file_tree_diff.repo_file_tree_view == view {
            return;
        }
        self.file_tree_diff.repo_file_tree_view = view;
        self.file_tree_diff.repo_file_tree_revision = None;
        self.sync_repo_file_tree(cx);
    }

    pub fn set_all_repo_file_items_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        if expanded {
            if let Some(tab) = self.active_tab() {
                self.file_tree_diff.repo_file_expanded_items =
                    githunk_file_tree::repo_file_expansion_ids(tab.read(cx).repo_files());
            }
        } else {
            self.file_tree_diff.repo_file_expanded_items.clear();
        }
        self.file_tree_diff.repo_file_tree_revision = None;
        self.sync_repo_file_tree(cx);
    }

    pub fn set_repo_files_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        const REPO_FILES_SEARCH_DEBOUNCE_MS: u64 = 250;
        if self.search_inputs.repo_files_search_query == query {
            return;
        }
        self.search_inputs.repo_files_search_query = query.clone();
        self.file_tree_diff.repo_file_tree_revision = None;
        self.search_inputs.repo_files_search_debounce_gen = self
            .search_inputs
            .repo_files_search_debounce_gen
            .wrapping_add(1);
        let debounce_gen = self.search_inputs.repo_files_search_debounce_gen;
        if cfg!(any(test, feature = "test-support")) || query.trim().is_empty() {
            self.sync_repo_file_tree(cx);
            return;
        }
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(REPO_FILES_SEARCH_DEBOUNCE_MS))
                .await;
            app.update(cx, |app, cx| {
                if app.search_inputs.repo_files_search_debounce_gen == debounce_gen {
                    app.sync_repo_file_tree(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn set_repo_files_search_options(
        &mut self,
        options: githunk_git_types::SearchOptions,
        cx: &mut Context<Self>,
    ) {
        if self.search_inputs.repo_files_search_options == options {
            return;
        }
        self.search_inputs.repo_files_search_options = options;
        self.file_tree_diff.repo_file_tree_revision = None;
        self.sync_repo_file_tree(cx);
    }

    pub fn open_repo_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.reset_blame_view();
        self.reset_code_pointer_state();
        self.file_tree_diff.file_history_range = None;
        self.file_tree_diff.file_history_expanded_oid = None;
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        self.file_tree_diff.file_preview_editor_key = None;
        let Some((id, context, worktree, generation, preview_generation)) =
            tab.update(cx, |tab, cx| {
                let context = tab.snapshot.as_ref()?.context.clone();
                let preview_generation = tab.open_file_preview(path.clone());
                tab.error = None;
                cx.notify();
                Some((
                    tab.id,
                    context,
                    tab.active_worktree.clone(),
                    tab.generation,
                    preview_generation,
                ))
            })
        else {
            return;
        };
        cx.notify();
        let slot = self.git_slots.file_preview.clone();
        let slot_gen = slot.next();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .read
                .load_repo_file_content(context, path)
                .await
                .map_err(|err| err.to_string());
            if !slot.is_current(slot_gen) {
                return;
            }
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.generation != generation || tab.active_worktree != worktree {
                        return;
                    }
                    match result {
                        Ok(preview) => {
                            tab.apply_file_preview(preview_generation, preview);
                        }
                        Err(error) => {
                            tab.error = Some(error);
                        }
                    }
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_interactive_rebase(
        &mut self,
        tab: Entity<RepoTab>,
        base_oid: [u8; 20],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let base_hex = githunk_git_types::oid_hex(&base_oid);
        let app = cx.entity();
        let window_handle = window.window_handle();
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("rebase.loading_plan").to_string());
            tab.error = None;
            cx.notify();
            tab.begin_operation()
        });
        cx.spawn(async move |_, cx| {
            let base_for_load = base_hex.clone();
            let result = bundle
                .advanced
                .load_rebase_plan(context, base_for_load)
                .await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            if window_handle
                .update(cx, |_, window, cx| {
                    app.update(cx, |app, cx| {
                        let Some(current) = app.repository_tab(id, cx) else {
                            return;
                        };
                        let accepted = current.update(cx, |tab, _cx| {
                            if tab.active_worktree != worktree
                                || !tab.accepts_operation(operation_generation)
                            {
                                return false;
                            }
                            tab.finish_operation(operation_generation)
                        });
                        if !accepted {
                            return;
                        }
                        match result {
                            Ok(items) => {
                                let app_weak = cx.weak_entity();
                                let tab_for_submit = current.clone();
                                ui::open_interactive_rebase_dialog(
                                    base_hex,
                                    items,
                                    std::rc::Rc::new(move |base, plan, cx| {
                                        app_weak
                                            .update(cx, |app, cx| {
                                                app.execute_interactive_rebase_plan(
                                                    tab_for_submit.clone(),
                                                    base,
                                                    plan,
                                                    cx,
                                                );
                                            })
                                            .ok();
                                    }),
                                    window,
                                    cx,
                                );
                            }
                            Err(err) => {
                                current.update(cx, |tab, cx| {
                                    tab.error = Some(err.to_string());
                                    cx.notify();
                                });
                            }
                        }
                    });
                })
                .is_err()
            {
                app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
            }
        })
        .detach();
    }

    pub fn execute_interactive_rebase_plan(
        &mut self,
        tab: Entity<RepoTab>,
        base_oid: String,
        plan: Vec<githunk_git_types::RebasePlanItem>,
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("rebase.running").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .advanced
                .execute_interactive_rebase(context, Some(base_oid), plan)
                .await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let (accepted, succeeded) = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return (false, false);
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed(
                                "git",
                                "interactive-rebase",
                                "completed".to_string(),
                                started,
                            );
                            tab.notice = Some(t!("rebase.completed").to_string());
                            let finished = tab.finish_operation(operation_generation);
                            (finished, finished)
                        }
                        Err(err) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "interactive-rebase",
                                err.to_string(),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return (false, false);
                            }
                            tab.error = Some(err.to_string());
                            cx.notify();
                            (true, false)
                        }
                    }
                });
                if accepted {
                    if succeeded {
                        app.suppress_watcher_after_internal_op();
                    }
                    app.refresh_tab(current, cx);
                }
            });
        })
        .detach();
    }

    pub fn continue_rebase_tab(&mut self, tab: &Entity<RepoTab>, cx: &mut Context<Self>) {
        self.run_rebase_step(tab.clone(), false, cx);
    }

    pub fn skip_rebase_tab(&mut self, tab: &Entity<RepoTab>, cx: &mut Context<Self>) {
        self.run_rebase_step(tab.clone(), true, cx);
    }

    fn run_rebase_step(&mut self, tab: Entity<RepoTab>, skip: bool, cx: &mut Context<Self>) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let busy_label = if skip {
            t!("rebase.skipping").to_string()
        } else {
            t!("rebase.continuing").to_string()
        };
        let done_label = if skip {
            t!("rebase.skipped").to_string()
        } else {
            t!("rebase.continued").to_string()
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(busy_label);
            tab.active_toolbar_op = Some(if skip {
                state::ActiveToolbarOperation::SkipRebase
            } else {
                state::ActiveToolbarOperation::ContinueRebase
            });
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = if skip {
                bundle.advanced.skip_rebase(context).await
            } else {
                bundle.advanced.continue_rebase(context).await
            };
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let (accepted, succeeded) = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return (false, false);
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => {
                            tab.notice = Some(done_label);
                            cx.notify();
                            (true, true)
                        }
                        Err(err) => {
                            tab.error = Some(err.to_string());
                            cx.notify();
                            (true, false)
                        }
                    }
                });
                if accepted {
                    if succeeded {
                        app.pet_git_event(githunk_pet::PetGitEvent::RebaseSuccess, cx);
                        app.suppress_watcher_after_internal_op();
                    }
                    app.refresh_tab(current, cx);
                }
            });
        })
        .detach();
    }

    pub fn ensure_reflog_loaded(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            self.bottom_panel.reflog_entries.clear();
            self.bottom_panel.reflog_error = None;
            self.bottom_panel.reflog_loading = false;
            self.bottom_panel.reflog_loaded_scope = None;
            return;
        };
        let Some((id, origin, context, worktree, generation)) =
            tab.read(cx).snapshot.as_ref().map(|s| {
                let tab_ref = tab.read(cx);
                (
                    tab_ref.id,
                    tab_ref.origin.clone(),
                    s.context.clone(),
                    tab_ref.active_worktree.clone(),
                    tab_ref.generation,
                )
            })
        else {
            return;
        };
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            return;
        };
        let scope = (id, worktree.clone(), generation);
        if !force
            && (self.bottom_panel.reflog_loading
                || self.bottom_panel.reflog_loaded_scope.as_ref() == Some(&scope))
        {
            return;
        }
        self.bottom_panel.reflog_loading = true;
        self.bottom_panel.reflog_error = None;
        self.bottom_panel.reflog_loaded_scope = Some(scope.clone());
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.advanced.load_reflog(context, 100).await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                app.update(cx, |app, _| {
                    if app.bottom_panel.reflog_loaded_scope.as_ref() == Some(&scope) {
                        app.bottom_panel.reflog_loading = false;
                    }
                });
                return;
            }
            app.update(cx, |app, cx| {
                if app.bottom_panel.reflog_loaded_scope.as_ref() != Some(&scope) {
                    return;
                }
                app.bottom_panel.reflog_loading = false;
                match result {
                    Ok(entries) => {
                        app.bottom_panel.reflog_entries = entries;
                        app.bottom_panel.reflog_error = None;
                    }
                    Err(err) => {
                        app.bottom_panel.reflog_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn recover_reflog_entry(
        &mut self,
        oid: [u8; 20],
        action: ui::ReflogRecoveryAction,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("reflog.recovering").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let oid_hex = githunk_git_types::oid_hex(&oid);
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = match action {
                ui::ReflogRecoveryAction::Checkout => {
                    bundle.write.checkout_commit(context, oid_hex).await
                }
                ui::ReflogRecoveryAction::CreateBranch(name) => {
                    bundle.write.create_branch(context, name, oid_hex).await
                }
                ui::ReflogRecoveryAction::ResetMixed => {
                    bundle
                        .advanced
                        .reset_commit(context, oid_hex, githunk_git_types::ResetMode::Mixed)
                        .await
                }
            };
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => {
                            tab.notice = Some(t!("reflog.recovered").to_string());
                            app.bottom_panel.reflog_loaded_scope = None;
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
                if app.bottom_panel.bottom_panel_tab == BottomPanelTab::Reflog
                    && !app.bottom_panel.log_panel_minimized
                {
                    app.ensure_reflog_loaded(true, cx);
                }
            });
        })
        .detach();
    }

    pub fn start_bisect_good(
        &mut self,
        tab: Entity<RepoTab>,
        good_oid: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("bisect.starting").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let good_hex = githunk_git_types::oid_hex(&good_oid);
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .advanced
                .bisect_start(context, "HEAD".to_owned(), good_hex)
                .await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut bisect_event: Option<githunk_pet::PetGitEvent> = None;
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(msg) => {
                            let is_found =
                                msg.to_ascii_lowercase().contains("is the first bad commit");
                            bisect_event = Some(if is_found {
                                githunk_pet::PetGitEvent::BisectFound
                            } else {
                                githunk_pet::PetGitEvent::BisectMarked
                            });
                            let summary = msg.lines().next().unwrap_or("").to_owned();
                            tab.notice = Some(summary.clone());
                            app.graph_ui.bisect_last_message = Some(summary);
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                if let Some(event) = bisect_event {
                    app.pet_git_event(event, cx);
                }
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }

    pub fn bisect_mark_active(
        &mut self,
        mark: githunk_git_types::BisectMark,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("bisect.marking").to_string());
            tab.active_toolbar_op = Some(match mark {
                githunk_git_types::BisectMark::Good => state::ActiveToolbarOperation::BisectGood,
                githunk_git_types::BisectMark::Bad => state::ActiveToolbarOperation::BisectBad,
                githunk_git_types::BisectMark::Skip => state::ActiveToolbarOperation::BisectSkip,
            });
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.advanced.bisect_mark(context, mark).await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut bisect_event: Option<githunk_pet::PetGitEvent> = None;
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(msg) => {
                            let is_found =
                                msg.to_ascii_lowercase().contains("is the first bad commit");
                            bisect_event = Some(if is_found {
                                githunk_pet::PetGitEvent::BisectFound
                            } else {
                                githunk_pet::PetGitEvent::BisectMarked
                            });
                            let summary = msg.lines().next().unwrap_or("").to_owned();
                            tab.notice = Some(summary.clone());
                            app.graph_ui.bisect_last_message = Some(summary);
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                if let Some(event) = bisect_event {
                    app.pet_git_event(event, cx);
                }
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }

    pub fn bisect_reset_active(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("bisect.resetting").to_string());
            tab.active_toolbar_op = Some(state::ActiveToolbarOperation::BisectReset);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.advanced.bisect_reset(context).await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => {
                            app.graph_ui.bisect_last_message = None;
                            tab.notice = Some(t!("bisect.reset_done").to_string());
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }

    pub fn render_bisect_banner(
        &self,
        tab: &Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tab_ref = tab.read(cx);
        let snapshot = tab_ref.snapshot.as_ref()?;
        if !snapshot.bisect_in_progress {
            return None;
        }
        let head_short = tab_ref
            .snapshot
            .as_ref()
            .and_then(|s| s.head)
            .map(|oid| githunk_git_types::oid_hex(&oid)[..7].to_owned())
            .unwrap_or_else(|| "HEAD".to_owned());
        let busy = tab_ref.busy.is_some();
        let active_op = tab_ref.active_toolbar_op;
        let colors = cx.theme().colors;
        let detail = self.graph_ui.bisect_last_message.clone();
        Some(
            div()
                .debug_selector(|| "graph-bisect-banner".into())
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .py_1p5()
                .px_3()
                .bg(colors.warning.opacity(0.12))
                .border_b_1()
                .border_color(colors.border)
                .text_xs()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.warning)
                        .child(t!("bisect.banner_title", oid = head_short).to_string()),
                )
                .when_some(detail, |row, msg| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(colors.muted_foreground)
                            .child(msg),
                    )
                })
                .when(self.graph_ui.bisect_last_message.is_none(), |row| {
                    row.child(div().flex_1())
                })
                .child(
                    Button::new("bisect-mark-good")
                        .label(t!("bisect.good").to_string())
                        .secondary()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectGood))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_mark_active(githunk_git_types::BisectMark::Good, cx);
                        })),
                )
                .child(
                    Button::new("bisect-mark-bad")
                        .label(t!("bisect.bad").to_string())
                        .danger()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectBad))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_mark_active(githunk_git_types::BisectMark::Bad, cx);
                        })),
                )
                .child(
                    Button::new("bisect-mark-skip")
                        .label(t!("bisect.skip").to_string())
                        .ghost()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectSkip))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_mark_active(githunk_git_types::BisectMark::Skip, cx);
                        })),
                )
                .child(
                    Button::new("bisect-reset")
                        .label(t!("bisect.reset").to_string())
                        .ghost()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectReset))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_reset_active(cx);
                        })),
                )
                .into_any_element(),
        )
    }

    pub fn apply_conventional_commit_preset(&mut self, kind: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        tab.update(cx, |tab, cx| {
            let (summary, description) = ui::split_commit_message(tab.commit_message());
            let next_summary = ui::apply_conventional_commit_type(&summary, kind);
            let joined = ui::join_commit_message(&next_summary, &description);
            tab.set_commit_message(joined);
            cx.notify();
        });
        cx.notify();
    }

    pub fn load_commit_template_into_box(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.read.load_commit_template(context).await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                return;
            }
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree {
                        return;
                    }
                    match result {
                        Ok(Some(template)) => {
                            tab.set_commit_message(template);
                            tab.notice = Some(t!("commit.template_loaded").to_string());
                        }
                        Ok(None) => {
                            tab.notice = Some(t!("commit.template_missing").to_string());
                        }
                        Err(err) => {
                            tab.error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn delete_local_tag_tab(
        &mut self,
        tab: Entity<RepoTab>,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        self.run_tag_delete_op(tab, tag, None, false, cx);
    }

    pub fn delete_remote_tag_tab(
        &mut self,
        tab: Entity<RepoTab>,
        remote: String,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        self.run_tag_delete_op(tab, tag, Some(remote), false, cx);
    }

    pub fn delete_tag_everywhere_tab(
        &mut self,
        tab: Entity<RepoTab>,
        remote: String,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        self.run_tag_delete_op(tab, tag, Some(remote), true, cx);
    }

    fn run_tag_delete_op(
        &mut self,
        tab: Entity<RepoTab>,
        tag: String,
        remote: Option<String>,
        delete_local_too: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let busy_label = if remote.is_some() {
            t!("commit_menu.deleting_remote_tag").to_string()
        } else {
            t!("sidebar_menu.deleting_tag").to_string()
        };
        let done_label = match (&remote, delete_local_too) {
            (Some(_), true) => t!("commit_menu.tag_deleted_everywhere", name = &tag).to_string(),
            (Some(remote), false) => t!(
                "commit_menu.remote_tag_deleted",
                name = &tag,
                remote = remote
            )
            .to_string(),
            (None, _) => t!("sidebar_menu.tag_deleted", name = &tag).to_string(),
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(busy_label);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = match (remote, delete_local_too) {
                (Some(remote), true) => {
                    match bundle
                        .write
                        .delete_remote_tag(context.clone(), remote, tag.clone())
                        .await
                    {
                        Ok(()) => bundle.write.delete_tag(context, tag).await,
                        Err(err) => Err(err),
                    }
                }
                (Some(remote), false) => bundle.write.delete_remote_tag(context, remote, tag).await,
                (None, _) => bundle.write.delete_tag(context, tag).await,
            };
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => tab.notice = Some(done_label),
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }
}
