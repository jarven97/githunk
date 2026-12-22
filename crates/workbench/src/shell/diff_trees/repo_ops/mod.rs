mod rebase_bisect_tags;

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
                self.refresh_tab_scoped(tab, githunk_core::WatchScope::WORKTREES_META, true, cx);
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

    pub fn is_plugin_sidebar_view_visible(&self, view_id: &str, cx: &App) -> bool {
        self.visible_plugin_views_for_slot(crate::plugin::ViewSlot::SidebarSection, cx)
            .iter()
            .any(|v| v.id == view_id)
    }

    /// Clears `active_plugin_sidebar_view` when the currently active plugin
    /// sidebar view is no longer visible for the active repository/tab.
    pub fn sanitize_active_plugin_sidebar_view(&mut self, cx: &App) -> bool {
        let Some(view_id) = self.active_plugin_sidebar_view.as_deref() else {
            return false;
        };
        if self.is_plugin_sidebar_view_visible(view_id, cx) {
            return false;
        }
        self.active_plugin_sidebar_view = None;
        true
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
        if !self.is_plugin_sidebar_view_visible(view_id, cx) {
            return;
        }
        self.notify_plugin_view_opened(view_id, cx);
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
        if !self.is_plugin_sidebar_view_visible(view_id, cx) {
            return;
        }
        let was_collapsed = tab.read(cx).is_sidebar_collapsed();
        let same_view = self.active_plugin_sidebar_view.as_deref() == Some(view_id);
        let next_collapsed = if was_collapsed { false } else { same_view };
        self.notify_plugin_view_opened(view_id, cx);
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

    pub fn build_activity_bar_items(&self, cx: &App) -> Vec<ui::ActivityBarItem> {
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

        let visible_plugin_views =
            self.visible_plugin_views_for_slot(crate::plugin::ViewSlot::SidebarSection, cx);
        let active_visible_plugin_view = self
            .active_plugin_sidebar_view
            .as_deref()
            .filter(|id| visible_plugin_views.iter().any(|v| v.id == *id));

        let mut by_id: HashMap<String, ui::ActivityBarItem> = HashMap::new();
        let mut available_ids: Vec<String> = Vec::new();
        for (panel, tooltip) in builtin_tooltips {
            let id = panel.activity_bar_id().to_owned();
            let active = active_visible_plugin_view.is_none() && self.active_sidebar_panel == panel;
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

        for view in visible_plugin_views {
            let id = format!("plugin-sidebar:{}", view.id);
            let active = active_visible_plugin_view == Some(view.id);
            available_ids.push(id.clone());
            by_id.insert(
                id.clone(),
                ui::ActivityBarItem {
                    id,
                    icon: view.icon,
                    tooltip: view
                        .resolved_title(self.plugins.current_locale())
                        .to_owned(),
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
            .build_activity_bar_items(cx)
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
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.read.list_repository_files(context).await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                let _ = app.update(cx, |app, cx| {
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
            let _ = app.update(cx, |app, cx| {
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
        options: githunk_core::SearchOptions,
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
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .read
                .load_repo_file_content(context, path)
                .await
                .map_err(|err| err.to_string());
            if !slot.is_current(slot_gen) {
                return;
            }
            let _ = app.update(cx, |app, cx| {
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
}
