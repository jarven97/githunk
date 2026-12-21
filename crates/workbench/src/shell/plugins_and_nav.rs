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

    /// Registers a [`crate::plugin::WorkbenchPlugin`]. If the plugin also
    /// provides an [`githunk_backend::OriginBackendProvider`], it is
    /// automatically registered into the shell's [`githunk_backend::BackendRouter`].
    pub fn with_plugin(mut self, plugin: Rc<dyn crate::plugin::WorkbenchPlugin>) -> Self {
        if let Some(provider) = plugin.origin_backend() {
            self.services.router.register_provider(provider);
        }
        self.plugins.register(plugin);
        self
    }

    /// Mounts all registered plugins in dependency topological order, syncs
    /// persisted plugin settings, registers any origin backends contributed
    /// during `on_mount`, syncs the global file icon registry, and installs
    /// plugin default keybindings into GPUI.
    pub fn mount_plugins(&mut self, cx: &mut App) {
        if self
            .plugins
            .status(githunk_file_tree::ThemePlugin::ID)
            .is_none()
        {
            self.plugins
                .register(Rc::new(githunk_file_tree::ThemePlugin::new()));
        }
        self.plugins
            .settings_store()
            .replace_all(self.settings_form.settings.plugins.clone());
        self.plugins
            .set_disabled_plugins(self.settings_form.settings.disabled_plugins.iter().cloned());
        self.plugins.set_locale(&i18n::current());
        self.sync_review_settings_from_plugin_store();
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
        if let Some(theme_id) = self.settings_form.settings.file_icon_theme.as_deref() {
            self.plugins.file_icons_mut().set_active_provider(theme_id);
        }
        githunk_file_tree::set_global_file_icon_registry(
            Rc::new(self.plugins.file_icons().clone()),
            cx,
        );
        self.apply_plugin_keybindings_only(cx);
    }

    pub(crate) fn apply_plugin_keybindings_only(&self, cx: &mut App) {
        let plugin_keybindings: Vec<(String, crate::plugin::KeybindingSpec)> = self
            .plugins
            .command_bus()
            .keybindings()
            .into_iter()
            .map(|(id, spec)| (id.to_owned(), spec.clone()))
            .collect();
        let plugin_shortcuts = self.plugins.shortcuts();
        if !plugin_keybindings.is_empty() || !plugin_shortcuts.is_empty() {
            githunk_ui::keymap::apply_plugin_keybindings(
                &plugin_keybindings,
                plugin_shortcuts,
                &self.settings_form.keymap,
                cx,
            );
        }
    }

    pub(crate) fn reapply_all_keybindings(&self, cx: &mut App) {
        githunk_ui::keymap::apply_keybindings(&self.settings_form.keymap, cx);
        self.apply_plugin_keybindings_only(cx);
    }

    pub(crate) fn sync_review_settings_from_plugin_store(&mut self) {
        let store = self.plugins.settings_store();
        if let Some(visible) = store
            .get("review", "show_gutter_annotations")
            .and_then(|v| v.as_bool())
        {
            self.review.annotations_visible = visible;
        }
        if let Some(advance) = store
            .get("review", "auto_update_bookmark")
            .and_then(|v| v.as_bool())
        {
            self.review.bookmark_advance = advance;
        }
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
        match (plugin_id, key) {
            ("review", "show_gutter_annotations") => {
                if let Some(visible) = value.as_bool() {
                    self.review.annotations_visible = visible;
                }
            }
            ("review", "auto_update_bookmark") => {
                if let Some(advance) = value.as_bool() {
                    self.review.bookmark_advance = advance;
                }
            }
            _ => {}
        }
        self.save_settings();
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
    pub fn set_plugin_enabled(
        &mut self,
        plugin_id: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if enabled {
            self.settings_form.settings.disabled_plugins.remove(plugin_id);
            if let Err(err) = self.plugins.activate_plugin(plugin_id, cx) {
                log::warn!("failed to activate plugin '{plugin_id}': {err}");
            }
            self.emit_plugin_event(
                crate::plugin::WorkbenchEvent::PluginActivated {
                    plugin_id: plugin_id.to_owned(),
                },
                cx,
            );
        } else {
            self.settings_form
                .settings
                .disabled_plugins
                .insert(plugin_id.to_owned());
            self.plugins.deactivate_plugin(plugin_id, cx);
            if plugin_id == "activity" && self.tab_state.hub_section == HubSection::Activity {
                self.tab_state.hub_section = HubSection::Workspaces;
            }
            if plugin_id == "terminal"
                && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
            {
                self.bottom_panel.bottom_panel_tab = BottomPanelTab::RepoLog;
                self.bottom_panel.log_panel_open = false;
            }
            self.emit_plugin_event(
                crate::plugin::WorkbenchEvent::PluginDeactivated {
                    plugin_id: plugin_id.to_owned(),
                },
                cx,
            );
        }
        githunk_file_tree::set_global_file_icon_registry(
            Rc::new(self.plugins.file_icons().clone()),
            cx,
        );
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
        let (remotes, head_branch) = tab_ref.snapshot.as_ref().map_or_else(
            || (Vec::new(), None),
            |snapshot| {
                let remotes = snapshot
                    .remotes
                    .iter()
                    .map(|r| (r.name.clone(), r.fetch_url.clone()))
                    .collect();
                let head_branch = (!snapshot.branch.is_empty()).then(|| snapshot.branch.clone());
                (remotes, head_branch)
            },
        );
        Some(crate::plugin::ActiveRepoInfo {
            origin: tab_ref.origin.clone(),
            worktree_path: tab_ref.active_worktree.clone(),
            remotes,
            head_branch,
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
            services: self.plugins.services(),
            settings: self.plugins.settings_store().read_view(plugin_id),
        }
    }

    pub fn plugin_read_context(&self, cx: &App) -> crate::plugin::PluginReadContext<'_> {
        self.plugin_read_context_for("", cx)
    }

    pub fn build_plugin_context(&self, cx: &mut Context<Self>) -> crate::plugin::PluginContext {
        let app_open = cx.weak_entity();
        let app_refresh = cx.weak_entity();
        let app_notify = cx.weak_entity();
        let app_open_sidebar = cx.weak_entity();
        let app_open_clone = cx.weak_entity();
        let nav = Rc::new(AppShellNavigator::new(cx.weak_entity()));
        crate::plugin::PluginContext {
            active_repo: self.active_repo_info(cx),
            host: Arc::clone(&self.host),
            router: Rc::clone(&self.services.router),
            services: Rc::clone(self.plugins.services()),
            settings: self.plugins.settings_store().scoped(""),
            reviews_dir: self.reviews_dir.clone(),
            open_repository: Rc::new(move |origin, path, cx| {
                app_open
                    .update(cx, |app, cx| {
                        app.open_repository_for_origin(origin, path, true, cx);
                        app.sync_remote_connection_badge(cx);
                    })
                    .ok();
            }),
            refresh_active_tab: Rc::new(move |cx| {
                app_refresh
                    .update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
                            app.refresh_tab_with_fetch(tab, cx);
                        }
                    })
                    .ok();
            }),
            notify: Rc::new(move |cx| {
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
            }),
            open_sidebar_view: Rc::new(move |view_id, window, cx| {
                let view_id = view_id.to_owned();
                app_open_sidebar
                    .update(cx, |app, cx| {
                        app.open_plugin_sidebar_view(&view_id, window, cx);
                    })
                    .ok();
            }),
            open_clone_dialog: Rc::new(move |initial_url, window, cx| {
                app_open_clone
                    .update(cx, |app, cx| {
                        app.open_clone_dialog_with_url(initial_url, window, cx);
                    })
                    .ok();
            }),
            nav,
        }
    }

    /// Dispatches a CLI subcommand invocation to the owning plugin registered in
    /// the shell's [`crate::plugin::PluginRegistry`].
    ///
    /// Takes `&Entity<Self>` rather than `&mut self` so the `AppShell` entity
    /// lease is released before plugin execution, allowing [`ShellNavigator`]
    /// methods to safely read or update `AppShell` without re-entrant borrows.
    pub fn dispatch_cli_invocation(
        app: &Entity<Self>,
        invocation: &crate::plugin::CliInvocation,
        window: &mut Window,
        cx: &mut App,
    ) -> crate::plugin::CliOutcome {
        let (normalized, candidates, ctx, settings_store) = app.update(cx, |app, cx| {
            let ctx = app.build_plugin_context(cx);
            let settings_store = Rc::clone(app.plugins.settings_store());
            let (normalized, candidates) = app.plugins.prepare_cli_dispatch(invocation, cx);
            (normalized, candidates, ctx, settings_store)
        });
        for plugin in candidates {
            let scoped_ctx = ctx.with_settings(settings_store.scoped(plugin.id()));
            if let Some(outcome) = plugin.execute_cli_command(&normalized, scoped_ctx, window, cx) {
                return outcome;
            }
        }
        crate::plugin::CliOutcome::error(format!("unknown command: {}", invocation.command))
    }

    pub fn execute_plugin_command(
        &mut self,
        command_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ctx = self.build_plugin_context(cx);
        if self.plugins.dispatch_command(command_id, ctx, window, cx) {
            return;
        }
        // Fallback dispatch for built-in workbench plugin commands whose
        // execution mutates AppShell state directly.
        match command_id {
            "log_panel.open_app_log" => {
                self.set_log_panel_open(true, window, cx);
                self.set_bottom_panel_tab(BottomPanelTab::AppLog, window, cx);
            }
            "log_panel.open_repo_log" => {
                self.set_log_panel_open(true, window, cx);
                self.set_bottom_panel_tab(BottomPanelTab::RepoLog, window, cx);
            }
            "log_panel.open_reflog" => {
                self.set_log_panel_open(true, window, cx);
                self.set_bottom_panel_tab(BottomPanelTab::Reflog, window, cx);
            }
            "activity.open" | "activity.refresh" => {
                self.open_activity(None, window, cx);
            }
            "terminal.toggle" => {
                if self.bottom_panel.log_panel_open
                    && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
                {
                    self.set_log_panel_open(false, window, cx);
                } else {
                    self.set_log_panel_open(true, window, cx);
                    self.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
                }
            }
            "terminal.new_session" => {
                self.set_log_panel_open(true, window, cx);
                self.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
                self.add_terminal_session(window, cx);
            }
            "review.add_comment" => {
                if let Some(path) = self.active_code_file_path(cx) {
                    self.begin_review_comment(
                        review::CommentSelection {
                            path,
                            side: None,
                            start_line: None,
                            end_line: None,
                        },
                        window,
                        cx,
                    );
                }
            }
            "review.start_branch_incremental" => {
                if let Some(branch) = self.active_repo_info(cx).and_then(|repo| repo.head_branch) {
                    self.start_branch_review(branch, review::BranchReviewMode::Incremental, cx);
                }
            }
            "review.start_branch_base" => {
                if let Some(branch) = self.active_repo_info(cx).and_then(|repo| repo.head_branch) {
                    self.start_branch_review(branch, review::BranchReviewMode::Base, cx);
                }
            }
            "review.clear_bookmark" => {
                if let Some(branch) = self.active_repo_info(cx).and_then(|repo| repo.head_branch) {
                    self.clear_branch_bookmark(branch, cx);
                }
            }
            "review.export_multi_repo" => {
                self.open_multi_repo_review_export_dialog(None, window, cx);
            }
            "review.toggle_annotations" => {
                self.toggle_annotations_visible(cx);
            }
            _ => {}
        }
    }

    /// Broadcasts a read-only [`crate::plugin::WorkbenchEvent`] to all active
    /// plugins and records it in the microkernel's [`crate::plugin::EventBus`].
    pub fn emit_plugin_event(
        &mut self,
        event: crate::plugin::WorkbenchEvent,
        cx: &mut Context<Self>,
    ) {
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

    /// Returns all declarative [`crate::plugin::SettingsSectionSpec`] schemas
    /// registered by mounted plugins.
    pub fn plugin_settings_sections(&self) -> &[crate::plugin::SettingsSectionSpec] {
        self.plugins.settings_sections()
    }

    /// Collects read-only [`crate::plugin::DiffGutterAnnotation`] items from
    /// active plugins for the given file path in the active repository.
    pub fn collect_diff_gutter_annotations(
        &self,
        path: &Path,
        cx: &App,
    ) -> Vec<crate::plugin::DiffGutterAnnotation> {
        let rel = path.to_string_lossy();
        self.plugins
            .collect_diff_annotations(rel.as_ref(), &self.plugin_read_context(cx))
    }

    /// Queries active plugins for an inline diff popover anchored in `path`.
    pub fn active_plugin_diff_popover(
        &self,
        path: &Path,
        cx: &App,
    ) -> Option<crate::plugin::DiffInlinePopoverSpec> {
        let rel = path.to_string_lossy();
        self.plugins
            .active_diff_popover(rel.as_ref(), &self.plugin_read_context(cx))
    }

    /// Renders a plugin-provided inline diff popover by `popover_key`.
    pub fn render_plugin_diff_popover(
        &self,
        popover_key: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<gpui_kit::AnyElement> {
        let read_ctx = self.plugin_read_context(cx);
        self.plugins
            .render_diff_popover(popover_key, &read_ctx, window, cx)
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
        if (next - prev).abs() < 0.001 {
            apply_code_diff_font_size_to_window(next, window, cx);
            return;
        }
        self.settings_form.settings.code_diff_font_size = next;
        apply_code_diff_font_size_to_window(next, window, cx);
        self.save_settings();
        cx.notify();
    }
}

/// [`crate::plugin::ShellNavigator`] implementation backed by a weak handle to
/// [`AppShell`], letting CLI and workbench plugins drive navigation without
/// coupling to `AppShell` internals.
pub(super) struct AppShellNavigator {
    app: WeakEntity<AppShell>,
}

impl AppShellNavigator {
    pub(crate) fn new(app: WeakEntity<AppShell>) -> Self {
        Self { app }
    }
}

impl crate::plugin::ShellNavigator for AppShellNavigator {
    fn open_repositories(&self, paths: Vec<PathBuf>, cx: &mut App) {
        let _ = self.app.update(cx, |app, cx| {
            app.open_repositories(paths, cx);
        });
    }

    fn open_and_reveal_commit(
        &self,
        repo_path: PathBuf,
        rev: String,
        cx: &mut App,
    ) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                app.open_and_reveal_revision(repo_path, rev, cx)
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn open_file_blame(
        &self,
        repo_path: PathBuf,
        rel_path: String,
        line: Option<usize>,
        cx: &mut App,
    ) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                app.open_repository(repo_path, cx);
                let Some(tab) = app.active_tab() else {
                    return Err("could not open repository tab".to_owned());
                };
                let path = PathBuf::from(&rel_path);
                if tab.read(cx).snapshot.is_some() {
                    app.open_repo_file(path, cx);
                } else {
                    tab.update(cx, |tab, cx| {
                        tab.open_file_preview(path);
                        tab.error = None;
                        cx.notify();
                    });
                }
                app.file_tree_diff.diff_blame_enabled = true;
                app.file_tree_diff.blame_rev_override = None;
                app.file_tree_diff.blame_rev_stack.clear();
                if let Some(line_no) = line {
                    let pos = DiffLinePosition::new(rel_path, DiffSide::Modified, line_no.max(1));
                    app.set_code_cursor(pos.clone(), cx);
                    app.file_tree_diff.blame_expanded_line = Some(pos);
                } else {
                    app.file_tree_diff.blame_expanded_line = None;
                }
                app.ensure_active_blame_loaded(cx);
                cx.notify();
                Ok(())
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn open_file_history(
        &self,
        repo_path: PathBuf,
        rel_path: String,
        cx: &mut App,
    ) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                app.open_repository(repo_path, cx);
                let Some(tab) = app.active_tab() else {
                    return Err("could not open repository tab".to_owned());
                };
                let path = PathBuf::from(&rel_path);
                if tab.read(cx).snapshot.is_some() {
                    app.open_repo_file(path, cx);
                } else {
                    tab.update(cx, |tab, cx| {
                        tab.open_file_preview(path);
                        tab.error = None;
                        cx.notify();
                    });
                }
                app.file_tree_diff.file_history_open = true;
                app.file_tree_diff.file_history_range = None;
                app.file_tree_diff.file_history_expanded_oid = None;
                app.ensure_active_file_history_loaded(cx);
                cx.notify();
                Ok(())
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn open_workspace(&self, id_or_name: &str, cx: &mut App) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                let matched_id = app
                    .tab_state
                    .workspaces
                    .workspaces()
                    .iter()
                    .find(|ws| ws.id == id_or_name)
                    .or_else(|| {
                        app.tab_state
                            .workspaces
                            .workspaces()
                            .iter()
                            .find(|ws| ws.name.eq_ignore_ascii_case(id_or_name))
                    })
                    .map(|ws| ws.id.clone());
                let Some(workspace_id) = matched_id else {
                    return Err(format!("workspace not found: {id_or_name}"));
                };
                app.open_workspace_repositories(&workspace_id, cx);
                Ok(())
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn list_workspaces(&self, cx: &App) -> Vec<crate::plugin::WorkspaceSummary> {
        self.app
            .upgrade()
            .map(|entity| {
                entity
                    .read(cx)
                    .tab_state
                    .workspaces
                    .workspaces()
                    .iter()
                    .map(|ws| crate::plugin::WorkspaceSummary {
                        id: ws.id.clone(),
                        name: ws.name.clone(),
                        repo_count: ws.repositories.len(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn open_activity(&self, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            if let Some(win) = cx.active_window() {
                let _ = win.update(cx, |_, window, cx| {
                    let _ = app.update(cx, |app, cx| app.open_activity(None, window, cx));
                });
            } else {
                let _ = app.update(cx, |app, cx| {
                    app.tab_state.hub_section = HubSection::Activity;
                    app.open_tool_tab(AppTabId::Hub, cx);
                });
            }
        });
    }

    fn open_settings_page(&self, page_id: &str, cx: &mut App) {
        let app = self.app.clone();
        let page_id = page_id.to_owned();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| app.open_plugin_settings_page(&page_id, cx));
        });
    }

    fn open_terminal(&self, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            if let Some(win) = cx.active_window() {
                let _ = win.update(cx, |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.set_log_panel_open(true, window, cx);
                        app.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
                    });
                });
            }
        });
    }

    fn persist_plugin_settings(&self, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                app.settings_form.settings.plugins = app.plugins.settings_store().snapshot();
                app.save_settings();
                cx.notify();
            });
        });
    }

    fn refresh_activity_summary(&self, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| app.refresh_pet_activity_summary(cx));
        });
    }

    fn set_plugin_enabled(&self, plugin_id: &'static str, enabled: bool, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| app.set_plugin_enabled(plugin_id, enabled, cx));
        });
    }
}

