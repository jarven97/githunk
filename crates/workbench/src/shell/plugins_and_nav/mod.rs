use super::*;

impl AppShell {
    pub(crate) fn start_remote_state_watcher(&self, cx: &mut Context<Self>) {
        let router = Rc::clone(&self.services.router);
        cx.spawn(async move |this, cx| {
            while router.wait_for_state_change().await {
                if this
                    .update(cx, |app, cx| {
                        app.sync_remote_connection_badge(cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn bundle_for_origin(
        &self,
        origin: &githunk_core::RepoOrigin,
    ) -> Option<Rc<githunk_backend::RepoServiceBundle>> {
        self.services.router.resolve(origin)
    }

    pub fn bundle_for_tab(
        &self,
        tab: &Entity<RepoTab>,
        cx: &App,
    ) -> Option<Rc<githunk_backend::RepoServiceBundle>> {
        self.bundle_for_origin(&tab.read(cx).origin)
    }

    pub(crate) fn apply_shell_theme(
        &self,
        preference: ThemePreference,
        window: Option<&mut Window>,
        cx: &mut App,
    ) {
        if let Some(callback) = self.platform_callbacks.on_theme_change.as_ref() {
            callback(preference, cx);
        } else {
            apply_theme(preference, window, cx);
        }
    }

    /// Registers a [`crate::plugin::WorkbenchPlugin`]. Origin backends
    /// contributed by plugins are registered into [`githunk_backend::BackendRouter`]
    /// during [`Self::mount_plugins`].
    pub fn with_plugin(mut self, plugin: Rc<dyn crate::plugin::WorkbenchPlugin>) -> Self {
        self.plugins.register(plugin);
        self
    }

    /// Mounts all registered plugins in dependency topological order, syncs
    /// persisted plugin settings, registers any origin backends contributed
    /// during `on_mount`, syncs the global file icon registry, and installs
    /// plugin default keybindings into GPUI.
    pub fn mount_plugins(&mut self, cx: &mut App) {
        self.plugins
            .settings_store()
            .replace_all(self.settings_form.settings.plugins.clone());
        self.plugins
            .set_disabled_plugins(self.settings_form.settings.disabled_plugins.iter().cloned());
        self.plugins.set_locale(&i18n::current());
        match self.plugins.mount_all(cx) {
            Ok(extra_backends) => {
                for provider in extra_backends {
                    self.services.router.register_provider(provider);
                }
            }
            Err(err) => {
                log::warn!("plugin host mount failed: {err}");
            }
        }
        githunk_ui::themes::ThemeService::set_active_icon_theme(
            self.settings_form.settings.file_icon_theme.as_deref(),
            cx,
        );
        self.apply_plugin_keybindings_only(cx);
        self.sync_workspace_catalog(cx);
    }

    pub(crate) fn apply_plugin_keybindings_only(&self, cx: &mut App) {
        let plugin_shortcuts = self.plugins.shortcuts();
        let read_ctx = self.plugin_read_context(cx);
        let command_specs: Vec<(String, githunk_plugin_api::KeybindingSpec)> = self
            .plugins
            .collect_commands(&read_ctx)
            .into_iter()
            .filter_map(|cmd| cmd.default_keybinding.map(|kb| (cmd.id, kb)))
            .collect();
        githunk_ui::keymap::apply_plugin_keybindings(
            &command_specs,
            plugin_shortcuts,
            &self.settings_form.keymap,
            cx,
        );
    }

    pub(crate) fn reapply_all_keybindings(&self, cx: &mut App) {
        githunk_ui::keymap::apply_keybindings(&self.settings_form.keymap, cx);
        self.apply_plugin_keybindings_only(cx);
        let recent_paths = self.tab_state.workspaces.repository_paths();
        let aliases = self.tab_state.workspaces.display_names_map();
        (self.platform_callbacks.on_sync_recent_repos)(&recent_paths, &aliases, None, cx);
    }

    pub fn set_plugin_setting(
        &mut self,
        plugin_id: &str,
        key: &str,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        self.plugins
            .settings_store()
            .set(plugin_id, key, value.clone());
        self.settings_form.settings.plugins = self.plugins.settings_store().snapshot();
        self.schedule_save_settings_debounced(cx);
        self.emit_plugin_event(
            crate::plugin::WorkbenchEvent::PluginSettingChanged {
                plugin_id: plugin_id.to_owned(),
                key: key.to_owned(),
                value,
            },
            cx,
        );
        cx.notify();
    }

    /// Enables or disables a plugin at runtime, persisting the preference,
    /// invoking `on_activate` / `on_deactivate`, updating global icon and
    /// keybinding registries, and broadcasting the transition event.
    pub(crate) fn lease_diff_host(&self, cx: &App) -> plugins_and_nav::DiffHostLeaseGuard {
        self.diff_host.enter_lease(self, cx)
    }

    pub fn set_plugin_enabled(&mut self, plugin_id: &str, enabled: bool, cx: &mut Context<Self>) {
        let _diff_host_lease = self.lease_diff_host(cx);
        if enabled {
            match self.plugins.activate_plugin(plugin_id, cx) {
                Ok(transitioned) => {
                    self.settings_form.settings.disabled_plugins =
                        self.plugins.disabled_plugin_ids();
                    if transitioned {
                        let ctx = self.build_plugin_context(cx);
                        self.plugins.emit_event_silent(
                            crate::plugin::WorkbenchEvent::PluginActivated {
                                plugin_id: plugin_id.to_owned(),
                            },
                            &ctx,
                            cx,
                        );
                    }
                }
                Err(err) => {
                    log::warn!("failed to activate plugin '{plugin_id}': {err}");
                    self.settings_form.settings.disabled_plugins =
                        self.plugins.disabled_plugin_ids();
                }
            }
        } else {
            let deactivated = self.plugins.deactivate_plugin(plugin_id, cx);
            self.settings_form.settings.disabled_plugins = self.plugins.disabled_plugin_ids();
            if let HubSection::Plugin(view_id) = self.tab_state.hub_section
                && (view_id == plugin_id
                    || self.resolve_navigation_page_owner(view_id) == plugin_id)
            {
                self.tab_state.hub_section = HubSection::Workspaces;
            }
            if self.bottom_panel.bottom_panel_tab.is_plugin(plugin_id) {
                self.bottom_panel.bottom_panel_tab = BottomPanelTab::default();
                self.bottom_panel.log_panel_open = false;
                self.bottom_panel.log_panel_minimized = false;
            }
            if deactivated {
                let ctx = self.build_plugin_context(cx);
                self.plugins.emit_event_silent(
                    crate::plugin::WorkbenchEvent::PluginDeactivated {
                        plugin_id: plugin_id.to_owned(),
                    },
                    &ctx,
                    cx,
                );
            }
        }
        self.sync_workspace_catalog(cx);
        self.reapply_all_keybindings(cx);
        self.save_settings();
        cx.notify();
    }

    /// Returns `true` if `plugin_id` is currently enabled (not in `Disabled` state).
    pub fn is_plugin_active_or_lazy(&self, plugin_id: &str) -> bool {
        matches!(
            self.plugins.status(plugin_id),
            Some(crate::plugin::PluginStatus::Active | crate::plugin::PluginStatus::Mounted)
        )
    }

    /// Unmounts all mounted plugins in reverse registration order.
    pub fn unmount_plugins(&mut self, cx: &mut App) {
        self.plugins.unmount_all(cx);
    }

    /// Notifies the plugin host that a lazy view (such as `"terminal"`) opened,
    /// running `on_activate` for any matching `OnViewOpen` plugin.
    pub fn notify_plugin_view_opened(&mut self, view_id: &str, cx: &mut App) {
        self.plugins.notify_view_opened_with_cx(view_id, cx);
    }

    pub fn active_repo_info(&self, cx: &App) -> Option<crate::plugin::ActiveRepoInfo> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let mut worktree_paths = Vec::new();
        let mut push_unique = |path: PathBuf| {
            if !worktree_paths.contains(&path) {
                worktree_paths.push(path);
            }
        };
        push_unique(tab_ref.active_worktree.clone());
        push_unique(tab_ref.path.clone());
        let (remotes, head_branch, repo_context) = tab_ref.snapshot.as_ref().map_or_else(
            || (Vec::new(), None, None),
            |snapshot| {
                push_unique(snapshot.context.work_dir.clone());
                for wt in &snapshot.worktrees {
                    push_unique(wt.path.clone());
                }
                let remotes = snapshot
                    .remotes
                    .iter()
                    .map(|r| (r.name.clone(), r.fetch_url.clone()))
                    .collect();
                let head_branch = (!snapshot.branch.is_empty()).then(|| snapshot.branch.clone());
                (remotes, head_branch, Some(snapshot.context.clone()))
            },
        );
        Some(crate::plugin::ActiveRepoInfo {
            origin: tab_ref.origin.clone(),
            worktree_path: tab_ref.active_worktree.clone(),
            remotes,
            head_branch,
            repo_context,
            worktree_paths,
        })
    }

    pub fn plugin_read_context_for(
        &self,
        plugin_id: &'static str,
        cx: &App,
    ) -> crate::plugin::PluginReadContext<'_> {
        crate::plugin::PluginReadContext {
            active_repo: self.active_repo_info(cx),
            host: &self.host,
            router: &self.services.router,
            services: self.plugins.services().read_view(),
            settings: self.plugins.settings_store().read_view(plugin_id),
            menu_context: Default::default(),
        }
    }

    pub fn plugin_read_context(&self, cx: &App) -> crate::plugin::PluginReadContext<'_> {
        self.plugin_read_context_for("", cx)
    }

    pub fn plugin_read_context_with_menu(
        &self,
        menu_context: crate::plugin::PluginMenuContext,
        cx: &App,
    ) -> crate::plugin::PluginReadContext<'_> {
        crate::plugin::PluginReadContext {
            active_repo: self.active_repo_info(cx),
            host: &self.host,
            router: &self.services.router,
            services: self.plugins.services().read_view(),
            settings: self.plugins.settings_store().read_view(""),
            menu_context,
        }
    }

    pub fn build_plugin_context(&self, cx: &mut Context<Self>) -> crate::plugin::PluginContext {
        let app_open = cx.weak_entity();
        let app_refresh = cx.weak_entity();
        let app_notify = cx.weak_entity();
        let app_open_sidebar = cx.weak_entity();
        let app_open_clone = cx.weak_entity();
        let nav = Rc::new(AppShellNavigator::new(
            cx.weak_entity(),
            Rc::clone(&self.bottom_panel.log_panel_maximized),
        ));
        #[allow(clippy::type_complexity)]
        let finish_command_palette: Option<
            Rc<dyn Fn(Result<(), String>, &mut Window, &mut App)>,
        > = self.command_palette_view.clone().map(|palette_view| {
            Rc::new(
                move |result: Result<(), String>, window: &mut Window, cx: &mut App| {
                    let palette_view = palette_view.clone();
                    window.defer(cx, move |window, cx| {
                        palette_view.update(cx, |view, cx| match result {
                            Ok(()) => view.finish_pending_ok(window, cx),
                            Err(message) => view.finish_pending_error(message, window, cx),
                        });
                        window.refresh();
                    });
                },
            ) as Rc<dyn Fn(Result<(), String>, &mut Window, &mut App)>
        });
        crate::plugin::PluginContext {
            active_repo: self.active_repo_info(cx),
            host: Arc::clone(&self.host),
            router: Rc::clone(&self.services.router),
            services: self.plugins.services().read_view(),
            settings: self.plugins.settings_store().scoped(""),
            open_repository: Rc::new(move |origin, path, cx| {
                let app_open = app_open.clone();
                cx.defer(move |cx| {
                    app_open
                        .update(cx, |app, cx| {
                            app.open_repository_for_origin(origin, path, true, cx);
                            app.sync_remote_connection_badge(cx);
                        })
                        .ok();
                });
            }),
            refresh_active_tab: Rc::new(move |cx| {
                let app_refresh = app_refresh.clone();
                cx.defer(move |cx| {
                    app_refresh
                        .update(cx, |app, cx| {
                            if let Some(tab) = app.active_tab() {
                                app.refresh_tab_with_fetch(tab, cx);
                            }
                        })
                        .ok();
                });
            }),
            notify: Rc::new(move |cx| {
                let app_notify = app_notify.clone();
                cx.defer(move |cx| {
                    app_notify
                        .update(cx, |app, cx| {
                            let plugin_snapshot = app.plugins.settings_store().snapshot();
                            if app.settings_form.settings.plugins != plugin_snapshot {
                                app.settings_form.settings.plugins = plugin_snapshot;
                                app.save_settings();
                            }
                            app.sync_remote_connection_badge(cx);
                            cx.notify();
                        })
                        .ok();
                });
            }),
            open_sidebar_view: Rc::new(move |view_id, window, cx| {
                let view_id = view_id.to_owned();
                let app_open_sidebar = app_open_sidebar.clone();
                window.defer(cx, move |window, cx| {
                    app_open_sidebar
                        .update(cx, |app, cx| {
                            app.open_plugin_sidebar_view(&view_id, window, cx);
                        })
                        .ok();
                });
            }),
            open_clone_dialog: Rc::new(move |initial_url, window, cx| {
                let app_open_clone = app_open_clone.clone();
                window.defer(cx, move |window, cx| {
                    app_open_clone
                        .update(cx, |app, cx| {
                            app.open_clone_dialog_with_url(initial_url, window, cx);
                        })
                        .ok();
                });
            }),
            nav,
            menu_context: Default::default(),
            finish_command_palette,
        }
    }

    /// Dispatches a CLI subcommand invocation to the owning plugin registered in
    /// the shell's [`crate::plugin::PluginHost`].
    ///
    /// Takes `&Entity<Self>` rather than `&mut self` so the `AppShell` entity
    /// lease is released before plugin execution, allowing [`githunk_plugin_api::ShellNavigator`]
    /// methods to safely read or update `AppShell` without re-entrant borrows.
    pub fn dispatch_cli_invocation(
        app: &Entity<Self>,
        invocation: &crate::plugin::CliInvocation,
        window: &mut Window,
        cx: &mut App,
    ) -> crate::plugin::CliOutcome {
        let (normalized, resolved, ctx, settings_store) = app.update(cx, |app, cx| {
            let ctx = app.build_plugin_context(cx);
            let settings_store = Rc::clone(app.plugins.settings_store());
            let (normalized, resolved) = app.plugins.prepare_cli_dispatch(invocation, cx);
            (normalized, resolved, ctx, settings_store)
        });
        if let Some((owner, handler)) = resolved {
            let scoped_ctx = ctx.with_settings(settings_store.scoped(owner));
            return crate::plugin::PluginHost::invoke_cli_handler(
                owner,
                &handler,
                &normalized,
                scoped_ctx,
                window,
                cx,
            );
        }
        crate::plugin::CliOutcome::error(format!("unknown command: {}", invocation.command))
    }

    pub fn execute_plugin_command(
        &mut self,
        command_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(detached) = self.detached_diff_host.as_ref()
            && let Some(parent) = detached.parent.upgrade()
        {
            let tab = self.active_tab();
            let diff_state = self.peek_active_diff_state(cx);
            let blame_file = self.active_loaded_blame_file(cx);
            let code_path = self.active_code_file_path(cx);
            parent.update(cx, |parent, cx| {
                let _lease = parent.diff_host.enter_detached_lease_for_tab(
                    parent,
                    tab.as_ref(),
                    diff_state,
                    blame_file,
                    code_path,
                    cx,
                );
                let ctx = parent.build_plugin_context(cx);
                parent.plugins.dispatch_command(command_id, ctx, window, cx);
            });
            return;
        }
        let _diff_host_lease = self.lease_diff_host(cx);
        let ctx = self.build_plugin_context(cx);
        self.plugins.dispatch_command(command_id, ctx, window, cx);
    }

    pub fn execute_branch_plugin_command(
        &mut self,
        command_id: &str,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _diff_host_lease = self.lease_diff_host(cx);
        let mut ctx = self.build_plugin_context(cx);
        ctx.menu_context.target_branch = Some(branch);
        self.plugins.dispatch_command(command_id, ctx, window, cx);
    }

    pub fn execute_commit_plugin_command(
        &mut self,
        command_id: &str,
        author_email: String,
        author_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _diff_host_lease = self.lease_diff_host(cx);
        let mut ctx = self.build_plugin_context(cx);
        ctx.menu_context.target_commit_author_email = Some(author_email);
        ctx.menu_context.target_commit_author_name = Some(author_name);
        self.plugins.dispatch_command(command_id, ctx, window, cx);
    }

    pub fn execute_workspace_plugin_command(
        &mut self,
        command_id: &str,
        workspace_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _diff_host_lease = self.lease_diff_host(cx);
        let mut ctx = self.build_plugin_context(cx);
        ctx.menu_context.target_workspace_id = Some(workspace_id);
        self.plugins.dispatch_command(command_id, ctx, window, cx);
    }

    /// Broadcasts a read-only [`crate::plugin::WorkbenchEvent`] to all active
    /// plugins and records it in the microkernel's [`crate::plugin::EventBus`].
    pub fn emit_plugin_event(
        &mut self,
        event: crate::plugin::WorkbenchEvent,
        cx: &mut Context<Self>,
    ) {
        let _diff_host_lease = self.lease_diff_host(cx);
        let ctx = self.build_plugin_context(cx);
        self.plugins.emit_event(event, &ctx, cx);
    }

    /// Returns all plugin-contributed views registered for a [`crate::plugin::ViewSlot`].
    pub fn plugin_views_for_slot(
        &self,
        slot: crate::plugin::ViewSlot,
    ) -> Vec<crate::plugin::ViewContribution> {
        self.plugins.views_for_slot(slot)
    }

    /// Returns plugin-contributed views for `slot` that are currently visible
    /// for the active repository/workbench context.
    pub fn visible_plugin_views_for_slot(
        &self,
        slot: crate::plugin::ViewSlot,
        cx: &App,
    ) -> Vec<crate::plugin::ViewContribution> {
        self.plugins
            .visible_views_for_slot(slot, &self.plugin_read_context(cx))
    }

    /// Queries active plugins for dynamic command palette items matching `query`.
    pub fn command_palette_query_commands(
        &self,
        query: &str,
        cx: &App,
    ) -> Vec<ui::PluginCommandItem> {
        self.plugins
            .collect_query_commands(query, &self.plugin_read_context(cx))
            .into_iter()
            .map(|spec| {
                let shortcut = githunk_ui::keymap::display_plugin_shortcut(
                    &spec.id,
                    spec.default_keybinding.as_ref(),
                    self.plugins.shortcuts(),
                    cx,
                );
                crate::plugin::command_spec_to_palette_item(spec, shortcut)
            })
            .collect()
    }

    /// Returns plugin-contributed contextual menu items for a [`crate::plugin::MenuTarget`].
    pub fn plugin_context_menu_items(
        &self,
        target: crate::plugin::MenuTarget,
        cx: &App,
    ) -> Vec<crate::plugin::UiItemContribution> {
        self.plugins.collect_ui_items(
            crate::plugin::UiSlot::ContextMenu(target),
            &self.plugin_read_context(cx),
        )
    }

    /// Returns code-surface contextual menu items contributed by registered
    /// [`crate::plugin::CodeViewExtension`]s.
    pub fn code_context_menu_items(
        &self,
        menu_context: &crate::plugin::CodeMenuContext,
        cx: &App,
    ) -> Vec<crate::plugin::UiItemContribution> {
        if let Some(detached) = self.detached_diff_host.as_ref()
            && let Some(parent) = detached.parent.upgrade()
        {
            let tab = self.active_tab();
            let diff_state = self.peek_active_diff_state(cx);
            let blame_file = self.active_loaded_blame_file(cx);
            let code_path = self.active_code_file_path(cx);
            let parent_ref = parent.read(cx);
            let _lease = parent_ref.diff_host.enter_detached_lease_for_tab(
                parent_ref,
                tab.as_ref(),
                diff_state,
                blame_file,
                code_path,
                cx,
            );
            return parent_ref
                .plugins
                .collect_code_menu_items(menu_context, &parent_ref.plugin_read_context(cx));
        }
        self.plugins
            .collect_code_menu_items(menu_context, &self.plugin_read_context(cx))
    }

    /// Returns all declarative [`crate::plugin::SettingsSectionSpec`] schemas
    /// registered by mounted plugins.
    pub fn plugin_settings_sections(&self) -> &[crate::plugin::SettingsSectionSpec] {
        self.plugins.settings_sections()
    }

    /// Dispatches a diff selection action to active plugins, returning `true`
    /// if a plugin handled it.
    pub fn dispatch_plugin_diff_selection_action(
        &mut self,
        action_id: &str,
        anchor: &crate::plugin::DiffAnchor,
        code_excerpt: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(detached) = self.detached_diff_host.as_ref()
            && let Some(parent) = detached.parent.upgrade()
        {
            let tab = self.active_tab();
            let diff_state = self.peek_active_diff_state(cx);
            let blame_file = self.active_loaded_blame_file(cx);
            let code_path = self.active_code_file_path(cx);
            return parent.update(cx, |parent, cx| {
                let _lease = parent.diff_host.enter_detached_lease_for_tab(
                    parent,
                    tab.as_ref(),
                    diff_state,
                    blame_file,
                    code_path,
                    cx,
                );
                let ctx = parent.build_plugin_context(cx);
                parent.plugins.dispatch_diff_selection_action(
                    action_id,
                    anchor,
                    code_excerpt,
                    ctx,
                    window,
                    cx,
                )
            });
        }
        let _diff_host_lease = self.lease_diff_host(cx);
        let ctx = self.build_plugin_context(cx);
        self.plugins.dispatch_diff_selection_action(
            action_id,
            anchor,
            code_excerpt,
            ctx,
            window,
            cx,
        )
    }

    /// Collects read-only [`crate::plugin::TextDecoration`] items (e.g. `#123`
    /// or `!45` autolinks) from active plugins for the given text.
    pub fn decorate_text(&self, text: &str, cx: &App) -> Vec<crate::plugin::TextDecoration> {
        if let Some(detached) = self.detached_diff_host.as_ref()
            && let Some(parent) = detached.parent.upgrade()
        {
            let parent_ref = parent.read(cx);
            return parent_ref
                .plugins
                .decorate_text(text, &parent_ref.plugin_read_context(cx));
        }
        self.plugins
            .decorate_text(text, &self.plugin_read_context(cx))
    }

    pub fn ui_zoom(&self) -> f32 {
        settings::sanitize_ui_zoom(self.settings_form.settings.ui_zoom)
    }

    pub fn apply_embedded_or_global_ui_zoom(&self, scale: f32, window: &mut Window, cx: &mut App) {
        let scale = settings::sanitize_ui_zoom(scale);
        if let Some(cb) = &self.platform_callbacks.on_ui_zoom_change {
            cx.set_global(CurrentUiZoom(scale));
            cb(scale, cx);
        } else {
            apply_ui_zoom_to_window(scale, window, cx);
        }
    }

    pub fn set_ui_zoom(&mut self, next: f32, window: &mut Window, cx: &mut Context<Self>) {
        let prev = self.ui_zoom();
        let next = settings::sanitize_ui_zoom(next);
        if (next - prev).abs() < 0.001 {
            self.apply_embedded_or_global_ui_zoom(next, window, cx);
            return;
        }
        let ratio = next / prev;
        self.settings_form.settings.ui_zoom = next;
        self.apply_embedded_or_global_ui_zoom(next, window, cx);
        let rem_size = if self.platform_callbacks.on_ui_zoom_change.is_some() {
            BASE_REM_SIZE * next
        } else {
            window.rem_size()
        };
        let min_sidebar = rems(SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
        let max_sidebar = rems(SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
        self.sidebar_expanded_width =
            (self.sidebar_expanded_width * ratio).clamp(min_sidebar, max_sidebar);
        self.settings_form.settings.dock.left_width = Some(f32::from(self.sidebar_expanded_width));
        self.workspace_dock.scale_dock_sizes(ratio, window, cx);
        for (ix, width) in self
            .graph_ui
            .commit_graph_column_widths
            .iter_mut()
            .enumerate()
        {
            if ix != CommitGraphColumn::Description.index() && *width > 0.0 {
                *width *= ratio;
            }
        }
        if self
            .settings_form
            .settings
            .commit_graph_column_widths
            .is_some()
        {
            self.settings_form.settings.commit_graph_column_widths =
                Some(self.graph_ui.commit_graph_column_widths);
        }
        self.save_settings();
        cx.notify();
    }

    pub fn zoom_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = settings::ui_zoom_step_in(self.ui_zoom());
        self.set_ui_zoom(next, window, cx);
    }

    pub fn zoom_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = settings::ui_zoom_step_out(self.ui_zoom());
        self.set_ui_zoom(next, window, cx);
    }

    pub fn zoom_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_ui_zoom(settings::UI_ZOOM_DEFAULT, window, cx);
    }

    pub fn code_font_family(&self) -> String {
        settings::sanitize_code_font_family(&self.settings_form.settings.code_font_family)
    }

    pub fn set_code_font_family(
        &mut self,
        next: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev = self.code_font_family();
        let next = settings::sanitize_code_font_family(&next);
        if let Some(combo) = &self.settings_form.code_font_family_combobox {
            let current_selected = combo.read(cx).selected_value();
            if current_selected.as_deref() != Some(next.as_str()) {
                combo.update(cx, |state, cx| {
                    state.set_selected_values(std::slice::from_ref(&next), window, cx);
                });
            }
        }
        if next == prev {
            apply_code_font_family_to_window(next, window, cx);
            return;
        }
        self.settings_form.settings.code_font_family = next.clone();
        apply_code_font_family_to_window(next, window, cx);
        self.save_settings();
        cx.notify();
    }

    pub fn code_diff_font_size(&self) -> f32 {
        settings::sanitize_code_diff_font_size(self.settings_form.settings.code_diff_font_size)
    }

    pub fn set_code_diff_font_size(
        &mut self,
        next: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev = self.code_diff_font_size();
        let next = settings::sanitize_code_diff_font_size(next);
        let formatted = format!("{}", next.round() as u32);
        if let Some(input) = &self.settings_form.code_diff_font_size_input {
            let current_text = input.read(cx).value().trim().to_owned();
            if current_text
                .parse::<f32>()
                .ok()
                .is_none_or(|v| (v - next).abs() > 0.001)
            {
                input.update(cx, |state, cx| {
                    state.set_value(formatted, window, cx);
                });
            }
        }
        if (next - prev).abs() < 0.001 {
            apply_code_diff_font_size_to_window(next, window, cx);
            return;
        }
        self.settings_form.settings.code_diff_font_size = next;
        apply_code_diff_font_size_to_window(next, window, cx);
        self.schedule_save_settings_debounced(cx);
        cx.notify();
    }
}

mod diff_host;
mod navigator;
pub(crate) use diff_host::{DiffHostLeaseGuard, WorkbenchDiffHostImpl};
pub(super) use navigator::AppShellNavigator;
#[cfg(test)]
pub(super) use navigator::parse_hex_oid;
