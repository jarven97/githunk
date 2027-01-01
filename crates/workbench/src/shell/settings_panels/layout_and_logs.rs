use super::*;

impl AppShell {
    /// Applies remote settings, keymap, workspaces, and discovered repositories
    /// loaded asynchronously after connecting to a remote WebSocket server.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_remote_bootstrap_state(
        &mut self,
        origin: githunk_core::RepoOrigin,
        settings_json: Option<&str>,
        keymap_json: Option<&str>,
        workspaces_json: Option<&str>,
        discovered_repos: &[githunk_core::RepoSummary],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(json) = settings_json
            && let Ok(parsed) = serde_json::from_str::<AppSettings>(json)
        {
            self.settings_form.settings = parsed.clone();
            self.apply_shell_theme(parsed.theme, Some(window), cx);
            self.apply_embedded_or_global_language(parsed.language, window, cx);
            self.apply_embedded_or_global_ui_zoom(parsed.ui_zoom, window, cx);
            apply_code_diff_font_size_to_window(parsed.code_diff_font_size, window, cx);
            if let Some(input) = self.settings_form.code_diff_font_size_input.clone() {
                let text = format!("{}", parsed.code_diff_font_size.round() as u32);
                input.update(cx, |state, cx| state.set_value(text, window, cx));
            }
            apply_code_font_family_to_window(&parsed.code_font_family, window, cx);
            if let Some(combo) = self.settings_form.code_font_family_combobox.clone() {
                let target = parsed.code_font_family.clone();
                combo.update(cx, |state, cx| {
                    state.set_selected_values(&[target], window, cx);
                });
            }
            self.settings_form.theme_editor.close();
            self.file_tree_diff.diff_mode = parsed.diff_mode;
            self.file_tree_diff.diff_split_ratio = parsed
                .diff_split_ratio
                .unwrap_or(settings::DEFAULT_DIFF_SPLIT_RATIO);
            self.file_tree_diff.diff_full_context = parsed.diff_full_context;
            self.file_tree_diff.diff_multi_file = parsed.diff_multi_file;
            self.file_tree_diff.diff_inline_mode = parsed.diff_inline_mode;
            self.file_tree_diff.diff_markdown_preview = parsed.diff_markdown_preview;
            let prev_settings = self.plugins.settings_store().snapshot();
            let prev_disabled = self.settings_form.settings.disabled_plugins.clone();
            self.plugins
                .settings_store()
                .replace_all(parsed.plugins.clone());
            for (plugin_id, value) in &parsed.plugins {
                let prev_val = prev_settings.get(plugin_id);
                if let Some(obj) = value.as_object() {
                    let prev_obj = prev_val.and_then(|v| v.as_object());
                    for (key, field_val) in obj {
                        if prev_obj.and_then(|o| o.get(key)) != Some(field_val) {
                            self.emit_plugin_event(
                                crate::plugin::WorkbenchEvent::PluginSettingChanged {
                                    plugin_id: plugin_id.clone(),
                                    key: key.clone(),
                                    value: field_val.clone(),
                                },
                                cx,
                            );
                        }
                    }
                }
            }
            if prev_disabled != parsed.disabled_plugins {
                self.plugins
                    .set_disabled_plugins(parsed.disabled_plugins.iter().cloned());
                for id in prev_disabled.difference(&parsed.disabled_plugins) {
                    if let Err(err) = self.plugins.activate_plugin(id, cx) {
                        log::warn!("remote bootstrap failed to activate plugin '{id}': {err}");
                    }
                }
                for id in parsed.disabled_plugins.difference(&prev_disabled) {
                    self.plugins.deactivate_plugin(id, cx);
                }
            }
            self.emit_plugin_event(crate::plugin::WorkbenchEvent::PluginSettingsReloaded, cx);
            self.workspace_dock
                .set_sidebar_placement(parsed.dock.sidebar_placement, window, cx);
        }

        if let Some(json) = keymap_json
            && let Ok(parsed) = serde_json::from_str::<githunk_ui::keymap::KeymapStore>(json)
        {
            self.settings_form.keymap = parsed;
            self.reapply_all_keybindings(cx);
        }

