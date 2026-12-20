use super::*;

impl AppShell {
    pub fn toggle_workspace_home_collapsed(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        if self
            .tab_state
            .workspaces
            .toggle_home_collapsed(workspace_id)
        {
            self.save_workspaces(cx);
            let expanded = self
                .tab_state
                .workspaces
                .get(workspace_id)
                .is_some_and(|ws| !ws.collapsed_in_home);
            if expanded {
                self.ensure_hub_repo_statuses(false, cx);
            }
            cx.notify();
        }
    }

    pub fn toggle_workspace_tabbar_collapsed(
        &mut self,
        workspace_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self
            .tab_state
            .workspaces
            .toggle_tabbar_collapsed(workspace_id)
        {
            self.save_workspaces(cx);
            cx.notify();
        }
    }

    pub fn set_workspace_tabbar_collapsed(
        &mut self,
        workspace_id: &str,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .tab_state
            .workspaces
            .set_tabbar_collapsed(workspace_id, collapsed)
        {
            self.save_workspaces(cx);
            cx.notify();
        }
    }

    /// Jumps to the previous (`direction < 0`) or next (`direction > 0`)
    /// workspace group in the tab bar's visual display order, expanding the
    /// target group if collapsed and activating its first open tab.
    pub fn switch_workspace_group(&mut self, direction: isize, cx: &mut Context<Self>) {
        if direction == 0 {
            return;
        }
        let repo_tabs: Vec<(usize, Option<String>)> = self
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(idx, tab)| {
                let repo = tab.repository.as_ref()?.read(cx);
                let ws_id = self
                    .tab_state
                    .workspaces
                    .workspace_for_repo_id(&repo.session_id)
                    .map(|ws| ws.id.clone());
                Some((idx, ws_id))
            })
            .collect();

        // Build groups in the exact same order as `titlebar.rs`:
        // configured workspaces with open tabs, followed by ungrouped tabs (if any).
        let mut groups: Vec<(Option<String>, Vec<usize>)> = Vec::new();
        for ws in self.tab_state.workspaces.workspaces() {
            let member_indices: Vec<usize> = repo_tabs
                .iter()
                .filter_map(|(idx, ws_id)| {
                    (ws_id.as_deref() == Some(ws.id.as_str())).then_some(*idx)
                })
                .collect();
            if !member_indices.is_empty() {
                groups.push((Some(ws.id.clone()), member_indices));
            }
        }
        let ungrouped: Vec<usize> = repo_tabs
            .iter()
            .filter_map(|(idx, ws_id)| ws_id.is_none().then_some(*idx))
            .collect();
        if !ungrouped.is_empty() {
            groups.push((None, ungrouped));
        }

        if groups.len() < 2 {
            return;
        }

        let current_group_idx = self.tab_state.active_tab.and_then(|active_idx| {
            groups
                .iter()
                .position(|(_, indices)| indices.contains(&active_idx))
        });

        let target_group_idx = match current_group_idx {
            Some(idx) => {
                let len = groups.len() as isize;
                ((idx as isize + direction).rem_euclid(len)) as usize
            }
            None if direction > 0 => 0,
            None => groups.len() - 1,
        };