pub(crate) fn parse_hex_oid(hex: &str) -> Option<[u8; 20]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 40 {
        return None;
    }
    let mut out = [0u8; 20];
    for (idx, chunk) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let hi = (chunk[0] as char).to_digit(16)? as u8;
        let lo = (chunk[1] as char).to_digit(16)? as u8;
        out[idx] = (hi << 4) | lo;
    }
    Some(out)
}

pub(crate) fn validate_revision_spec(rev: &str) -> Result<&str, String> {
    let trimmed = rev.trim();
    if trimmed.is_empty() {
        return Err("revision must not be empty".to_owned());
    }
    if trimmed.starts_with('-') || trimmed.contains('\0') {
        return Err(format!("invalid revision '{trimmed}'"));
    }
    Ok(trimmed)
}

impl AppShell {
    /// Opens `work_dir` and reveals the commit denoted by `rev` (full 40-char
    /// SHA, short SHA, branch, tag, or rev expression). Full SHAs reveal
    /// immediately; symbolic/short revisions resolve asynchronously via the
    /// active backend's `AsyncRepoReadService::resolve_ref_hex` so the UI
    /// thread never blocks on a synchronous `git` subprocess and Remote/Web
    /// origins work uniformly.
    pub fn open_and_reveal_revision(
        &mut self,
        work_dir: PathBuf,
        rev: String,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let trimmed = validate_revision_spec(&rev)?.to_owned();
        if let Some(oid) = parse_hex_oid(&trimmed) {
            self.open_and_reveal_commit(work_dir, oid, cx);
            return Ok(());
        }

        self.open_repository(work_dir.clone(), cx);
        let tab = self.active_tab();
        let existing_context = tab
            .as_ref()
            .and_then(|t| t.read(cx).snapshot.as_ref().map(|s| s.context.clone()));
        let bundle = tab
            .as_ref()
            .and_then(|t| self.bundle_for_tab(t, cx))
            .or_else(|| self.bundle_for_origin(&githunk_core::RepoOrigin::Local))
            .ok_or_else(|| "no backend available to resolve revision".to_owned())?;
        let target_tab_id = tab.as_ref().map(|t| t.read(cx).id);
        let commit_spec = format!("{trimmed}^{{commit}}");

        cx.spawn(async move |this, cx| {
            let context = match existing_context {
                Some(ctx) => Ok(ctx),
                None => bundle
                    .read
                    .open_repo_context(work_dir.clone())
                    .await
                    .map_err(|err| err.to_string()),
            };
            let resolved = match context {
                Ok(ctx) => match bundle.read.resolve_ref_hex(ctx.clone(), commit_spec).await {
                    Ok(Some(hex)) => Ok(Some(hex)),
                    Ok(None) => bundle
                        .read
                        .resolve_ref_hex(ctx, trimmed.clone())
                        .await
                        .map_err(|err| err.to_string()),
                    Err(err) => Err(err.to_string()),
                },
                Err(err) => Err(err),
            };

            let _ = this.update(cx, |app, cx| match resolved {
                Ok(Some(hex)) => {
                    if let Some(oid) = parse_hex_oid(&hex) {
                        app.open_and_reveal_commit(work_dir, oid, cx);
                    } else {
                        let msg = format!("unexpected revision output for '{trimmed}': {hex}");
                        app_log::warn("nav", "resolve-rev", msg.clone());
                        if let Some(id) = target_tab_id
                            && let Some(tab) = app.repository_tab(id, cx)
                        {
                            tab.update(cx, |tab, cx| {
                                tab.error = Some(msg);
                                cx.notify();
                            });
                        }
                    }
                }
                Ok(None) => {
                    let msg = format!("unknown revision '{trimmed}' in {}", work_dir.display());
                    app_log::warn("nav", "resolve-rev", msg.clone());
                    if let Some(id) = target_tab_id
                        && let Some(tab) = app.repository_tab(id, cx)
                    {
                        tab.update(cx, |tab, cx| {
                            tab.error = Some(msg);
                            cx.notify();
                        });
                    }
                }
                Err(err) => {
                    let msg = format!("failed to resolve revision '{trimmed}': {err}");
                    app_log::warn("nav", "resolve-rev", msg.clone());
                    if let Some(id) = target_tab_id
                        && let Some(tab) = app.repository_tab(id, cx)
                    {
                        tab.update(cx, |tab, cx| {
                            tab.error = Some(msg);
                            cx.notify();
                        });
                    }
                }
            });
        })
        .detach();

        Ok(())
    }
}

#[cfg(test)]
mod nav_rev_tests {
    use super::{parse_hex_oid, validate_revision_spec};

    #[test]
    fn validate_revision_spec_rejects_empty_flag_and_nul() {
        assert!(validate_revision_spec("").is_err());
        assert!(validate_revision_spec("   ").is_err());
        assert!(validate_revision_spec("--all").is_err());
        assert!(validate_revision_spec("HEAD\0bad").is_err());
        assert_eq!(
            validate_revision_spec("  HEAD~1  ").as_deref(),
            Ok("HEAD~1")
        );
    }

    #[test]
    fn parse_hex_oid_accepts_40_hex_and_rejects_short_or_invalid() {
        let hex = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
        let parsed = parse_hex_oid(hex).expect("valid 40-char hex");
        assert_eq!(parsed[0], 0xa1);
        assert_eq!(parsed[19], 0x78);
        assert!(parse_hex_oid("a1b2c3d").is_none());
        assert!(parse_hex_oid("z1b2c3d4e5f60718293a4b5c6d7e8f9012345678").is_none());
    }
}