        if let Some(json) = workspaces_json
            && let Ok(mut parsed) = serde_json::from_str::<WorkspaceStore>(json)
        {
            if !origin.is_local() {
                for entry in parsed.repositories_mut() {
                    if entry.origin.is_local() {
                        entry.origin = origin.clone();
                    }
                }
            }
            self.tab_state.workspaces = parsed.clone();
            self.tab_state.last_saved_workspaces = Some(parsed);
        }

        for repo in discovered_repos {
            let repo_path = PathBuf::from(&repo.path);
            let normalized = self.normalize_path_for_origin(&origin, &repo_path);
            self.tab_state.workspaces.record_repository_with_origin(
                origin.clone(),
                &normalized,
                None,
                githunk_platform::normalize_lexical_path,
            );
            if !repo.name.is_empty() {
                self.tab_state.workspaces.set_display_name_with(
                    &normalized,
                    Some(repo.name.clone()),
                    githunk_platform::normalize_lexical_path,
                );
            }
        }
        self.sync_workspace_catalog(cx);
        self.sync_remote_connection_badge(cx);
        self.ensure_hub_repo_statuses(false, cx);
        cx.notify();
    }

    pub fn new_branch_grouping_rule_input(
        id: String,
        pattern: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (BranchGroupingRuleInput, (String, Subscription)) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("settings.branch_grouping.placeholder").to_string())
                .default_value(pattern)
        });
        let subscription_id = id.clone();
        let callback_id = id.clone();
        let subscription = cx.subscribe(&input, move |app, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                app.set_branch_grouping_rule_pattern(
                    callback_id.clone(),
                    input.read(cx).value().to_string(),
                    cx,
                );
            }
        });
        (
            BranchGroupingRuleInput { id, pattern: input },
            (subscription_id, subscription),
        )
    }

    pub fn apply_dock_layout_snapshot(
        &mut self,
        snapshot: ui::DockLayoutSnapshot,
        cx: &mut Context<Self>,
    ) {
        let dock = &mut self.settings_form.settings.dock;
        let mut changed = false;
        if let Some(width) = snapshot.right_width {
            let width = f32::from(width);
            if width.is_finite()
                && width > 0.0
                && dock
                    .right_width
                    .is_none_or(|prev| (prev - width).abs() >= 0.5)
            {
                dock.right_width = Some(width);
                changed = true;
            }
        }
        if dock.right_collapsed != snapshot.right_collapsed {
            dock.right_collapsed = snapshot.right_collapsed;
            changed = true;
        }
        if self.inspector_collapsed != snapshot.right_collapsed {
            self.inspector_collapsed = snapshot.right_collapsed;
            changed = true;
        }
        if snapshot.bottom_open
            && let Some(height) = snapshot.bottom_height
        {
            let height = f32::from(height);
            if height.is_finite()
                && height > 0.0
                && dock
                    .bottom_height
                    .is_none_or(|prev| (prev - height).abs() >= 0.5)
            {
                dock.bottom_height = Some(height);
                changed = true;
            }
        }
        if self.active_tab().is_some() && self.bottom_panel.log_panel_open {
            let minimized = !snapshot.bottom_open;
            if self.bottom_panel.log_panel_minimized != minimized {
                self.bottom_panel.log_panel_minimized = minimized;
                cx.notify();
            }
        }
        if changed {
            self.schedule_save_settings_debounced(cx);
            cx.notify();
        }
    }

    pub fn set_sidebar_collapsed(
        &mut self,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_nav_popover_hover_tasks();
        self.nav_popover.open = false;
        if let Some(tab) = self
            .active_tab()
            .filter(|tab| tab.read(cx).is_sidebar_collapsed() != collapsed)
        {
            tab.update(cx, |tab, cx| {
                tab.set_sidebar_collapsed(collapsed);
                cx.notify();
            });
        }
        let expanded_width = f32::from(self.sidebar_expanded_width);
        let dock = &mut self.settings_form.settings.dock;
        let mut save = false;
        if dock.left_collapsed != collapsed {
            dock.left_collapsed = collapsed;
            save = true;
        }
        if expanded_width.is_finite()
            && expanded_width > 0.0
            && dock
                .left_width
                .is_none_or(|prev| (prev - expanded_width).abs() >= 0.5)
        {
            dock.left_width = Some(expanded_width);
            save = true;
        }
        if save {
            self.save_settings();
        }
        self.workspace_dock
            .set_sidebar_width(collapsed, self.sidebar_expanded_width, window, cx);
        cx.notify();
    }

    pub fn toggle_commit_box_collapsed(&mut self, cx: &mut Context<Self>) {
        self.commit_box_collapsed = !self.commit_box_collapsed;
        cx.notify();
    }

    pub fn reset_settings_to_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = AppSettings::default();
        self.settings_form.settings = defaults.clone();

        self.settings_form.branch_grouping_rule_inputs.clear();
        self.settings_form
            .branch_grouping_rule_subscriptions
            .clear();
        if self.settings_form.inputs_initialized {
            for rule in defaults.branch_grouping_separator.rules() {
                let (input, subscription) = Self::new_branch_grouping_rule_input(
                    rule.id.clone(),
                    rule.pattern.clone(),
                    window,
                    cx,
                );
                self.settings_form.branch_grouping_rule_inputs.push(input);
                self.settings_form
                    .branch_grouping_rule_subscriptions
                    .push(subscription);
            }
        }
        self.restart_auto_refresh_timer(cx);

        apply_code_diff_font_size_to_window(defaults.code_diff_font_size, window, cx);
        if let Some(input) = self.settings_form.code_diff_font_size_input.clone() {
            let text = format!("{}", defaults.code_diff_font_size.round() as u32);
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
        apply_code_font_family_to_window(&defaults.code_font_family, window, cx);
        if let Some(combo) = self.settings_form.code_font_family_combobox.clone() {
            let target = defaults.code_font_family.clone();
            combo.update(cx, |state, cx| {
                state.set_selected_values(&[target], window, cx);
            });
        }
        self.settings_form.theme_editor.close();
        self.apply_embedded_or_global_ui_zoom(defaults.ui_zoom, window, cx);
        self.apply_shell_theme(defaults.theme, Some(window), cx);
        self.set_language(defaults.language, window, cx);
        self.file_tree_diff.diff_mode = defaults.diff_mode;
        self.file_tree_diff.diff_split_ratio = defaults
            .diff_split_ratio
            .unwrap_or(settings::DEFAULT_DIFF_SPLIT_RATIO);
        self.file_tree_diff.diff_full_context = defaults.diff_full_context;
        self.file_tree_diff.diff_multi_file = defaults.diff_multi_file;
        self.file_tree_diff.diff_inline_mode = defaults.diff_inline_mode;
        if let Some(active_state) = self.active_diff_state(cx) {
            self.apply_diff_state_preferences(&active_state, None, "", cx);
        }
        self.file_tree_diff.diff_markdown_preview = defaults.diff_markdown_preview;
        self.file_tree_diff.expanded_tree_items = ui::change_expansion_ids(&[]);
        self.file_tree_diff.tree_expansion_generation += 1;
        self.graph_ui.commit_graph_column_widths = ui::DEFAULT_COMMIT_GRAPH_COLUMN_WIDTHS;
        self.graph_ui.commit_graph_column_order = CommitGraphColumn::DEFAULT_ORDER;
        self.graph_ui.commit_graph_hidden_columns.clear();
        self.active_sidebar_panel = defaults.dock.sidebar_panel;
        self.sidebar_expanded_width = rems(SIDEBAR_DEFAULT_WIDTH).to_pixels(window.rem_size());
        self.inspector_collapsed = defaults.dock.right_collapsed;
        self.commit_box_collapsed = false;
        self.bottom_panel.log_panel_open = false;
        self.bottom_panel.log_panel_minimized = false;
        self.bottom_panel.bottom_panel_tab = defaults.dock.bottom_tab.clone();
        self.workspace_dock
            .set_sidebar_placement(defaults.dock.sidebar_placement, window, cx);
        self.workspace_dock.set_sidebar_width(
            defaults.dock.left_collapsed,
            self.sidebar_expanded_width,
            window,
            cx,
        );
        self.workspace_dock
            .set_inspector_collapsed(defaults.dock.right_collapsed, window, cx);
        self.workspace_dock
            .set_bottom_state(false, false, window, cx);
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::PluginSettingsReloaded, cx);
        self.sync_file_tree(cx);
        self.sync_commit_file_tree(cx);
        let _ = self
            .host
            .set_autostart(defaults.launch_at_login, defaults.silent_start);
        let _ = (self.platform_callbacks.on_update_global_hotkey)(
            defaults.global_hotkey.as_deref(),
            cx,
        );
        self.settings_form.global_hotkey_error = None;
        githunk_logger::oplog::set_retention_days(defaults.log_retention_days);
        self.save_settings();
        self.refresh_settings_storage_summaries(cx);
        cx.notify();
    }

    pub fn set_highlight_commit_chain(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.highlight_commit_chain != enabled {
            self.settings_form.settings.highlight_commit_chain = enabled;
            self.save_settings();
        }
        cx.notify();
    }

    pub fn set_inline_blame_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.inline_blame_enabled != enabled {
            self.settings_form.settings.inline_blame_enabled = enabled;
            self.save_settings();
        }
        cx.notify();
    }

    pub fn set_graph_show_author_avatars(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.graph_show_author_avatars != enabled {
            self.settings_form.settings.graph_show_author_avatars = enabled;
            self.save_settings();
            self.graph_ui
                .commit_graph_view
                .update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    pub fn set_launch_at_login(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let silent = self.settings_form.settings.silent_start;
        if let Err(error) = self.host.set_autostart(enabled, silent) {
            let msg = error.to_string();
            log::warn!("Failed to update launch-at-login ({enabled}): {msg}");
            app_log::warn("app", "autostart", msg);
            return;
        }
        if self.settings_form.settings.launch_at_login != enabled {
            self.settings_form.settings.launch_at_login = enabled;
            self.save_settings();
        }
        cx.notify();
    }

    pub fn set_silent_start(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.launch_at_login
            && let Err(error) = self.host.set_autostart(true, enabled)
        {
            let msg = error.to_string();
            log::warn!("Failed to update silent launch-at-login ({enabled}): {msg}");
            app_log::warn("app", "autostart", msg);
        }
        if self.settings_form.settings.silent_start != enabled {
            self.settings_form.settings.silent_start = enabled;
            self.save_settings();
        }
        cx.notify();
    }

    pub fn set_auto_refresh_interval_secs(
        &mut self,
        interval_secs: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        let normalized = interval_secs.filter(|&secs| secs > 0);
        if self.settings_form.settings.auto_refresh_interval_secs != normalized {
            self.settings_form.settings.auto_refresh_interval_secs = normalized;
            self.save_settings();
        }
        self.restart_auto_refresh_timer(cx);
        cx.notify();
    }

    pub fn set_log_retention_days(&mut self, days: Option<u32>, cx: &mut Context<Self>) {
        let normalized = days.filter(|&d| d > 0);
        if self.settings_form.settings.log_retention_days != normalized {
            self.settings_form.settings.log_retention_days = normalized;
            self.save_settings();
        }
        githunk_logger::oplog::set_retention_days(normalized);
        self.refresh_settings_storage_summaries(cx);
        cx.notify();
    }

    pub fn clear_disk_logs(&mut self, cx: &mut Context<Self>) {
        if cfg!(any(test, feature = "test-support", target_family = "wasm")) {
            if let Err(error) = githunk_logger::oplog::clear_disk_logs() {
                log::warn!("Failed to clear disk logs: {error}");
            }
            self.emit_plugin_event(crate::plugin::WorkbenchEvent::DiskLogsCleared, cx);
            self.refresh_settings_storage_summaries(cx);
            cx.notify();
            return;
        }
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = run_on_io_pool(cx.background_executor(), || {
                githunk_logger::oplog::clear_disk_logs()
            })
            .await;
            if let Err(error) = result {
                log::warn!("Failed to clear disk logs: {error}");
            }
            let _ = app.update(cx, |app, cx| {
                app.emit_plugin_event(crate::plugin::WorkbenchEvent::DiskLogsCleared, cx);
                app.refresh_settings_storage_summaries(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_log_directory(&self) {
        let Some(dir) = githunk_logger::oplog::log_directory() else {
            return;
        };
        if let Err(error) = self.host.open_path_default(&dir) {
            log::warn!("Failed to open log directory {}: {error}", dir.display());
        }
    }

    pub fn commit_sidebar_live_width(
        &mut self,
        width: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(width) = width else {
            return;
        };
        let rem_size = window.rem_size();
        if self.is_nav_popover_active(cx) {
            let clamped = width.clamp(
                rems(SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size),
                rems(SIDEBAR_MAX_WIDTH).to_pixels(rem_size),
            );
            self.sidebar_expanded_width = clamped;
            let width_f32 = f32::from(clamped);
            if self
                .settings_form
                .settings
                .dock
                .left_width
                .is_none_or(|prev| (prev - width_f32).abs() >= 0.5)
            {
                self.settings_form.settings.dock.left_width = Some(width_f32);
                self.schedule_save_settings_debounced(cx);
            }
            cx.notify();
            return;
        }
        let collapsed = width < rems(SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
        if !collapsed {
            self.sidebar_expanded_width = width.clamp(
                rems(SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size),
                rems(SIDEBAR_MAX_WIDTH).to_pixels(rem_size),
            );
        }
        self.set_sidebar_collapsed(collapsed, window, cx);
    }

    pub fn is_active_log_panel_open(&self) -> bool {
        self.bottom_panel.log_panel_open
    }

    pub fn is_active_log_panel_minimized(&self) -> bool {
        self.bottom_panel.log_panel_minimized
    }

    pub fn force_close_log_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_active_repo = self.active_tab().is_some();
        self.emit_plugin_event(
            crate::plugin::WorkbenchEvent::BottomPanelClosed { has_active_repo },
            cx,
        );
        self.bottom_panel.log_panel_open = false;
        self.bottom_panel.log_panel_minimized = false;
        self.workspace_dock
            .set_bottom_state(false, false, window, cx);
        self.sync_bottom_panel_visibility(cx);
        cx.notify();
    }

    pub fn sync_repo_error_to_console(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (tab_id, error) = {
            let tab = tab.read(cx);
            (tab.id, tab.error.clone())
        };
        let Some(error) = error else {
            if self
                .bottom_panel
                .last_handled_repo_error
                .as_ref()
                .is_some_and(|(id, _)| *id == tab_id)
            {
                self.bottom_panel.last_handled_repo_error = None;
            }
            return;
        };
        if self
            .bottom_panel
            .last_handled_repo_error
            .as_ref()
            .is_some_and(|(id, prev)| *id == tab_id && prev == &error)
        {
            return;
        }
        let (has_conflict_ui, git_dir) = {
            let tab = tab.read(cx);
            let has_ui = tab.merge_head().is_some()
                || tab.cherry_pick_head().is_some()
                || tab.revert_head().is_some()
                || tab.changes().iter().any(|c| c.is_conflict())
                || tab.snapshot.as_ref().is_some_and(|s| s.rebase_in_progress);
            let git_dir = tab
                .snapshot
                .as_ref()
                .map(|s| s.context.git_dir.clone())
                .filter(|p| !p.as_os_str().is_empty());
            (has_ui, git_dir)
        };
        let has_active_dialog = window
            .root::<gpui_kit::component::Root>()
            .flatten()
            .is_some()
            && window.has_active_dialog(cx);
        let has_dialog_handling_error = has_active_dialog
            || self.pending_push_rejected.is_some()
            || self.pending_remote_branch_prompt.is_some()
            || self.pending_missing_git_lfs.is_some()
            || self.pending_bound_remote_auth_prompt.is_some()
            || self.pending_force_remove_worktree.is_some();
        let is_expected_conflict_error = has_conflict_ui || is_conflict_error_message(&error);
        self.bottom_panel.last_handled_repo_error = Some((tab_id, error.clone()));
        if is_expected_conflict_error {
            self.emit_git_operation_event(githunk_plugin_api::GitOperationKind::MergeConflict, cx);
            return;
        }
        if has_dialog_handling_error {
            return;
        }
        if let Some(git_dir) = git_dir
            && !cfg!(target_family = "wasm")
        {
            cx.spawn_in(window, async move |app, cx| {
                let has_disk_conflict_state = run_on_io_pool(cx.background_executor(), move || {
                    git_dir.join("MERGE_HEAD").exists()
                        || git_dir.join("CHERRY_PICK_HEAD").exists()
                        || git_dir.join("REVERT_HEAD").exists()
                        || git_dir.join("rebase-merge").exists()
                        || git_dir.join("rebase-apply").exists()
                })
                .await;
                let _ = app.update_in(cx, |app, window, cx| {
                    if app.bottom_panel.last_handled_repo_error.as_ref() != Some(&(tab_id, error)) {
                        return;
                    }
                    if has_disk_conflict_state {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::MergeConflict,
                            cx,
                        );
                        return;
                    }
                    app.emit_git_operation_event(
                        githunk_plugin_api::GitOperationKind::OperationFailed,
                        cx,
                    );
                    app.set_log_panel_open(true, window, cx);
                });
            })
            .detach();
            return;
        }
        self.emit_git_operation_event(githunk_plugin_api::GitOperationKind::OperationFailed, cx);
        self.set_log_panel_open(true, window, cx);
    }

    pub fn request_close_log_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_close_target(crate::shell::tabs::CloseTarget::BottomPanel, window, cx);
    }

    pub fn set_log_panel_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !open {
            self.request_close_log_panel(window, cx);
            return;
        }
        let visible_views =
            self.visible_plugin_views_for_slot(crate::plugin::ViewSlot::BottomPanelTab, cx);
        if !visible_views
            .iter()
            .any(|view| view.id == self.bottom_panel.bottom_panel_tab.id())
            && let Some(first) = visible_views.first()
        {
            self.bottom_panel.bottom_panel_tab = BottomPanelTab::new(first.id);
        }
        self.bottom_panel.log_panel_open = true;
        self.bottom_panel.log_panel_minimized = false;
        self.workspace_dock
            .set_bottom_state(true, false, window, cx);
        if self.settings_form.settings.dock.bottom_tab != self.bottom_panel.bottom_panel_tab {
            self.settings_form.settings.dock.bottom_tab =
                self.bottom_panel.bottom_panel_tab.clone();
            self.save_settings();
        }
        self.sync_bottom_panel_visibility(cx);
        let active_tab_id = self.bottom_panel.bottom_panel_tab.id().to_owned();
        self.activate_bottom_panel_plugin_tab(&active_tab_id, window, cx);
        cx.notify();
    }

    pub fn set_log_panel_minimized(
        &mut self,
        minimized: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_active_log_panel_open() {
            return;
        }
        self.bottom_panel.log_panel_minimized = minimized;
        self.workspace_dock
            .set_bottom_state(true, minimized, window, cx);
        self.sync_bottom_panel_visibility(cx);
        if !minimized {
            let active_tab_id = self.bottom_panel.bottom_panel_tab.id().to_owned();
            self.activate_bottom_panel_plugin_tab(&active_tab_id, window, cx);
        }
        cx.notify();
    }

    pub fn toggle_log_panel_minimized(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_log_panel_minimized(!self.is_active_log_panel_minimized(), window, cx);
    }

    pub fn is_active_log_panel_maximized(&self) -> bool {
        self.bottom_panel.log_panel_maximized.get()
    }

    pub fn toggle_log_panel_maximized(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_active_log_panel_open() {
            self.set_log_panel_open(true, window, cx);
        }
        if self.is_active_log_panel_minimized() {
            self.set_log_panel_minimized(false, window, cx);
        }
        if self.bottom_panel.log_panel_maximized.get() {
            self.bottom_panel.log_panel_maximized.set(false);
            let restore = self
                .bottom_panel
                .log_panel_restore_height
                .take()
                .unwrap_or_else(|| rems(ui::LOG_PANEL_DEFAULT_HEIGHT).to_pixels(window.rem_size()));
            self.workspace_dock.set_bottom_height(restore, window, cx);
        } else {
            let current = self
                .workspace_dock
                .dock_size(gpui_kit::component::dock::DockPlacement::Bottom, cx);
            self.bottom_panel.log_panel_restore_height = current;
            self.bottom_panel.log_panel_maximized.set(true);
            let target = (window.viewport_size().height * 0.78).max(px(360.0));
            self.workspace_dock.set_bottom_height(target, window, cx);
        }
        cx.notify();
    }
}

pub fn is_conflict_error_message(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "conflict (",
        "merge conflict",
        "automatic merge failed",
        "fix conflicts",
        "resolve all conflicts",
        "resolve any other conflicts",
        "after resolving the conflicts",
        "unresolved conflict",
        "unmerged files",
        "unmerged paths",
        "needs merge",
        "failed to merge submodule",
        "conflicted submodule",
        "submodulemergeconflict",
        "could not apply",
        "合并冲突",
    ];
    PATTERNS.iter().any(|pattern| lower.contains(pattern))
}
