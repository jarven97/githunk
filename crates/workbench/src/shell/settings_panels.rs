use super::*;

impl AppShell {
    pub fn set_branch_grouping_rule_pattern(
        &mut self,
        id: String,
        pattern: String,
        cx: &mut Context<Self>,
    ) {
        if !self
            .settings_form
            .settings
            .branch_grouping_separator
            .set_pattern(&id, pattern)
        {
            return;
        }
        self.save_settings();
        cx.notify();
    }

    pub fn ensure_settings_form_initialized(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings_view_state.is_none() {
            let active_section = self.settings_form.active_section;
            let page_ix = match active_section {
                SettingsSection::General => 0,
                SettingsSection::Activity => 1,
            };
            let state = cx.new(|cx| {
                let mut state = gpui_kit::component::setting::SettingsState::new(window, cx);
                if page_ix != 0 {
                    state.set_selected_index(
                        gpui_kit::component::setting::SelectIndex {
                            page_ix,
                            group_ix: None,
                        },
                        cx,
                    );
                }
                state
            });
            self.settings_form.settings_view_state = Some(state);
        }
        if self.settings_form.inputs_initialized {
            return;
        }
        self.settings_form.inputs_initialized = true;
        let rules: Vec<_> = self
            .settings_form
            .settings
            .branch_grouping_separator
            .rules()
            .iter()
            .map(|r| (r.id.clone(), r.pattern.clone()))
            .collect();
        for (id, pattern) in rules {
            let (input, subscription) =
                Self::new_branch_grouping_rule_input(id, pattern, window, cx);
            self.settings_form.branch_grouping_rule_inputs.push(input);
            self.settings_form
                .branch_grouping_rule_subscriptions
                .push(subscription);
        }
        let groups = self
            .settings_form
            .settings
            .activity
            .author_alias_groups
            .clone();
        for group in &groups {
            let (input, subscriptions) = Self::new_author_alias_group_input(group, window, cx);
            self.settings_form.author_alias_group_inputs.push(input);
            self.settings_form
                .author_alias_group_subscriptions
                .extend(subscriptions);
        }
        let initial_nickname = self.settings_form.settings.pet.nickname.clone();
        let pet_nickname_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder(t!("settings.pet.nickname_placeholder").to_string());
            if !initial_nickname.is_empty() {
                input.set_value(initial_nickname, window, cx);
            }
            input
        });
        let pet_nickname_sub = cx.subscribe(&pet_nickname_input, |app, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let value = input.read(cx).value().to_string();
                app.set_pet_nickname(value, cx);
            }
        });
        self.settings_form.pet_nickname_input = Some(pet_nickname_input);
        self.settings_form._pet_nickname_subscription = Some(pet_nickname_sub);
    }

    pub fn add_branch_grouping_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_settings_form_initialized(window, cx);
        let id = self
            .settings_form
            .settings
            .branch_grouping_separator
            .add_rule();
        let (input, subscription) =
            Self::new_branch_grouping_rule_input(id.clone(), String::new(), window, cx);
        self.settings_form.branch_grouping_rule_inputs.push(input);
        self.settings_form
            .branch_grouping_rule_subscriptions
            .push(subscription);
        self.save_settings();
        cx.notify();
    }

    pub fn remove_branch_grouping_rule(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self
            .settings_form
            .settings
            .branch_grouping_separator
            .remove_rule(id)
        {
            return;
        }
        self.settings_form
            .branch_grouping_rule_inputs
            .retain(|rule| rule.id() != id);
        self.settings_form
            .branch_grouping_rule_subscriptions
            .retain(|(rule_id, _)| rule_id != id);
        self.save_settings();
        cx.notify();
    }

    pub fn set_theme(&mut self, theme: ThemePreference, cx: &mut Context<Self>) {
        self.settings_form.settings.theme = theme;
        self.apply_shell_theme(theme, None, cx);
        self.save_settings();
        cx.notify();
    }

    pub fn refresh_locale_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let recent_paths = self.tab_state.workspaces.repository_paths();
        (self.platform_callbacks.on_refresh_native_menus)(&recent_paths, cx);
        self.refresh_locale_input_placeholders(window, cx);
    }

    fn refresh_locale_input_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sidebar_group = self
            .active_sidebar_panel
            .sidebar_group()
            .unwrap_or(SidebarGroup::Local);
        self.search_inputs
            .commit_summary_input
            .update(cx, |input, cx| {
                input.set_placeholder(t!("commit.summary_placeholder").to_string(), window, cx);
            });
        self.search_inputs.commit_input.update(cx, |input, cx| {
            input.set_placeholder(t!("commit.description_placeholder").to_string(), window, cx);
        });
        self.search_inputs
            .commit_search_input
            .update(cx, |input, cx| {
                input.set_placeholder(t!("graph.search_commits").to_string(), window, cx);
            });
        self.search_inputs
            .sidebar_search_input
            .update(cx, |input, cx| {
                input.set_placeholder(
                    Self::sidebar_search_placeholder_for_group(sidebar_group),
                    window,
                    cx,
                );
            });
        self.search_inputs
            .repo_files_search_input
            .update(cx, |input, cx| {
                input.set_placeholder(t!("sidebar.repo_files_search").to_string(), window, cx);
            });
        self.search_inputs
            .diff_search_left_input
            .update(cx, |input, cx| {
                input.set_placeholder(t!("diff.search_placeholder").to_string(), window, cx);
            });
        self.search_inputs
            .diff_search_right_input
            .update(cx, |input, cx| {
                input.set_placeholder(t!("diff.search_placeholder").to_string(), window, cx);
            });
        for rule in &self.settings_form.branch_grouping_rule_inputs {
            rule.pattern().update(cx, |input, cx| {
                input.set_placeholder(
                    t!("settings.branch_grouping.placeholder").to_string(),
                    window,
                    cx,
                );
            });
        }
        for group in &self.settings_form.author_alias_group_inputs {
            group.display_name().update(cx, |input, cx| {
                input.set_placeholder(
                    t!("settings.activity.alias_name_placeholder").to_string(),
                    window,
                    cx,
                );
            });
            group.emails().update(cx, |input, cx| {
                input.set_placeholder(
                    t!("settings.activity.alias_emails_placeholder").to_string(),
                    window,
                    cx,
                );
            });
        }
        if let Some(input) = &self.settings_form.pet_nickname_input {
            input.update(cx, |input, cx| {
                input.set_placeholder(
                    t!("settings.pet.nickname_placeholder").to_string(),
                    window,
                    cx,
                );
            });
        }
        if let Some(view) = self.activity_view.clone() {
            view.update(cx, |view, cx| view.refresh_locale(window, cx));
        }
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.refresh_locale(cx);
        });
    }

    fn apply_embedded_or_global_language(
        &mut self,
        language: LanguagePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(callback) = self.platform_callbacks.on_locale_change.clone() {
            let locale = i18n::resolve(language);
            let saved = i18n::current();
            i18n::apply_locale(locale);
            self.refresh_locale_input_placeholders(window, cx);
            i18n::apply_locale(&saved);
            callback(locale, cx);
            return;
        }
        i18n::apply(language);
        self.refresh_locale_inputs(window, cx);
    }

    pub fn set_language(
        &mut self,
        language: LanguagePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_form.settings.language = language;
        self.apply_embedded_or_global_language(language, window, cx);
        self.save_settings();
        cx.notify();
    }

    pub fn set_settings_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        let page_ix = match section {
            SettingsSection::General => 0,
            SettingsSection::Activity => 1,
        };
        if let Some(state) = &self.settings_form.settings_view_state {
            state.update(cx, |state, cx| {
                state.set_selected_index(
                    gpui_kit::component::setting::SelectIndex {
                        page_ix,
                        group_ix: None,
                    },
                    cx,
                );
            });
        }
        if self.settings_form.active_section != section {
            self.settings_form.active_section = section;
            cx.notify();
        }
    }

    pub fn set_activity_branch_scope(
        &mut self,
        scope: ActivityBranchScopePreference,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.activity.branch_scope != scope {
            self.settings_form.settings.activity.branch_scope = scope;
            self.sync_activity_view_preferences(cx);
            self.save_settings();
            cx.notify();
        }
    }

    pub fn set_activity_include_merges(&mut self, include: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.activity.include_merges != include {
            self.settings_form.settings.activity.include_merges = include;
            self.sync_activity_view_preferences(cx);
            self.save_settings();
            cx.notify();
        }
    }

    pub fn set_activity_use_mailmap(&mut self, use_mailmap: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.activity.use_mailmap != use_mailmap {
            self.settings_form.settings.activity.use_mailmap = use_mailmap;
            self.sync_activity_view_preferences(cx);
            self.save_settings();
            cx.notify();
        }
    }

    pub fn set_activity_week_start(
        &mut self,
        week_start: ActivityWeekStartPreference,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.activity.week_start != week_start {
            self.settings_form.settings.activity.week_start = week_start;
            self.sync_activity_view_preferences(cx);
            self.save_settings();
            cx.notify();
        }
    }

    pub fn set_activity_date_basis(
        &mut self,
        date_basis: ActivityDateBasisPreference,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.activity.date_basis != date_basis {
            self.settings_form.settings.activity.date_basis = date_basis;
            self.sync_activity_view_preferences(cx);
            self.save_settings();
            cx.notify();
        }
    }

    pub fn set_activity_large_commit_threshold(&mut self, threshold: u64, cx: &mut Context<Self>) {
        let clamped = threshold.max(1);
        if self.settings_form.settings.activity.large_commit_threshold != clamped {
            self.settings_form.settings.activity.large_commit_threshold = clamped;
            self.sync_activity_view_preferences(cx);
            self.save_settings();
            cx.notify();
        }
    }

    pub fn new_author_alias_group_input(
        group: &AuthorAliasGroup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AuthorAliasGroupInput, Vec<(String, Subscription)>) {
        let display_name = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder(t!("settings.activity.alias_name_placeholder").to_string());
            input.set_value(group.display_name.clone(), window, cx);
            input
        });
        let emails = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder(t!("settings.activity.alias_emails_placeholder").to_string());
            input.set_value(group.emails.join(", "), window, cx);
            input
        });
        let subscribe = |input: &Entity<InputState>, cx: &mut Context<Self>| {
            cx.subscribe(input, |app, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    app.sync_author_alias_groups(cx);
                }
            })
        };
        let subscriptions = [&display_name, &emails]
            .into_iter()
            .map(|input| (group.id.clone(), subscribe(input, cx)))
            .collect();
        (
            AuthorAliasGroupInput {
                id: group.id.clone(),
                display_name,
                emails,
            },
            subscriptions,
        )
    }

    pub fn sync_author_alias_groups(&mut self, cx: &mut Context<Self>) {
        let groups = self
            .settings_form
            .author_alias_group_inputs
            .iter()
            .map(|row| AuthorAliasGroup {
                id: row.id.clone(),
                display_name: row.display_name.read(cx).value().to_string(),
                emails: githunk_activity::parse_alias_emails(row.emails.read(cx).value().as_ref()),
            })
            .collect();
        self.settings_form.settings.activity.author_alias_groups = groups;
        self.sync_activity_view_preferences(cx);
        self.save_settings();
        cx.notify();
    }

    pub fn add_author_alias_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_author_alias_group_with_values(String::new(), Vec::new(), window, cx);
    }

    pub fn add_author_alias_group_with_values(
        &mut self,
        display_name: String,
        emails: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_settings_form_initialized(window, cx);
        let group = AuthorAliasGroup::new(display_name, emails);
        let (input, subscriptions) = Self::new_author_alias_group_input(&group, window, cx);
        self.settings_form.author_alias_group_inputs.push(input);
        self.settings_form
            .author_alias_group_subscriptions
            .extend(subscriptions);
        self.sync_author_alias_groups(cx);
    }

    pub fn remove_author_alias_group(&mut self, id: &str, cx: &mut Context<Self>) {
        self.settings_form
            .author_alias_group_inputs
            .retain(|row| row.id != id);
        self.settings_form
            .author_alias_group_subscriptions
            .retain(|(row_id, _)| row_id != id);
        self.sync_author_alias_groups(cx);
    }

    pub fn refresh_settings_storage_summaries(&mut self, cx: &mut Context<Self>) {
        self.settings_form.storage_summary_generation = self
            .settings_form
            .storage_summary_generation
            .wrapping_add(1);
        self.settings_form.storage_summary_loaded = true;
        let generation = self.settings_form.storage_summary_generation;
        let cache_dir = self.activity_cache_dir.clone();
        #[cfg(any(test, feature = "test-support"))]
        {
            let _ = (generation, cx);
            self.settings_form.activity_cache_summary =
                githunk_activity::cache::line_stats_cache_summary(&cache_dir);
            self.settings_form.log_storage_summary = githunk_logger::oplog::storage_summary();
            self.settings_form.cli_install_status = Some(self.host.cli_install_status());
        }
        #[cfg(not(any(test, feature = "test-support")))]
        {
            let host = Arc::clone(&self.host);
            cx.spawn(async move |app, cx| {
                let (cache_summary, log_summary, cli_status) = cx
                    .background_executor()
                    .spawn(async move {
                        (
                            githunk_activity::cache::line_stats_cache_summary(&cache_dir),
                            githunk_logger::oplog::storage_summary(),
                            host.cli_install_status(),
                        )
                    })
                    .await;
                app.update(cx, |app, cx| {
                    if app.settings_form.storage_summary_generation == generation {
                        app.settings_form.activity_cache_summary = cache_summary;
                        app.settings_form.log_storage_summary = log_summary;
                        app.settings_form.cli_install_status = Some(cli_status);
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    pub fn install_cli_command(&mut self, cx: &mut Context<Self>) {
        if self.settings_form.cli_busy {
            return;
        }
        self.settings_form.cli_busy = true;
        self.settings_form.cli_feedback = None;
        cx.notify();
        let host = Arc::clone(&self.host);
        cx.spawn(async move |app, cx| {
            let (result, status) = cx
                .background_executor()
                .spawn(async move {
                    let result = host.install_cli();
                    let status = host.cli_install_status();
                    (result, status)
                })
                .await;
            app.update(cx, |app, cx| {
                app.settings_form.cli_busy = false;
                app.settings_form.cli_install_status = Some(status);
                match result {
                    Ok(target) => {
                        let msg =
                            crate::t!("settings.cli.installed_notice", path = target).to_string();
                        githunk_logger::app_log::info("cli", "install", msg.clone());
                        app.settings_form.cli_feedback = Some((false, msg));
                    }
                    Err(error) => {
                        let err_str = error.to_string();
                        let msg = crate::t!("settings.cli.install_failed", error = err_str.clone())
                            .to_string();
                        githunk_logger::app_log::warn("cli", "install-failed", err_str);
                        app.settings_form.cli_feedback = Some((true, msg));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn uninstall_cli_command(&mut self, cx: &mut Context<Self>) {
        if self.settings_form.cli_busy {
            return;
        }
        self.settings_form.cli_busy = true;
        self.settings_form.cli_feedback = None;
        cx.notify();
        let host = Arc::clone(&self.host);
        cx.spawn(async move |app, cx| {
            let (result, status) = cx
                .background_executor()
                .spawn(async move {
                    let result = host.uninstall_cli();
                    let status = host.cli_install_status();
                    (result, status)
                })
                .await;
            app.update(cx, |app, cx| {
                app.settings_form.cli_busy = false;
                app.settings_form.cli_install_status = Some(status);
                match result {
                    Ok(target) => {
                        let msg =
                            crate::t!("settings.cli.uninstalled_notice", path = target).to_string();
                        githunk_logger::app_log::info("cli", "uninstall", msg.clone());
                        app.settings_form.cli_feedback = Some((false, msg));
                    }
                    Err(error) => {
                        let err_str = error.to_string();
                        let msg =
                            crate::t!("settings.cli.uninstall_failed", error = err_str.clone())
                                .to_string();
                        githunk_logger::app_log::warn("cli", "uninstall-failed", err_str);
                        app.settings_form.cli_feedback = Some((true, msg));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn start_recording_keymap_action(
        &mut self,
        action_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_global = action_id == githunk_platform::GLOBAL_HOTKEY_RECORD_ACTION_ID;
        self.host.set_global_hotkey_paused(is_global);
        if is_global {
            self.settings_form.global_hotkey_error = None;
        }
        self.settings_form.recording_keymap_action = Some(action_id);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn reset_settings_view_state(&mut self) {
        self.settings_form.settings_view_state = None;
        self.pet_preview_stage_view = None;
        self.settings_form.active_section = SettingsSection::General;
        self.settings_form.recording_keymap_action = None;
        self.settings_form.global_hotkey_error = None;
        self.settings_form.cli_feedback = None;
        self.host.set_global_hotkey_paused(false);
    }

    pub fn cancel_recording_keymap_action(&mut self, cx: &mut Context<Self>) {
        self.host.set_global_hotkey_paused(false);
        if self.settings_form.recording_keymap_action.take().is_some() {
            cx.notify();
        }
    }

    pub fn record_keymap_keystroke(
        &mut self,
        keystroke: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(action_id) = self.settings_form.recording_keymap_action.clone() else {
            return false;
        };
        let Some(binding) = githunk_ui::keymap::keystroke_to_binding_string(keystroke) else {
            return false;
        };
        self.settings_form.recording_keymap_action = None;
        self.host.set_global_hotkey_paused(false);
        if action_id == githunk_platform::GLOBAL_HOTKEY_RECORD_ACTION_ID {
            self.set_global_hotkey(Some(binding), cx);
            return true;
        }
        if self
            .settings_form
            .keymap
            .set_keystroke(&action_id, &binding)
        {
            githunk_ui::keymap::apply_keybindings(&self.settings_form.keymap, cx);
            self.save_keymap();
        }
        cx.notify();
        true
    }

    pub fn set_global_hotkey(&mut self, shortcut: Option<String>, cx: &mut Context<Self>) {
        if self.settings_form.recording_keymap_action.as_deref()
            == Some(githunk_platform::GLOBAL_HOTKEY_RECORD_ACTION_ID)
        {
            self.settings_form.recording_keymap_action = None;
        }
        self.host.set_global_hotkey_paused(false);
        match (self.platform_callbacks.on_update_global_hotkey)(shortcut.as_deref(), cx) {
            Ok(canonical) => {
                self.settings_form.global_hotkey_error = None;
                if self.settings_form.settings.global_hotkey != canonical {
                    self.settings_form.settings.global_hotkey = canonical;
                    self.save_settings();
                }
            }
            Err(error) => {
                self.settings_form.global_hotkey_error = Some(error);
            }
        }
        cx.notify();
    }

    pub fn unbind_keymap_action(&mut self, action_id: &str, cx: &mut Context<Self>) {
        if self.settings_form.recording_keymap_action.as_deref() == Some(action_id) {
            self.settings_form.recording_keymap_action = None;
        }
        if self.settings_form.keymap.unbind(action_id) {
            githunk_ui::keymap::apply_keybindings(&self.settings_form.keymap, cx);
            self.save_keymap();
            cx.notify();
        }
    }

    pub fn reset_keymap_action(&mut self, action_id: &str, cx: &mut Context<Self>) {
        if self.settings_form.recording_keymap_action.as_deref() == Some(action_id) {
            self.settings_form.recording_keymap_action = None;
        }
        if self.settings_form.keymap.reset_action(action_id) {
            githunk_ui::keymap::apply_keybindings(&self.settings_form.keymap, cx);
            self.save_keymap();
            cx.notify();
        }
    }

    pub fn reset_all_keymaps(&mut self, cx: &mut Context<Self>) {
        self.settings_form.recording_keymap_action = None;
        if self.settings_form.keymap.reset_all() {
            githunk_ui::keymap::apply_keybindings(&self.settings_form.keymap, cx);
            self.save_keymap();
            cx.notify();
        }
    }

    pub fn save_keymap(&self) {
        let Ok(json) = serde_json::to_string_pretty(&self.settings_form.keymap) else {
            return;
        };
        if let Some(path) = &self.settings_form.keymap_path {
            if let Err(error) = self.host.write_exported_file(path, json.as_bytes()) {
                log::warn!("Could not save {}: {error}", path.display());
            }
        } else if let Some(callback) = &self.platform_callbacks.on_save_keymap_json {
            callback(json);
        }
    }

    pub fn clear_activity_cache(&mut self, cx: &mut Context<Self>) {
        if let Err(error) =
            githunk_activity::cache::clear_line_stats_cache(&self.activity_cache_dir)
        {
            log::warn!(
                "Failed to clear activity cache {}: {error}",
                self.activity_cache_dir.display()
            );
        }
        if let Some(view) = self.activity_view.clone() {
            view.update(cx, |view, cx| view.clear_caches(cx));
        }
        self.pet_activity_cache = Default::default();
        self.refresh_settings_storage_summaries(cx);
        cx.notify();
    }

    pub fn sync_activity_view_preferences(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.activity_view.clone() {
            let prefs = self
                .settings_form
                .settings
                .activity
                .to_activity_preferences();
            view.update(cx, |view, cx| view.update_preferences(prefs, cx));
        }
    }

    pub fn save_settings(&self) {
        let mut settings_to_save = self.settings_form.settings.clone();
        let plugin_snapshot = self.plugins.settings_store().snapshot();
        if !plugin_snapshot.is_empty() {
            settings_to_save.plugins = plugin_snapshot;
        }
        let Ok(json) = serde_json::to_string_pretty(&settings_to_save) else {
            return;
        };
        if let Some(path) = &self.settings_form.settings_path {
            if let Err(error) = self.host.write_exported_file(path, json.as_bytes()) {
                log::warn!("Could not save {}: {error}", path.display());
            }
        } else if let Some(callback) = &self.platform_callbacks.on_save_settings_json {
            callback(json);
        }
    }

    /// Applies remote settings, keymap, workspaces, and discovered repositories
    /// loaded asynchronously after connecting to a remote WebSocket server.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_remote_bootstrap_state(
        &mut self,
        origin: githunk_git_types::RepoOrigin,
        settings_json: Option<&str>,
        keymap_json: Option<&str>,
        workspaces_json: Option<&str>,
        discovered_repos: &[githunk_git_types::RepoSummary],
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
            self.file_tree_diff.diff_mode = parsed.diff_mode;
            self.file_tree_diff.diff_split_ratio = parsed
                .diff_split_ratio
                .unwrap_or(settings::DEFAULT_DIFF_SPLIT_RATIO);
            self.file_tree_diff.diff_full_context = parsed.diff_full_context;
            self.file_tree_diff.diff_inline_mode = parsed.diff_inline_mode;
            self.file_tree_diff.diff_markdown_preview = parsed.diff_markdown_preview;
            self.sync_pet_controller_settings(cx);
            self.sync_activity_view_preferences(cx);
        }

        if let Some(json) = keymap_json
            && let Ok(parsed) = serde_json::from_str::<githunk_ui::keymap::KeymapStore>(json)
        {
            self.settings_form.keymap = parsed;
            githunk_ui::keymap::apply_keybindings(&self.settings_form.keymap, cx);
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
        self.sync_activity_host_state(cx);
        self.sync_remote_connection_badge(cx);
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
        if self.bottom_panel.log_panel_open {
            let minimized = !snapshot.bottom_open;
            if self.bottom_panel.log_panel_minimized != minimized {
                self.bottom_panel.log_panel_minimized = minimized;
                cx.notify();
            }
        }
        if changed {
            self.save_settings();
            cx.notify();
        }
    }

    pub fn set_sidebar_collapsed(
        &mut self,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub fn toggle_review_panel_collapsed(&mut self, cx: &mut Context<Self>) {
        self.review_panel_collapsed = !self.review_panel_collapsed;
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
        self.settings_form.author_alias_group_inputs.clear();
        self.settings_form.author_alias_group_subscriptions.clear();
        if let Some(input) = &self.settings_form.pet_nickname_input {
            input.update(cx, |input, cx| {
                input.set_value(String::new(), window, cx);
            });
        }
        self.sync_pet_controller_settings(cx);
        self.recompute_pet_growth(cx);
        self.restart_auto_refresh_timer(cx);

        apply_code_diff_font_size_to_window(defaults.code_diff_font_size, window, cx);
        self.apply_embedded_or_global_ui_zoom(defaults.ui_zoom, window, cx);
        self.apply_shell_theme(defaults.theme, Some(window), cx);
        self.set_language(defaults.language, window, cx);
        self.file_tree_diff.diff_mode = defaults.diff_mode;
        self.file_tree_diff.diff_split_ratio = defaults
            .diff_split_ratio
            .unwrap_or(settings::DEFAULT_DIFF_SPLIT_RATIO);
        self.file_tree_diff.diff_full_context = defaults.diff_full_context;
        self.file_tree_diff.diff_inline_mode = defaults.diff_inline_mode;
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
        self.review_panel_collapsed = false;
        self.bottom_panel.log_panel_open = false;
        self.bottom_panel.log_panel_minimized = false;
        self.bottom_panel.bottom_panel_tab = defaults.dock.bottom_tab;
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
        self.sync_activity_view_preferences(cx);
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
        if let Err(error) = githunk_logger::oplog::clear_disk_logs() {
            log::warn!("Failed to clear disk logs: {error}");
        }
        self.bottom_panel.log_panel_expanded_entry = None;
        self.bottom_panel.log_panel_last_revision = 0;
        self.bottom_panel.log_panel_cache = None;
        self.bottom_panel.app_log_last_revision = 0;
        self.bottom_panel.app_log_cache = None;
        self.refresh_settings_storage_summaries(cx);
        cx.notify();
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
        let collapsed = width < rems(SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
        if !collapsed {
            self.sidebar_expanded_width = width.clamp(
                rems(SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size),
                rems(SIDEBAR_MAX_WIDTH).to_pixels(rem_size),
            );
        }
        self.set_sidebar_collapsed(collapsed, window, cx);
    }

    pub fn running_terminal_commands(&self, cx: &App) -> Vec<String> {
        let mut commands = Vec::new();
        let mut collect = |group: &TerminalSessionGroup| {
            for instance in &group.instances {
                for cmd in instance.view.read(cx).running_child_commands() {
                    if !commands.contains(&cmd) {
                        commands.push(cmd);
                    }
                }
            }
        };
        for group in self.bottom_panel.terminal_sessions.values() {
            collect(group);
        }
        collect(&self.bottom_panel.fallback_terminal_sessions);
        commands
    }

    pub fn close_all_terminal_sessions(&mut self) {
        self.bottom_panel.terminal_sessions.clear();
        self.bottom_panel
            .fallback_terminal_sessions
            .instances
            .clear();
        self.bottom_panel.fallback_terminal_sessions.active_index = 0;
        self.bottom_panel.last_visible_terminal_id = None;
        self.bottom_panel.terminal_visibility_dirty = false;
    }

    fn release_hidden_log_caches(&mut self) {
        self.bottom_panel.log_panel_cache = None;
        self.bottom_panel.repo_log_loading = false;
        self.bottom_panel.repo_log_loading_key = None;
        self.bottom_panel.app_log_cache = None;
        self.bottom_panel.app_log_loading = false;
        self.bottom_panel.app_log_loading_key = None;
        githunk_logger::oplog::release_disk_cache();
    }

    pub fn force_close_log_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_all_terminal_sessions();
        self.bottom_panel.log_panel_open = false;
        self.bottom_panel.log_panel_minimized = false;
        self.bottom_panel.log_panel_expanded_entry = None;
        self.bottom_panel.log_panel_last_revision = 0;
        self.bottom_panel.app_log_last_revision = 0;
        self.release_hidden_log_caches();
        self.workspace_dock
            .set_bottom_state(false, false, window, cx);
        self.sync_terminal_visibility(cx);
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
        let has_conflict_ui = {
            let tab = tab.read(cx);
            let in_memory_conflict = tab.merge_head().is_some()
                || tab.changes().iter().any(|c| c.is_conflict())
                || tab.snapshot.as_ref().is_some_and(|s| s.rebase_in_progress);
            in_memory_conflict
                || tab.snapshot.as_ref().is_some_and(|s| {
                    let git_dir = &s.context.git_dir;
                    git_dir.join("MERGE_HEAD").exists()
                        || git_dir.join("CHERRY_PICK_HEAD").exists()
                        || git_dir.join("REVERT_HEAD").exists()
                        || git_dir.join("rebase-merge").exists()
                        || git_dir.join("rebase-apply").exists()
                })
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
            || self.pending_force_remove_worktree.is_some();
        let is_expected_conflict_error = has_conflict_ui || is_conflict_error_message(&error);
        self.bottom_panel.last_handled_repo_error = Some((tab_id, error));
        if is_expected_conflict_error {
            self.pet_git_event(githunk_pet::PetGitEvent::MergeConflict, cx);
            return;
        }
        if has_dialog_handling_error {
            return;
        }
        self.pet_git_event(githunk_pet::PetGitEvent::OperationFailed, cx);
        let directories = self.active_tab_log_directories(cx);
        let entries = githunk_logger::oplog::entries_for_directories(&directories);
        let failed_entry_id = entries
            .iter()
            .rev()
            .find(|entry| {
                matches!(
                    entry.kind,
                    githunk_logger::oplog::OpLogKind::Command {
                        running: false,
                        succeeded: false,
                        ..
                    }
                )
            })
            .or_else(|| entries.last())
            .map(|entry| entry.id);
        if let Some(entry_id) = failed_entry_id {
            self.bottom_panel.log_panel_expanded_entry = Some(entry_id);
        }
        self.bottom_panel.bottom_panel_tab = BottomPanelTab::RepoLog;
        self.bottom_panel.log_panel_open = true;
        self.bottom_panel.log_panel_minimized = false;
        if self.settings_form.settings.dock.bottom_tab != BottomPanelTab::RepoLog {
            self.settings_form.settings.dock.bottom_tab = BottomPanelTab::RepoLog;
            self.save_settings();
        }
        self.workspace_dock
            .set_bottom_state(true, false, window, cx);
    }

    pub fn request_close_log_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(any(test, feature = "test-support")) {
            let running = self.running_terminal_commands(cx);
            if running.is_empty() {
                self.force_close_log_panel(window, cx);
            } else {
                Self::open_close_running_terminal_dialog(cx.weak_entity(), running, window, cx);
            }
            return;
        }
        let mut shell_pids = Vec::new();
        let mut collect = |group: &TerminalSessionGroup| {
            for instance in &group.instances {
                let view = instance.view.read(cx);
                if let Some(pid) = view.shell_pid()
                    && !shell_pids.contains(&pid)
                {
                    shell_pids.push(pid);
                }
            }
        };
        for group in self.bottom_panel.terminal_sessions.values() {
            collect(group);
        }
        collect(&self.bottom_panel.fallback_terminal_sessions);

        if shell_pids.is_empty() {
            self.force_close_log_panel(window, cx);
            return;
        }

        let pid_inspector = self
            .plugins
            .services()
            .get::<githunk_terminal::TerminalBackendKey>()
            .map(|factory| factory.pid_inspector());
        let window_handle = window.window_handle();
        let app_weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let running = cx
                .background_executor()
                .spawn(async move {
                    pid_inspector.map_or_else(Vec::new, |inspect| inspect(&shell_pids))
                })
                .await;
            let _ = window_handle.update(cx, |_, window, cx| {
                if running.is_empty() {
                    let _ = app_weak.update(cx, |app, cx| app.force_close_log_panel(window, cx));
                } else {
                    Self::open_close_running_terminal_dialog(app_weak.clone(), running, window, cx);
                }
            });
        })
        .detach();
    }

    fn open_close_running_terminal_dialog(
        app_weak: WeakEntity<Self>,
        running: Vec<String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let count = running.len();
        let commands = running.join(", ");
        let danger = cx.theme().colors.danger;
        window.open_alert_dialog(cx, move |alert, _, _| {
            let app = app_weak.clone();
            alert
                .title(t!("terminal.close_running_title").to_string())
                .description(
                    t!(
                        "terminal.close_running_description",
                        count = count,
                        commands = commands.as_str()
                    )
                    .to_string(),
                )
                .icon(Icon::new(AssetIconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(t!("terminal.close_running_confirm").to_string())
                .cancel_text(t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    app.update(cx, |app, cx| app.force_close_log_panel(window, cx))
                        .ok();
                    true
                })
        });
    }

    pub fn set_log_panel_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !open {
            self.request_close_log_panel(window, cx);
            return;
        }
        if self.active_tab().is_none()
            && matches!(
                self.bottom_panel.bottom_panel_tab,
                BottomPanelTab::RepoLog | BottomPanelTab::Reflog
            )
        {
            self.bottom_panel.bottom_panel_tab = BottomPanelTab::AppLog;
        }
        self.bottom_panel.log_panel_open = true;
        self.bottom_panel.log_panel_minimized = false;
        if self.settings_form.settings.dock.bottom_tab != self.bottom_panel.bottom_panel_tab {
            self.settings_form.settings.dock.bottom_tab = self.bottom_panel.bottom_panel_tab;
            self.save_settings();
        }
        self.workspace_dock
            .set_bottom_state(true, false, window, cx);
        match self.bottom_panel.bottom_panel_tab {
            BottomPanelTab::Terminal => {
                let terminal = self.active_terminal_view(cx);
                window.focus(&terminal.read(cx).focus_handle(cx), cx);
            }
            BottomPanelTab::Reflog => self.ensure_reflog_loaded(false, cx),
            BottomPanelTab::RepoLog => self.ensure_repo_log_loaded(cx),
            BottomPanelTab::AppLog => self.ensure_app_log_loaded(cx),
        }
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    pub fn ensure_repo_log_loaded(&mut self, cx: &mut Context<Self>) {
        if !self.bottom_panel.log_panel_open
            || self.bottom_panel.log_panel_minimized
            || self.bottom_panel.bottom_panel_tab != BottomPanelTab::RepoLog
            || self.active_tab().is_none()
        {
            return;
        }
        let directories = self.active_tab_log_directories(cx);
        let current_revision = githunk_logger::oplog::revision();
        let errors_only = self.bottom_panel.log_panel_errors_only;
        let cache_hit = self.bottom_panel.log_panel_cache.as_ref().is_some_and(|c| {
            c.revision == current_revision
                && c.errors_only == errors_only
                && c.directories == directories
        });
        if cache_hit {
            self.bottom_panel.repo_log_loading = false;
            self.bottom_panel.repo_log_loading_key = None;
            return;
        }
        let key = (current_revision, directories, errors_only);
        if self.bottom_panel.repo_log_loading
            && self.bottom_panel.repo_log_loading_key.as_ref() == Some(&key)
        {
            return;
        }
        self.bottom_panel.repo_log_loading = true;
        self.bottom_panel.repo_log_loading_key = Some(key.clone());
        cx.spawn(async move |app, cx| {
            let dirs_for_bg = key.1.clone();
            let rev = key.0;
            let errs = key.2;
            let built = cx
                .background_executor()
                .spawn(async move { ui::build_repo_log_cache(rev, dirs_for_bg, errs) })
                .await;
            app.update(cx, |app, cx| {
                let matches_current_target = app.bottom_panel.log_panel_errors_only == key.2
                    && app.active_tab_log_directories(cx) == key.1;
                let not_older_than_cached =
                    app.bottom_panel.log_panel_cache.as_ref().is_none_or(|c| {
                        c.revision <= key.0 || c.errors_only != key.2 || c.directories != key.1
                    });
                if matches_current_target && not_older_than_cached {
                    app.bottom_panel.log_panel_cache = Some(built);
                }
                if app.bottom_panel.repo_log_loading_key.as_ref() == Some(&key) {
                    app.bottom_panel.repo_log_loading = false;
                    app.bottom_panel.repo_log_loading_key = None;
                }
                if matches_current_target && not_older_than_cached {
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn ensure_app_log_loaded(&mut self, cx: &mut Context<Self>) {
        if !self.bottom_panel.log_panel_open
            || self.bottom_panel.log_panel_minimized
            || self.bottom_panel.bottom_panel_tab != BottomPanelTab::AppLog
        {
            return;
        }
        let current_revision = githunk_logger::app_log::revision();
        let filter = self.bottom_panel.app_log_filter;
        let cache_hit = self
            .bottom_panel
            .app_log_cache
            .as_ref()
            .is_some_and(|c| c.revision == current_revision && c.filter == filter);
        if cache_hit {
            self.bottom_panel.app_log_loading = false;
            self.bottom_panel.app_log_loading_key = None;
            return;
        }
        let key = (current_revision, filter);
        if self.bottom_panel.app_log_loading
            && self.bottom_panel.app_log_loading_key.as_ref() == Some(&key)
        {
            return;
        }
        self.bottom_panel.app_log_loading = true;
        self.bottom_panel.app_log_loading_key = Some(key);
        cx.spawn(async move |app, cx| {
            let built = cx
                .background_executor()
                .spawn(async move { ui::build_app_log_cache(current_revision, filter) })
                .await;
            app.update(cx, |app, cx| {
                let matches_current_filter = app.bottom_panel.app_log_filter == key.1;
                let not_older_than_cached = app
                    .bottom_panel
                    .app_log_cache
                    .as_ref()
                    .is_none_or(|c| c.revision <= key.0 || c.filter != key.1);
                if matches_current_filter && not_older_than_cached {
                    app.bottom_panel.app_log_cache = Some(built);
                }
                if app.bottom_panel.app_log_loading_key.as_ref() == Some(&key) {
                    app.bottom_panel.app_log_loading = false;
                    app.bottom_panel.app_log_loading_key = None;
                }
                if matches_current_filter && not_older_than_cached {
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn set_log_panel_minimized(
        &mut self,
        minimized: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.bottom_panel.log_panel_open {
            return;
        }
        self.bottom_panel.log_panel_minimized = minimized;
        self.workspace_dock
            .set_bottom_state(true, minimized, window, cx);
        if minimized {
            self.release_hidden_log_caches();
        } else {
            match self.bottom_panel.bottom_panel_tab {
                BottomPanelTab::Terminal => {
                    let terminal = self.active_terminal_view(cx);
                    window.focus(&terminal.read(cx).focus_handle(cx), cx);
                }
                BottomPanelTab::Reflog => self.ensure_reflog_loaded(false, cx),
                BottomPanelTab::RepoLog => self.ensure_repo_log_loaded(cx),
                BottomPanelTab::AppLog => self.ensure_app_log_loaded(cx),
            }
        }
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    pub fn toggle_log_panel_minimized(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_log_panel_minimized(!self.bottom_panel.log_panel_minimized, window, cx);
    }

    pub fn set_bottom_panel_tab(
        &mut self,
        tab: BottomPanelTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bottom_panel.bottom_panel_tab != tab {
            self.bottom_panel.bottom_panel_tab = tab;
            app_log::info("ui", "switch-bottom-panel-tab", format!("{tab:?}"));
        }
        if self.settings_form.settings.dock.bottom_tab != tab {
            self.settings_form.settings.dock.bottom_tab = tab;
            self.save_settings();
        }
        if self.bottom_panel.log_panel_minimized {
            self.set_log_panel_minimized(false, window, cx);
            return;
        }
        match tab {
            BottomPanelTab::Terminal => {
                self.release_hidden_log_caches();
                let terminal = self.active_terminal_view(cx);
                window.focus(&terminal.read(cx).focus_handle(cx), cx);
            }
            BottomPanelTab::Reflog => {
                self.release_hidden_log_caches();
                self.ensure_reflog_loaded(false, cx);
            }
            BottomPanelTab::RepoLog => {
                self.bottom_panel.app_log_cache = None;
                self.ensure_repo_log_loaded(cx);
            }
            BottomPanelTab::AppLog => {
                self.bottom_panel.log_panel_cache = None;
                self.ensure_app_log_loaded(cx);
            }
        }
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    fn default_terminal_dir(&self) -> PathBuf {
        self.host
            .home_dir()
            .or_else(|| self.host.default_export_dir())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn active_terminal_scope(&self, cx: &App) -> (Option<(u64, PathBuf)>, PathBuf) {
        if let Some(tab) = self.active_tab() {
            let tab = tab.read(cx);
            let dir = tab.active_worktree.clone();
            (Some((tab.id, dir.clone())), dir)
        } else {
            (None, self.default_terminal_dir())
        }
    }

    pub fn sync_terminal_visibility(&mut self, cx: &mut Context<Self>) {
        let terminal_visible = self.active_tab().is_some()
            && self.bottom_panel.log_panel_open
            && !self.bottom_panel.log_panel_minimized
            && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal;
        if terminal_visible {
            self.notify_plugin_view_opened("terminal");
        }
        let visible_id = if terminal_visible {
            let (scope, _) = self.active_terminal_scope(cx);
            match scope {
                Some(ref key) => self
                    .bottom_panel
                    .terminal_sessions
                    .get(key)
                    .and_then(TerminalSessionGroup::active_view),
                None => self.bottom_panel.fallback_terminal_sessions.active_view(),
            }
            .map(|view| view.entity_id())
        } else {
            None
        };

        if !self.bottom_panel.terminal_visibility_dirty
            && self.bottom_panel.last_visible_terminal_id == visible_id
        {
            return;
        }
        self.bottom_panel.last_visible_terminal_id = visible_id;
        self.bottom_panel.terminal_visibility_dirty = false;

        let views: Vec<_> = self
            .bottom_panel
            .terminal_sessions
            .values()
            .chain(std::iter::once(
                &self.bottom_panel.fallback_terminal_sessions,
            ))
            .flat_map(|group| group.instances.iter().map(|instance| instance.view.clone()))
            .collect();
        for view in views {
            let target_visible = Some(view.entity_id()) == visible_id;
            if view.read(cx).is_visible() != target_visible {
                view.update(cx, |view, cx| view.set_visible(target_visible, cx));
            }
        }
    }

    pub fn set_terminal_executor(
        &mut self,
        executor: Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>>,
        cx: &mut Context<Self>,
    ) {
        self.services.terminal = executor.clone();
        let views: Vec<_> = self
            .bottom_panel
            .terminal_sessions
            .values()
            .chain(std::iter::once(
                &self.bottom_panel.fallback_terminal_sessions,
            ))
            .flat_map(|group| group.instances.iter().map(|instance| instance.view.clone()))
            .collect();
        for view in views {
            let exec = executor.clone();
            view.update(cx, |view, cx| view.set_executor(exec, cx));
        }
    }

    fn spawn_terminal_instance(
        &mut self,
        dir: PathBuf,
        cx: &mut Context<Self>,
    ) -> TerminalInstance {
        let id = self.bottom_panel.next_terminal_id;
        self.bottom_panel.next_terminal_id += 1;
        let factory = self
            .plugins
            .services()
            .get::<githunk_terminal::TerminalBackendKey>();
        let executor = self.services.terminal.clone();
        let view = cx.new(|cx| {
            ui::TerminalView::new_with_factory(factory.as_deref(), dir, executor, cx)
        });
        let _subscription = cx.observe(&view, |_, view, cx| {
            if view.read(cx).is_visible() {
                cx.notify();
            }
        });
        self.bottom_panel.terminal_visibility_dirty = true;
        let _event_subscription =
            cx.subscribe(&view, |app, view, _event: &ui::TerminalViewEvent, cx| {
                app.notify_terminal_pet_alert(&view, cx);
            });
        TerminalInstance {
            id,
            view,
            _subscription,
            _event_subscription,
        }
    }

    fn ensure_active_terminal_group(&mut self, cx: &mut Context<Self>) {
        let (scope, dir) = self.active_terminal_scope(cx);
        let is_empty = match &scope {
            Some(key) => self
                .bottom_panel
                .terminal_sessions
                .get(key)
                .is_none_or(|group| group.instances.is_empty()),
            None => self
                .bottom_panel
                .fallback_terminal_sessions
                .instances
                .is_empty(),
        };
        if !is_empty {
            return;
        }
        let instance = self.spawn_terminal_instance(dir, cx);
        let group = match scope {
            Some(key) => self.bottom_panel.terminal_sessions.entry(key).or_default(),
            None => &mut self.bottom_panel.fallback_terminal_sessions,
        };
        group.instances.push(instance);
        group.active_index = 0;
    }

    pub fn active_terminal_view(&mut self, cx: &mut Context<Self>) -> Entity<ui::TerminalView> {
        self.ensure_active_terminal_group(cx);
        let (scope, _) = self.active_terminal_scope(cx);
        let group = match scope {
            Some(key) => self
                .bottom_panel
                .terminal_sessions
                .get(&key)
                .expect("terminal group ensured"),
            None => &self.bottom_panel.fallback_terminal_sessions,
        };
        group.active_view().expect("active terminal ensured")
    }

    pub fn restart_active_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.active_terminal_view(cx);
        view.update(cx, |view, cx| view.restart(cx));
        window.focus(&view.read(cx).focus_handle(cx), cx);
    }

    pub fn clear_active_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.active_terminal_view(cx);
        view.update(cx, |view, cx| view.clear(cx));
        window.focus(&view.read(cx).focus_handle(cx), cx);
    }

    pub fn active_terminal_tabs(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (Vec<ui::TerminalTabItem>, usize, Entity<ui::TerminalView>) {
        self.ensure_active_terminal_group(cx);
        let (scope, _) = self.active_terminal_scope(cx);
        let group = match scope {
            Some(key) => self
                .bottom_panel
                .terminal_sessions
                .get(&key)
                .expect("terminal group ensured"),
            None => &self.bottom_panel.fallback_terminal_sessions,
        };
        let items = group
            .instances
            .iter()
            .map(|instance| ui::TerminalTabItem {
                id: instance.id,
                title: instance.view.read(cx).display_title().to_owned(),
            })
            .collect();
        let active_index = group
            .active_index
            .min(group.instances.len().saturating_sub(1));
        let view = group.active_view().expect("active terminal ensured");
        (items, active_index, view)
    }

    pub fn add_terminal_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_active_terminal_group(cx);
        let (scope, dir) = self.active_terminal_scope(cx);
        let instance = self.spawn_terminal_instance(dir, cx);
        let view = instance.view.clone();
        let group = match scope {
            Some(key) => self.bottom_panel.terminal_sessions.entry(key).or_default(),
            None => &mut self.bottom_panel.fallback_terminal_sessions,
        };
        group.instances.push(instance);
        let active_index = group.instances.len() - 1;
        group.active_index = active_index;
        self.bottom_panel
            .terminal_tabs_scroll
            .scroll_to_item(active_index);
        window.focus(&view.read(cx).focus_handle(cx), cx);
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    pub fn select_terminal_session(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (scope, _) = self.active_terminal_scope(cx);
        let view = {
            let group = match scope {
                Some(key) => self.bottom_panel.terminal_sessions.get_mut(&key),
                None => Some(&mut self.bottom_panel.fallback_terminal_sessions),
            };
            let Some(group) = group else {
                return;
            };
            if index >= group.instances.len() {
                return;
            }
            group.active_index = index;
            group.active_view()
        };
        self.bottom_panel.terminal_tabs_scroll.scroll_to_item(index);
        if let Some(view) = view {
            window.focus(&view.read(cx).focus_handle(cx), cx);
        }
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    pub fn close_terminal_session(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (scope, _) = self.active_terminal_scope(cx);
        let view = {
            let group = match scope {
                Some(key) => self.bottom_panel.terminal_sessions.get_mut(&key),
                None => Some(&mut self.bottom_panel.fallback_terminal_sessions),
            };
            let Some(group) = group else {
                return;
            };
            if group.instances.len() <= 1 || index >= group.instances.len() {
                return;
            }
            group.instances.remove(index);
            if group.active_index >= group.instances.len() {
                group.active_index = group.instances.len() - 1;
            } else if index < group.active_index {
                group.active_index = group.active_index.saturating_sub(1);
            }
            group.active_view()
        };
        if let Some(view) = view {
            window.focus(&view.read(cx).focus_handle(cx), cx);
        }
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    pub fn update_terminal_tab_drag_auto_scroll(
        &mut self,
        cursor: gpui_kit::Point<gpui_kit::Pixels>,
        viewport_bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let within_y = cursor.y >= viewport_bounds.top() - gpui_kit::px(24.0)
            && cursor.y <= viewport_bounds.bottom() + gpui_kit::px(24.0);
        if !within_y {
            self.bottom_panel.terminal_tab_drag_cursor_x = None;
            self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
            return;
        }
        self.bottom_panel.terminal_tab_drag_cursor_x = Some(f32::from(cursor.x));
        if tabs::auto_scroll_horizontal_tab_bar(&self.bottom_panel.terminal_tabs_scroll, cursor.x) {
            cx.notify();
            if self
                .bottom_panel
                .terminal_tab_drag_auto_scroll_task
                .is_none()
            {
                let task = cx.spawn(async move |app, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                        let keep_going = app
                            .update(cx, |app, cx| {
                                if !cx.has_active_drag() {
                                    app.bottom_panel.terminal_tab_drag_cursor_x = None;
                                    app.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
                                    return false;
                                }
                                let Some(cursor_x) = app.bottom_panel.terminal_tab_drag_cursor_x
                                else {
                                    app.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
                                    return false;
                                };
                                if tabs::auto_scroll_horizontal_tab_bar(
                                    &app.bottom_panel.terminal_tabs_scroll,
                                    gpui_kit::px(cursor_x),
                                ) {
                                    cx.notify();
                                    true
                                } else {
                                    app.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !keep_going {
                            break;
                        }
                    }
                });
                self.bottom_panel.terminal_tab_drag_auto_scroll_task = Some(task);
            }
        } else {
            self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
        }
    }

    pub fn set_terminal_tab_drag_indicator(
        &mut self,
        indicator: Option<(u64, DragInsertSide)>,
        cx: &mut Context<Self>,
    ) {
        if self.bottom_panel.terminal_tab_drag_indicator != indicator {
            self.bottom_panel.terminal_tab_drag_indicator = indicator;
            cx.notify();
        }
    }

    pub fn drop_terminal_session(
        &mut self,
        dragged_id: u64,
        target_id: u64,
        cx: &mut Context<Self>,
    ) {
        self.bottom_panel.terminal_tab_drag_cursor_x = None;
        self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
        let indicator = self.bottom_panel.terminal_tab_drag_indicator.take();
        if let Some((indicator_target, side)) = indicator
            && indicator_target == target_id
        {
            self.move_terminal_session_with_side(dragged_id, target_id, side, cx);
        } else {
            self.move_terminal_session_with_side(dragged_id, target_id, DragInsertSide::Before, cx);
        }
    }

    pub fn drop_terminal_session_at_indicator(&mut self, dragged_id: u64, cx: &mut Context<Self>) {
        self.bottom_panel.terminal_tab_drag_cursor_x = None;
        self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
        if let Some((target_id, side)) = self.bottom_panel.terminal_tab_drag_indicator.take() {
            self.move_terminal_session_with_side(dragged_id, target_id, side, cx);
        }
    }

    pub fn move_terminal_session_with_side(
        &mut self,
        dragged_id: u64,
        target_id: u64,
        side: DragInsertSide,
        cx: &mut Context<Self>,
    ) {
        self.bottom_panel.terminal_tab_drag_indicator = None;
        self.bottom_panel.terminal_tab_drag_cursor_x = None;
        self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
        let (scope, _) = self.active_terminal_scope(cx);
        let group = match scope {
            Some(key) => self.bottom_panel.terminal_sessions.get_mut(&key),
            None => Some(&mut self.bottom_panel.fallback_terminal_sessions),
        };
        let Some(group) = group else {
            return;
        };
        let (Some(from), Some(target_idx)) = (
            group
                .instances
                .iter()
                .position(|inst| inst.id == dragged_id),
            group.instances.iter().position(|inst| inst.id == target_id),
        ) else {
            return;
        };
        if from == target_idx {
            cx.notify();
            return;
        }
        let desired_slot = match side {
            DragInsertSide::Before => target_idx,
            DragInsertSide::After => target_idx + 1,
        };
        let to = if from < desired_slot {
            desired_slot - 1
        } else {
            desired_slot
        };
        if from == to || to >= group.instances.len() {
            cx.notify();
            return;
        }
        let moved = group.instances.remove(from);
        group.instances.insert(to, moved);
        let active = group.active_index;
        group.active_index = if active == from {
            to
        } else if from < to && active > from && active <= to {
            active - 1
        } else if from > to && active >= to && active < from {
            active + 1
        } else {
            active
        };
        self.bottom_panel
            .terminal_tabs_scroll
            .scroll_to_item(group.active_index);
        cx.notify();
    }

    pub fn ensure_inspector_expanded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inspector_collapsed {
            self.set_inspector_collapsed(false, window, cx);
        }
    }

    pub fn set_inspector_collapsed(
        &mut self,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inspector_collapsed != collapsed {
            self.inspector_collapsed = collapsed;
        }
        if self.settings_form.settings.dock.right_collapsed != collapsed {
            self.settings_form.settings.dock.right_collapsed = collapsed;
            self.save_settings();
        }
        self.workspace_dock
            .set_inspector_collapsed(collapsed, window, cx);
        cx.notify();
    }

    pub fn toggle_log_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_log_panel_open(!self.bottom_panel.log_panel_open, window, cx);
    }

    pub fn active_tab_log_directories(&self, cx: &Context<Self>) -> Vec<PathBuf> {
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        let tab = tab.read(cx);
        let mut directories = Vec::new();
        let mut push_unique = |path: PathBuf| {
            if !directories.contains(&path) {
                directories.push(path);
            }
        };
        push_unique(tab.active_worktree.clone());
        push_unique(tab.path.clone());
        if let Some(snapshot) = &tab.snapshot {
            push_unique(snapshot.context.work_dir.clone());
            for worktree in &snapshot.worktrees {
                push_unique(worktree.path.clone());
            }
        }
        directories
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