        let (target_ws_id, target_indices) = &groups[target_group_idx];
        let Some(&first_tab_idx) = target_indices.first() else {
            return;
        };
        if let Some(ws_id) = target_ws_id {
            self.set_workspace_tabbar_collapsed(ws_id, false, cx);
        }
        self.activate_app_tab(first_tab_idx, cx);
    }

    pub fn open_workspace_repositories(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        let default_origin = self.default_origin();
        let Some(repos): Option<Vec<(githunk_core::RepoOrigin, PathBuf)>> =
            self.tab_state.workspaces.get(workspace_id).map(|ws| {
                ws.repositories
                    .iter()
                    .filter_map(|id| {
                        self.tab_state.workspaces.repo_entry(id).map(|entry| {
                            let origin = if entry.origin.is_local() && !default_origin.is_local() {
                                default_origin.clone()
                            } else {
                                entry.origin.clone()
                            };
                            (origin, entry.path.clone())
                        })
                    })
                    .collect()
            })
        else {
            return;
        };
        for (index, (origin, repo)) in repos.into_iter().enumerate() {
            if index == 0 {
                self.open_repository_for_origin(origin, repo, true, cx);
            } else {
                self.open_repository_lazy_for_origin(origin, repo, cx);
            }
        }
        self.sync_recent_repositories(cx);
        self.sync_remote_connection_badge(cx);
        cx.notify();
    }

    pub fn close_workspace_tabs(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        let indices: Vec<usize> = self
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(idx, tab)| {
                let repo = tab.repository.as_ref()?.read(cx);
                self.tab_state
                    .workspaces
                    .workspace_for_repo_id(&repo.session_id)
                    .is_some_and(|ws| ws.id == workspace_id)
                    .then_some(idx)
            })
            .rev()
            .collect();
        for idx in indices {
            self.close_tab(idx, cx);
        }
    }

    pub fn toggle_tab_bar_display_mode(&mut self, cx: &mut Context<Self>) {
        self.settings_form.settings.tab_bar_display_mode =
            match self.settings_form.settings.tab_bar_display_mode {
                TabBarDisplayMode::WorkspaceGroups => TabBarDisplayMode::Flat,
                TabBarDisplayMode::Flat => TabBarDisplayMode::WorkspaceGroups,
            };
        self.save_settings();
        cx.notify();
    }

    pub fn open_path_in_app(&mut self, target: &Path, app_id: &'static str) {
        app_log::info("app", "open-in", format!("{app_id} {}", target.display()));
        if let Err(error) = self.host.open_in_external_app(Some(app_id), target) {
            log::warn!("Could not open {} in {app_id}: {error}", target.display());
            app_log::warn(
                "app",
                "open-in-failed",
                format!("{app_id} {}: {error}", target.display()),
            );
        }
    }

    pub fn select_and_open_path_in_app(
        &mut self,
        target: &Path,
        app_id: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.open_in_app.as_deref() != Some(app_id) {
            self.settings_form.settings.open_in_app = Some(app_id.to_owned());
            self.save_settings();
            cx.notify();
        }
        self.open_path_in_app(target, app_id);
    }

    pub fn select_and_open_repo_relative_path_in_app(
        &mut self,
        relative: &Path,
        app_id: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let worktree = tab.read(cx).active_worktree.clone();
        let target = if relative.is_absolute() {
            relative.to_path_buf()
        } else {
            worktree.join(relative)
        };
        self.select_and_open_path_in_app(&target, app_id, cx);
    }

    pub fn append_open_with_menu_for_path(
        app_weak: WeakEntity<AppShell>,
        menu: gpui_kit::component::menu::PopupMenu,
        target: PathBuf,
        is_repo_relative: bool,
        window: &mut Window,
        cx: &mut Context<gpui_kit::component::menu::PopupMenu>,
    ) -> gpui_kit::component::menu::PopupMenu {
        let allowed = app_weak.upgrade().is_some_and(|app| {
            let app_ref = app.read(cx);
            app_ref.host.capabilities().can_open_in_external_app
                && (!is_repo_relative
                    || app_ref
                        .active_tab_capabilities(cx)
                        .is_some_and(|c| c.supports_local_filesystem))
        });
        if !allowed {
            return menu;
        }
        let snapshot = app_weak
            .upgrade()
            .map(|app| {
                let app_ref = app.read(cx);
                app_ref.host.external_apps_snapshot(
                    app_ref.settings_form.settings.open_in_app.as_deref(),
                    false,
                )
            })
            .unwrap_or_default();
        githunk_ui::ui::external_apps::append_open_with_menu_items(
            menu,
            &snapshot,
            window,
            cx,
            std::rc::Rc::new(move |app_id, _, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        if is_repo_relative {
                            app.select_and_open_repo_relative_path_in_app(&target, app_id, cx);
                        } else {
                            app.select_and_open_path_in_app(&target, app_id, cx);
                        }
                    })
                    .ok();
            }),
        )
    }

    pub fn open_active_repo_in_app(&mut self, app_id: &'static str, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let worktree = tab.read(cx).active_worktree.clone();
        self.open_path_in_app(&worktree, app_id);
    }

    pub fn select_and_open_in_app(&mut self, app_id: &'static str, cx: &mut Context<Self>) {
        if self.settings_form.settings.open_in_app.as_deref() != Some(app_id) {
            self.settings_form.settings.open_in_app = Some(app_id.to_owned());
            self.save_settings();
            cx.notify();
        }
        self.open_active_repo_in_app(app_id, cx);
    }

    /// Starts the session: brings back the repositories from the last run (or
    /// the welcome page when there are none) and warms up external app icons and
    /// login shell environment via the platform callbacks.
    pub fn start_session(&mut self, cx: &mut Context<Self>) {
        self.mount_plugins(cx);
        let icon_app = cx.weak_entity();
        let host = Arc::clone(&self.host);
        cx.spawn(async move |_, cx| {
            let should_notify = cx
                .background_executor()
                .spawn(async move { host.warm_external_apps_cache() })
                .await;
            if should_notify {
                icon_app.update(cx, |_, cx| cx.notify()).ok();
            }
        })
        .detach();
        if let Some(warmup) = self.platform_callbacks.on_warmup_environment.clone() {
            let app_weak = cx.weak_entity();
            let on_ready: std::rc::Rc<dyn Fn(&mut App)> = std::rc::Rc::new(move |cx| {
                let app_weak = app_weak.clone();
                // Defer so hosts that invoke `on_ready` synchronously during
                // `start_session` never re-entrantly lease `AppShell`.
                cx.defer(move |cx| {
                    let _ = app_weak.update(cx, |app, cx| {
                        app.sync_activity_host_state(cx);
                        cx.notify();
                    });
                });
            });
            warmup(on_ready, cx);
        }
        self.finish_startup(cx);
    }

    pub fn finish_startup(&mut self, cx: &mut Context<Self>) {
        if self.has_recent_repositories() {
            self.restore_repositories(cx);
        } else {
            self.show_initial_hub(cx);
        }
        self.schedule_startup_pet_activity_summary_refresh(cx);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn push_test_repository_tab(
        &mut self,
        id: u64,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) {
        let (preferred_id, origin, root_path) = {
            let state = tab.read(cx);
            (
                state.session_id.clone(),
                state.origin.clone(),
                self.persisted_tab_path_for(state),
            )
        };
        let host = Arc::clone(&self.host);
        let canonical_id = self.tab_state.workspaces.record_repository_with_origin(
            origin.clone(),
            &root_path,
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
            tab.set_session_id(canonical_id);
            tab.mark_session_confirmed();
        });
        self.tab_state.tabs.push(AppTab::repository(id, tab));
    }
}
