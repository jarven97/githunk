mod layout_and_logs;
mod terminal;
pub use terminal::is_conflict_error_message;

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
            let page_ix = self
                .settings_form
                .pending_settings_page_id
                .take()
                .and_then(|page_id| self.plugin_settings_page_index(&page_id))
                .unwrap_or_else(|| {
                    self.settings_section_page_index(self.settings_form.active_section)
                });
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
        self.ensure_plugin_setting_inputs_initialized(window, cx);
    }

    fn ensure_plugin_setting_inputs_initialized(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = i18n::current();
        let sections = self.plugins.settings_sections().to_vec();
        for section in &sections {
            let plugin_id = section.plugin_id.to_owned();
            for field in &section.fields {
                let map_key = (plugin_id.clone(), field.key.clone());
                let current_val = self
                    .plugins
                    .settings_store()
                    .get(&plugin_id, &field.key)
                    .and_then(|v| v.as_str().map(str::to_owned));
                match &field.kind {
                    crate::plugin::SettingFieldKind::String {
                        default,
                        placeholder,
                    } => {
                        if self.settings_form.plugin_text_inputs.contains_key(&map_key) {
                            continue;
                        }
                        let initial = current_val.unwrap_or_else(|| default.clone());
                        let ph = placeholder
                            .as_ref()
                            .map(|p| p.resolve(&locale).to_owned())
                            .unwrap_or_default();
                        let input = cx.new(|cx| {
                            let mut state = InputState::new(window, cx).placeholder(ph);
                            if !initial.is_empty() {
                                state.set_value(initial, window, cx);
                            }
                            state
                        });
                        let pid = plugin_id.clone();
                        let fkey = field.key.clone();
                        let sub = cx.subscribe(&input, move |app, state, event, cx| {
                            if matches!(event, InputEvent::Change) {
                                let val = state.read(cx).value().to_string();
                                app.set_plugin_setting(
                                    &pid,
                                    &fkey,
                                    serde_json::Value::String(val),
                                    cx,
                                );
                            }
                        });
                        self.settings_form.plugin_text_inputs.insert(map_key, input);
                        self.settings_form._plugin_input_subscriptions.push(sub);
                    }
                    crate::plugin::SettingFieldKind::TextArea {
                        default,
                        placeholder,
                        ..
                    } => {
                        if self
                            .settings_form
                            .plugin_textarea_inputs
                            .contains_key(&map_key)
                        {
                            continue;
                        }
                        let initial = current_val.unwrap_or_else(|| default.clone());
                        let ph = placeholder
                            .as_ref()
                            .map(|p| p.resolve(&locale).to_owned())
                            .unwrap_or_default();
                        let input = cx.new(|cx| {
                            let mut state = TextareaState::new(window, cx).placeholder(ph);
                            if !initial.is_empty() {
                                state.set_value(initial, window, cx);
                            }
                            state
                        });
                        let pid = plugin_id.clone();
                        let fkey = field.key.clone();
                        let sub = cx.subscribe(&input, move |app, state, event, cx| {
                            if matches!(event, InputEvent::Change) {
                                let val = state.read(cx).value().to_string();
                                app.set_plugin_setting(
                                    &pid,
                                    &fkey,
                                    serde_json::Value::String(val),
                                    cx,
                                );
                            }
                        });
                        self.settings_form
                            .plugin_textarea_inputs
                            .insert(map_key, input);
                        self.settings_form._plugin_input_subscriptions.push(sub);
                    }
                    _ => {}
                }
            }
        }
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

    pub(crate) fn refresh_locale_input_placeholders(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        let locale = i18n::current();
        for section in self.plugins.settings_sections() {
            for field in &section.fields {
                let map_key = (section.plugin_id.to_owned(), field.key.clone());
                match &field.kind {
                    crate::plugin::SettingFieldKind::String { placeholder, .. } => {
                        if let Some(input) = self.settings_form.plugin_text_inputs.get(&map_key) {
                            let ph = placeholder
                                .as_ref()
                                .map(|p| p.resolve(&locale).to_owned())
                                .unwrap_or_default();
                            input.update(cx, |input, cx| input.set_placeholder(ph, window, cx));
                        }
                    }
                    crate::plugin::SettingFieldKind::TextArea { placeholder, .. } => {
                        if let Some(input) = self.settings_form.plugin_textarea_inputs.get(&map_key)
                        {
                            let ph = placeholder
                                .as_ref()
                                .map(|p| p.resolve(&locale).to_owned())
                                .unwrap_or_default();
                            input.update(cx, |input, cx| input.set_placeholder(ph, window, cx));
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(svc) = self
            .plugins
            .services()
            .get::<githunk_plugin_api::ActivityRuntimeServiceKey>()
        {
            svc.refresh_locale(window, cx);
        }
    }

    pub(crate) fn apply_embedded_or_global_language(
        &mut self,
        language: LanguagePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(callback) = self.platform_callbacks.on_locale_change.clone() {
            let locale = i18n::resolve(language);
            let saved = i18n::current();
            i18n::apply_locale(locale);
            self.plugins.set_locale(locale);
            self.refresh_locale_input_placeholders(window, cx);
            i18n::apply_locale(&saved);
            self.plugins.set_locale(&saved);
            callback(locale, cx);
            return;
        }
        i18n::apply(language);
        self.plugins.set_locale(&i18n::current());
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

    pub fn settings_section_page_index(&self, section: SettingsSection) -> usize {
        match section {
            SettingsSection::General => 0,
            SettingsSection::Repository => 1,
            SettingsSection::Activity => 2,
            // Pages 0..=2 are General, Repository, Activity; injected feature
            // pages follow at 3..3+N, and Shortcuts is always the final page.
            SettingsSection::Shortcuts => 3 + self.plugin_settings_page_count(),
        }
    }

    pub fn plugin_settings_page_count(&self) -> usize {
        let mut seen: Vec<&str> = Vec::new();
        for section in self.plugins.settings_sections() {
            if let crate::plugin::SettingsPlacement::Page { id, .. } = &section.placement
                && !seen.contains(&id.as_str())
            {
                seen.push(id.as_str());
            }
        }
        seen.len()
    }

    pub fn set_settings_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        let page_ix = self.settings_section_page_index(section);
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
        self.settings_form.pending_settings_page_id = None;
        if self.settings_form.active_section != section {
            self.settings_form.active_section = section;
            cx.notify();
        }
    }

    pub fn plugin_settings_page_index(&self, page_id: &str) -> Option<usize> {
        let mut seen: Vec<&str> = Vec::new();
        for section in self.plugins.settings_sections() {
            if let crate::plugin::SettingsPlacement::Page { id, .. } = &section.placement
                && !seen.contains(&id.as_str())
            {
                if id == page_id {
                    return Some(3 + seen.len());
                }
                seen.push(id.as_str());
            }
        }
        None
    }

    pub fn open_plugin_settings_page(&mut self, page_id: &str, cx: &mut Context<Self>) {
        if let Some(page_ix) = self.plugin_settings_page_index(page_id) {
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
                self.settings_form.pending_settings_page_id = None;
            } else {
                self.settings_form.pending_settings_page_id = Some(page_id.to_owned());
            }
        }
        self.open_settings(cx);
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
                emails: githunk_core::parse_alias_emails(row.emails.read(cx).value().as_ref()),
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
        let summary_fn = self
            .plugins
            .services()
            .get::<githunk_plugin_api::ActivityRuntimeServiceKey>()
            .map(|svc| svc.disk_cache_summary_fn());
        #[cfg(any(test, feature = "test-support"))]
        {
            let _ = (generation, cx);
            self.settings_form.activity_cache_summary =
                summary_fn.map(|f| f(&cache_dir)).unwrap_or_default();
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
                            summary_fn.map(|f| f(&cache_dir)).unwrap_or_default(),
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
        self.settings_form.active_section = SettingsSection::General;
        self.settings_form.pending_settings_page_id = None;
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
        let updated = if let Some(spec) = self
            .plugins
            .shortcuts()
            .iter()
            .find(|s| s.command_id == action_id)
            .cloned()
        {
            self.settings_form
                .keymap
                .set_plugin_keystroke(&spec, &binding)
        } else {
            self.settings_form
                .keymap
                .set_keystroke(&action_id, &binding)
        };
        if updated {
            self.reapply_all_keybindings(cx);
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
        let updated = if let Some(spec) = self
            .plugins
            .shortcuts()
            .iter()
            .find(|s| s.command_id == action_id)
            .cloned()
        {
            self.settings_form.keymap.unbind_plugin(&spec)
        } else {
            self.settings_form.keymap.unbind(action_id)
        };
        if updated {
            self.reapply_all_keybindings(cx);
            self.save_keymap();
            cx.notify();
        }
    }

    pub fn reset_keymap_action(&mut self, action_id: &str, cx: &mut Context<Self>) {
        if self.settings_form.recording_keymap_action.as_deref() == Some(action_id) {
            self.settings_form.recording_keymap_action = None;
        }
        if self.settings_form.keymap.reset_action(action_id) {
            self.reapply_all_keybindings(cx);
            self.save_keymap();
            cx.notify();
        }
    }

    pub fn reset_all_keymaps(&mut self, cx: &mut Context<Self>) {
        self.settings_form.recording_keymap_action = None;
        if self.settings_form.keymap.reset_all() {
            self.reapply_all_keybindings(cx);
            self.save_keymap();
            cx.notify();
        }
    }

    pub fn save_keymap(&self) {
        let json = match serde_json::to_string_pretty(&self.settings_form.keymap) {
            Ok(json) => json,
            Err(error) => {
                log::warn!("Could not serialize keymap: {error}");
                return;
            }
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
        if let Some(svc) = self
            .plugins
            .services()
            .get::<githunk_plugin_api::ActivityRuntimeServiceKey>()
        {
            svc.clear_caches(&self.activity_cache_dir, cx);
        }
        self.refresh_settings_storage_summaries(cx);
        cx.notify();
    }

    pub fn sync_activity_view_preferences(&mut self, cx: &mut Context<Self>) {
        if let Some(svc) = self
            .plugins
            .services()
            .get::<githunk_plugin_api::ActivityRuntimeServiceKey>()
        {
            let prefs = self
                .settings_form
                .settings
                .activity
                .to_activity_preferences();
            svc.update_preferences(prefs, cx);
        }
    }

    pub fn save_settings(&self) {
        let mut settings_to_save = self.settings_form.settings.clone();
        let plugin_snapshot = self.plugins.settings_store().snapshot();
        if !plugin_snapshot.is_empty() {
            settings_to_save.plugins = plugin_snapshot;
        }
        let json = match serde_json::to_string_pretty(&settings_to_save) {
            Ok(json) => json,
            Err(error) => {
                log::warn!("Could not serialize settings: {error}");
                return;
            }
        };
        if let Some(path) = &self.settings_form.settings_path {
            if let Err(error) = self.host.write_exported_file(path, json.as_bytes()) {
                log::warn!("Could not save {}: {error}", path.display());
            }
        } else if let Some(callback) = &self.platform_callbacks.on_save_settings_json {
            callback(json);
        }
    }
}
