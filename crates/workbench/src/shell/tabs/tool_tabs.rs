use super::*;

impl AppShell {
    pub fn show_initial_hub(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.app_tab_index(AppTabId::Hub) {
            self.activate_app_tab(index, cx);
        } else {
            self.tab_state.tabs.push(AppTab::hub());
            self.activate_app_tab(self.tab_state.tabs.len() - 1, cx);
        }
    }

    pub fn open_hub(&mut self, cx: &mut Context<Self>) {
        self.tab_state.open_error = None;
        self.open_tool_tab(AppTabId::Hub, cx);
    }

    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.open_tool_tab(AppTabId::Settings, cx);
    }

    pub fn open_tool_tab(&mut self, id: AppTabId, cx: &mut Context<Self>) {
        if let Some(index) = self.app_tab_index(id) {
            if let Some(active) = self.active_app_tab().map(|tab| tab.id) {
                self.set_tool_return_tab(id, active);
            }
            self.activate_app_tab(index, cx);
            return;
        }
        if let Some(active) = self.active_app_tab().map(|tab| tab.id) {
            self.set_tool_return_tab(id, active);
        }
        self.tab_state.tabs.push(match id {
            AppTabId::Hub => AppTab::hub(),
            AppTabId::Settings => AppTab::settings(),
            AppTabId::Activity => AppTab::activity(),
            AppTabId::Repository(_) => return,
        });
        self.activate_app_tab(self.tab_state.tabs.len() - 1, cx);
    }

    pub fn open_settings_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        self.set_settings_section(section, cx);
        self.open_settings(cx);
    }

    pub fn is_activity_visible(&self) -> bool {
        match self.active_app_tab().map(|tab| tab.id) {
            Some(AppTabId::Activity) => true,
            Some(AppTabId::Hub) => self.tab_state.hub_section == HubSection::Activity,
            _ => false,
        }
    }

    pub fn enabled_hub_navigation_dimensions(&self) -> Vec<githunk_activity::ActivityDimension> {
        self.plugin_views_for_slot(crate::plugin::ViewSlot::NavigationPage)
            .into_iter()
            .filter_map(|view| match view.id {
                githunk_activity::ACTIVITY_ALL_REPOS_VIEW_ID => {
                    Some(githunk_activity::ActivityDimension::AllRepositories)
                }
                githunk_activity::ACTIVITY_AUTHOR_VIEW_ID => {
                    Some(githunk_activity::ActivityDimension::Author)
                }
                githunk_plugin_review_api::REVIEW_REPORT_VIEW_ID => {
                    Some(githunk_activity::ActivityDimension::MonthlyReport)
                }
                _ => None,
            })
            .collect()
    }

    pub fn sync_activity_host_state(&self, cx: &mut App) {
        let open_repo_tabs: Vec<(String, githunk_core::RepoOrigin, PathBuf)> = self
            .repository_tabs()
            .map(|tab| {
                let t = tab.read(cx);
                (
                    t.session_id.clone(),
                    t.origin.clone(),
                    self.persisted_tab_path_for(t),
                )
            })
            .collect();
        let services = self.services.clone();
        let review_store = self
            .plugins
            .services()
            .get::<githunk_plugin_review_api::ReviewStoreServiceKey>();
        let enabled_nav_dimensions = self.enabled_hub_navigation_dimensions();
        let host = Arc::clone(&self.host);
        let workspaces = self.tab_state.workspaces.clone();
        self.activity_host_state.update(cx, |state, _| {
            state.services = services;
            state.review_store = review_store;
            state.enabled_nav_dimensions = enabled_nav_dimensions;
            state.host = host;
            state.open_repo_tabs = open_repo_tabs;
            state.workspaces = workspaces;
        });
    }

    pub fn ensure_activity_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<githunk_activity::ActivityView> {
        self.activity_view_last_active_at = Some(Instant::now());
        self.sync_activity_host_state(cx);
        if let Some(view) = &self.activity_view {
            return view.clone();
        }
        let app_weak = cx.weak_entity();
        let host_state = self.activity_host_state.clone();
        let host = githunk_activity::ActivityHost {
            repo_sources: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |cx| host_state.read(cx).repo_sources()
            }),
            activity_backend: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |cx| host_state.read(cx).activity_backend()
            }),
            async_activity_backend: Some(std::rc::Rc::new({
                let host_state = host_state.clone();
                move |cx| host_state.read(cx).services.activity.clone()
            })),
            ledger_store: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |cx| host_state.read(cx).ledger_store()
            }),
            async_review_store: Some(std::rc::Rc::new({
                let host_state = host_state.clone();
                move |cx| host_state.read(cx).review_store.clone()
            })),
            resolve_review_repo_name: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |record, cx| {
                    host_state.read(cx).resolve_review_repo_display_name(
                        &record.repo_id,
                        record.submodule_path.as_deref(),
                    )
                }
            }),
            resolve_repo_id_for_path: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |path, cx| host_state.read(cx).resolve_repo_id_for_path(path)
            }),
            format_review_markdown: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |record, cx| host_state.read(cx).format_review_record_markdown(record)
            }),
            format_review_markdown_async: Some(std::rc::Rc::new({
                let host_state = host_state.clone();
                move |record, cx| {
                    host_state
                        .read(cx)
                        .format_review_record_markdown_async(record)
                }
            })),
            on_open_hub: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.tab_state.hub_section = HubSection::Workspaces;
                            if let Some(view) = app.activity_view.clone() {
                                app.activity_view_last_active_at = Some(Instant::now());
                                view.update(cx, |view, cx| view.set_visible(false, cx));
                            }
                            app.open_hub(cx);
                        })
                        .ok();
                    });
                }
            }),
            on_open_repo: std::rc::Rc::new({
                let app = app_weak.clone();
                move |work_dir, _, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| app.open_repository(work_dir, cx))
                            .ok();
                    });
                }
            }),
            on_reveal_commit: std::rc::Rc::new({
                let app = app_weak.clone();
                move |work_dir, oid, _, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| app.open_and_reveal_commit(work_dir, oid, cx))
                            .ok();
                    });
                }
            }),
            on_open_review_target: std::rc::Rc::new({
                let app = app_weak.clone();
                move |record, first_path, _, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.open_review_record_target(&record, first_path, cx)
                        })
                        .ok();
                    });
                }
            }),
            on_filter_author_in_repo: std::rc::Rc::new({
                let app = app_weak.clone();
                move |work_dir, emails, _, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.open_repository(work_dir.clone(), cx);
                            if let Some(tab) = app.active_tab() {
                                let lower_emails: HashSet<String> =
                                    emails.iter().map(|e| e.trim().to_lowercase()).collect();
                                let identities: Vec<String> = tab
                                    .read(cx)
                                    .commit_authors()
                                    .iter()
                                    .filter(|author| {
                                        lower_emails.contains(&author.email.trim().to_lowercase())
                                    })
                                    .map(|author| author.identity.clone())
                                    .collect();
                                if !identities.is_empty() {
                                    tab.update(cx, |tab, _| {
                                        tab.set_commit_author_filter(&identities)
                                    });
                                }
                                cx.notify();
                            }
                        })
                        .ok();
                    });
                }
            }),
            on_open_alias_settings: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.open_settings_section(SettingsSection::Activity, cx);
                        })
                        .ok();
                    });
                }
            }),
            on_create_alias_group: std::rc::Rc::new({
                let app = app_weak.clone();
                move |name, emails, window, cx| {
                    let app = app.clone();
                    window.defer(cx, move |window, cx| {
                        app.update(cx, |app, cx| {
                            app.add_author_alias_group_with_values(name, emails, window, cx);
                            app.open_settings_section(SettingsSection::Activity, cx);
                        })
                        .ok();
                    });
                }
            }),
            on_update_preferences: std::rc::Rc::new({
                let app = app_weak.clone();
                move |prefs, _, cx| {
                    let app = app.clone();
                    // Defer so ActivityView methods called synchronously from
                    // inside `&mut AppShell` (e.g. `select_dimension`,
                    // `set_sidebar_collapsed`) never re-entrantly lease `AppShell`.
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.settings_form
                                .settings
                                .activity
                                .apply_activity_preferences(&prefs);
                            app.save_settings();
                            cx.notify();
                        })
                        .ok();
                    });
                }
            }),
            on_export_file: std::rc::Rc::new({
                let app = app_weak.clone();
                let host = self.host.clone();
                move |filename, bytes, _, cx| {
                    export_preview::export_file_bytes_with_host(
                        "activity",
                        filename,
                        bytes,
                        host.clone(),
                        cx,
                    );
                    let _ = app.update(cx, |_, cx| cx.notify());
                }
            }),
            on_preview_markdown: std::rc::Rc::new({
                let host = self.host.clone();
                move |title, filename, markdown, window, cx| {
                    export_preview::open_markdown_preview_dialog(
                        title,
                        filename,
                        markdown,
                        host.clone(),
                        window,
                        cx,
                    );
                }
            }),
            on_notify_toast: std::rc::Rc::new(move |msg, _, _| {
                app_log::info("activity", "notice", msg);
            }),
            extra_card_renderers: self
                .plugin_views_for_slot(crate::plugin::ViewSlot::ActivityExtraCard)
                .into_iter()
                .map(|view| {
                    let app = app_weak.clone();
                    let plugin_id = view.plugin_id;
                    let render = view.render;
                    std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
                        let entity = app.upgrade()?;
                        let (active_repo, host, router, services, settings) = {
                            let shell = entity.read(cx);
                            (
                                shell.active_repo_info(cx),
                                Arc::clone(&shell.host),
                                std::rc::Rc::clone(&shell.services.router),
                                std::rc::Rc::clone(shell.plugins.services()),
                                shell.plugins.settings_store().read_view(plugin_id),
                            )
                        };
                        let read_ctx = crate::plugin::PluginReadContext {
                            active_repo,
                            host: &host,
                            router: &router,
                            services: &services,
                            settings,
                            menu_context: Default::default(),
                        };
                        Some((render)(&read_ctx, window, cx))
                    }) as githunk_activity::ActivityExtraCardRendererFn
                })
                .collect(),
            on_activity_summary: Some(std::rc::Rc::new({
                let app = app_weak.clone();
                move |summary, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.update_pet_activity_summary(summary, cx);
                        })
                        .ok();
                    });
                }
            })),
            enabled_nav_dimensions: Some(std::rc::Rc::new({
                let host_state = host_state.clone();
                move |cx| host_state.read(cx).enabled_nav_dimensions.clone()
            })),
            render_monthly_report: Some(std::rc::Rc::new({
                let app = app_weak.clone();
                move |props, callbacks, window, cx| {
                    let renderer = app.upgrade().and_then(|entity| {
                        entity
                            .read(cx)
                            .plugins
                            .services()
                            .get::<githunk_plugin_review_api::ReviewMonthlyReportRendererKey>()
                    });
                    renderer.map(|r| r.render_report(props, callbacks, window, cx))
                }
            })),
        };

        let prefs = self
            .settings_form
            .settings
            .activity
            .to_activity_preferences();
        let cache_dir = self.activity_cache_dir.clone();
        let reviews_dir = self.reviews_dir.clone();
        let view = cx.new(|cx| {
            githunk_activity::ActivityView::new(prefs, cache_dir, reviews_dir, host, window, cx)
        });
        view.update(cx, |view, cx| view.refresh(false, cx));
        self.activity_view = Some(view.clone());
        view
    }

    pub fn open_activity(
        &mut self,
        target: Option<githunk_activity::ActivityLaunchTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.ensure_activity_view(window, cx);
        self.tab_state.hub_section = HubSection::Activity;
        self.open_tool_tab(AppTabId::Hub, cx);
        view.update(cx, |view, cx| {
            view.set_visible(true, cx);
            if let Some(target) = target {
                view.open_target(target, cx);
            } else {
                view.refresh_if_needed(cx);
            }
        });
    }

    pub fn invalidate_activity_repo(&mut self, common_dir: &Path, cx: &mut Context<Self>) {
        self.sync_activity_host_state(cx);
        if let Some(view) = self.activity_view.clone() {
            if self.is_activity_visible() {
                view.update(cx, |view, cx| view.invalidate_repo(common_dir, cx));
            } else {
                view.update(cx, |view, _| view.mark_repo_dirty(common_dir));
                self.schedule_pet_activity_summary_refresh(cx);
            }
        } else {
            self.schedule_pet_activity_summary_refresh(cx);
        }
    }

    pub fn open_and_reveal_commit(
        &mut self,
        work_dir: PathBuf,
        oid: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        self.open_repository(work_dir, cx);
        if let Some(tab) = self.active_tab() {
            let (tab_id, has_history) = {
                let tab = tab.read(cx);
                (tab.id, tab.history().is_some())
            };
            if has_history {
                self.reveal_sidebar_commit(tab_id, oid, cx);
            } else {
                self.graph_ui.pending_reveal = Some((tab_id, oid));
            }
        }
    }

    pub fn open_review_record_target(
        &mut self,
        record: &githunk_plugin_review_api::ReviewRecord,
        first_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let open_match = self.repository_tabs().find(|tab| {
            let t = tab.read(cx);
            t.session_id == record.repo_id
                || self.tab_state.workspaces.repo_id_for_origin_and_path_with(
                    &t.origin,
                    &self.persisted_tab_path_for(t),
                    |p| {
                        if t.origin.is_local() {
                            self.host.normalize_path(p)
                        } else {
                            githunk_platform::normalize_lexical_path(p)
                        }
                    },
                ) == Some(record.repo_id.as_str())
        });
        if let Some(tab) = open_match {
            let (tab_id, origin, root_path) = {
                let t = tab.read(cx);
                (t.id, t.origin.clone(), self.persisted_tab_path_for(t))
            };
            if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id)) {
                self.activate_app_tab(index, cx);
            }
            let canonical_root = self.normalize_path_for_origin(&origin, &root_path);
            if let Some(sub) = record.submodule_path.as_deref() {
                if let Some(sub_path) = Self::resolve_submodule_entry_path(
                    self.host.as_ref(),
                    &origin,
                    &canonical_root,
                    Path::new(sub),
                ) {
                    let already_in_sub = {
                        let current = tab.read(cx).active_worktree.clone();
                        self.normalize_path_for_origin(&origin, &current) == sub_path
                    };
                    if !already_in_sub {
                        self.switch_view(tab_id, sub_path, vec![canonical_root], cx);
                    }
                }
            } else if !tab.read(cx).parent_stack.is_empty() {
                self.switch_view(tab_id, canonical_root, Vec::new(), cx);
            }
        } else {
            let Some(entry) = self
                .tab_state
                .workspaces
                .repo_entry(&record.repo_id)
                .cloned()
            else {
                return;
            };
            let canonical_root = self.normalize_path_for_origin(&entry.origin, &entry.path);
            if let Some(sub) = record.submodule_path.as_deref()
                && let Some(sub_path) = Self::resolve_submodule_entry_path(
                    self.host.as_ref(),
                    &entry.origin,
                    &canonical_root,
                    Path::new(sub),
                )
            {
                self.open_repository_for_origin(entry.origin, canonical_root, true, cx);
                if let Some(tab) = self.active_tab() {
                    let tab_id = tab.read(cx).id;
                    self.enter_submodule(tab_id, sub_path, cx);
                }
            } else {
                self.open_repository_for_origin(entry.origin, canonical_root, true, cx);
            }
        }

        if let Some(tab) = self.active_tab() {
            let (tab_id, has_history) = {
                let tab = tab.read(cx);
                (tab.id, tab.history().is_some())
            };
            if has_history {
                if let Some(svc) = self
                    .plugins
                    .services()
                    .get::<githunk_plugin_review_api::ReviewRuntimeServiceKey>()
                {
                    svc.restore_record(record, first_path, cx);
                }
            } else {
                self.graph_ui.pending_review_restore = Some((tab_id, record.clone(), first_path));
            }
        }
    }

    pub fn set_tool_return_tab(&mut self, id: AppTabId, active: AppTabId) {
        if id == active {
            return;
        }
        if self.tab_state.tool_return_tabs.get(&active) == Some(&id) {
            self.tab_state.tool_return_tabs.remove(&active);
        }
        self.tab_state.tool_return_tabs.insert(id, active);
    }

    pub fn activate_app_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tab_state.tabs.len() {
            return;
        }
        let was_activity_visible = self.is_activity_visible();
        let previous_repo_tab = self.active_tab();
        self.reset_blame_view();
        self.reset_code_pointer_state();
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::DiffViewCleared, cx);
        self.tab_state.active_tab = Some(index);
        if let Some(active_repo) = self.active_repo_info(cx) {
            self.emit_plugin_event(
                crate::plugin::WorkbenchEvent::TabActivated {
                    origin: active_repo.origin,
                    worktree_path: active_repo.worktree_path,
                    branch: active_repo.head_branch,
                },
                cx,
            );
        }
        if self.is_activity_visible() {
            self.activity_view_last_active_at = Some(Instant::now());
            if let Some(view) = self.activity_view.clone() {
                view.update(cx, |view, cx| {
                    view.set_visible(true, cx);
                    view.refresh_if_needed(cx);
                });
            }
        } else if was_activity_visible && let Some(view) = self.activity_view.clone() {
            self.activity_view_last_active_at = Some(Instant::now());
            view.update(cx, |view, cx| view.set_visible(false, cx));
        }
        self.graph_ui.pending_reveal = None;
        self.tab_state.pending_tab_bar_scroll = Some(self.tab_state.tabs[index].id);
        if self.tab_state.tabs[index].id != AppTabId::Settings {
            self.settings_form.recording_keymap_action = None;
            self.host.set_global_hotkey_paused(false);
        }
        match self.tab_state.tabs[index].id {
            AppTabId::Repository(_) => {
                if let Some(tab) = self.active_tab() {
                    self.tab_state.tab_activation_seq += 1;
                    let seq = self.tab_state.tab_activation_seq;
                    let now = Instant::now();
                    let (tab_id, worktree, path) = tab.update(cx, |tab, _| {
                        tab.last_active_seq = seq;
                        tab.last_active_at = now;
                        (
                            tab.id,
                            tab.active_worktree.clone(),
                            tab.active_worktree.display().to_string(),
                        )
                    });
                    self.active_sidebar_panel = self
                        .sidebar_panel_overrides
                        .get(&(tab_id, worktree))
                        .copied()
                        .unwrap_or(settings::SidebarPanel::Local);
                    self.sanitize_active_plugin_sidebar_view(cx);
                    app_log::info("app", "switch-tab", path);
                    if self
                        .plugins
                        .settings_store()
                        .get("pet", "activity_scope")
                        .and_then(|v| v.as_str().map(|s| s == "current_repository"))
                        .unwrap_or(false)
                    {
                        self.refresh_pet_activity_summary(cx);
                    }
                }
            }
            AppTabId::Hub => {
                app_log::info("app", "switch-tab", "hub");
                self.graph_ui
                    .commit_graph_view
                    .update(cx, |view, cx| view.clear(cx));
            }
            AppTabId::Settings => {
                app_log::info("app", "switch-tab", "settings");
                self.graph_ui
                    .commit_graph_view
                    .update(cx, |view, cx| view.clear(cx));
                self.refresh_settings_storage_summaries(cx);
            }
            AppTabId::Activity => {
                app_log::info("app", "switch-tab", "activity");
                self.graph_ui
                    .commit_graph_view
                    .update(cx, |view, cx| view.clear(cx));
            }
        }
        self.graph_ui.commit_graph_offset_y = 0.0;
        self.graph_ui
            .commit_graph_scroll
            .set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)));
        // Stamp deactivation time on the tab we just left so its idle TTL
        // counts from when the user switched away; when switching to another
        // repository tab, also trim reloadable caches so warm tabs stay lean.
        if let Some(prev) = previous_repo_tab {
            let switching_to_other_repo = self.active_tab().is_some_and(|next| next != prev);
            let left_prev = self.active_tab().as_ref() != Some(&prev);
            if left_prev {
                let keep_warm = self
                    .capabilities_for_origin(&prev.read(cx).origin)
                    .prefers_warm_cache;
                let now = Instant::now();
                prev.update(cx, |tab, _| {
                    tab.last_active_at = now;
                    if switching_to_other_repo && !keep_warm {
                        tab.trim_inactive();
                    }
                });
                self.clear_file_preview_editor();
                self.file_tree_diff
                    .diff_center_view
                    .update(cx, |view, _| view.clear());
                if self
                    .file_tree_diff
                    .conflict_model
                    .as_ref()
                    .is_none_or(|model| model.manual_override.is_none())
                {
                    self.clear_conflict_editor_state();
                }
            }
        }
        // A tab restored from the previous session or parked while inactive has
        // no snapshot yet: transparently reload its repository now that it is on screen.
        let pending_load = self.active_tab().and_then(|tab| {
            let state = tab.read(cx);
            (state.snapshot.is_none() && self.tab_state.restored_tabs.contains(&state.id))
                .then(|| (tab.clone(), state.id, state.active_worktree.clone()))
        });
        if let Some((tab, id, path)) = pending_load {
            self.tab_state.restored_tabs.remove(&id);
            tab.update(cx, |tab, cx| {
                tab.begin_unpark();
                cx.notify();
            });
            self.start_repository_load(id, path, false, cx);
        }
        self.enforce_warm_repository_budget(cx);
        self.watch_active(cx);
        if let Some(tab) = self.active_tab() {
            let path = self.persisted_tab_path_for(tab.read(cx));
            self.tab_state.last_active_repository = Some(path);
            self.sync_file_tree(cx);
            self.sync_commit_file_tree(cx);
            if self.active_sidebar_panel == settings::SidebarPanel::FileTree
                && !tab.read(cx).is_sidebar_collapsed()
            {
                if tab.read(cx).snapshot.is_some()
                    && !tab.read(cx).repo_files_loaded()
                    && !tab.read(cx).repo_files_loading()
                {
                    self.load_repo_files(tab.clone(), cx);
                } else {
                    self.sync_repo_file_tree(cx);
                }
            }
            if tab.read(cx).snapshot.is_some()
                && tab.read(cx).center_view() == CenterView::FilePreview
                && tab.read(cx).file_preview().is_none()
                && let Some(preview_path) = tab.read(cx).file_preview_path().map(Path::to_path_buf)
            {
                self.open_repo_file(preview_path, cx);
            }
            self.load_active_diff(tab.clone(), cx);
            if let Some(target) = tab.read(cx).comparison_target() {
                self.load_comparison_files(tab.clone(), target, cx);
            } else if let Some(oid) = tab.read(cx).selected_commit() {
                self.load_commit_files(tab.clone(), oid, cx);
            }
            if tab.read(cx).history_needs_load() {
                self.load_history(tab, cx);
            }
        }
        self.sync_recent_repositories(cx);
        self.sync_remote_connection_badge(cx);
        self.sync_terminal_visibility(cx);
        cx.notify();
    }
}
