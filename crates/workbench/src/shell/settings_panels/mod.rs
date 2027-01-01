mod layout_and_logs;
mod terminal;
mod workspace_layout;
pub use layout_and_logs::is_conflict_error_message;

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
        self.schedule_save_settings_debounced(cx);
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
        if self.settings_form.code_diff_font_size_input.is_none() {
            let initial = format!("{}", self.code_diff_font_size().round() as u32);
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(initial)
                    .min(settings::CODE_DIFF_FONT_SIZE_MIN as f64)
                    .max(settings::CODE_DIFF_FONT_SIZE_MAX as f64)
            });
            let sub = cx.subscribe_in(&input, window, |app, state, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let raw = state.read(cx).value().trim().to_owned();
                    if let Ok(parsed) = raw.parse::<f32>() {
                        app.set_code_diff_font_size(parsed, window, cx);
                    }
                }
            });
            self.settings_form.code_diff_font_size_input = Some(input);
            self.settings_form._code_diff_font_size_subscription = Some(sub);
        }
        if self.settings_form.code_font_family_combobox.is_none() {
            let current_family = self.code_font_family().to_owned();
            let options = githunk_ui::fonts::code_font_options(cx);
            let selected_ix = options
                .iter()
                .position(|opt| opt.name == current_family)
                .map(|ix| vec![gpui_kit::component::IndexPath::default().row(ix)])
                .unwrap_or_default();
            let combo = cx.new(|cx| {
                ComboboxState::new(SearchableVec::new(options), selected_ix, window, cx)
                    .multiple(false)
                    .searchable(true)
            });
            let sub = cx.subscribe_in(
                &combo,
                window,
                |app,
                 _state,
                 event: &ComboboxEvent<SearchableVec<githunk_ui::fonts::CodeFontOption>>,
                 window,
                 cx| {
                    if let ComboboxEvent::Change(values) = event
                        && let Some(selected) = values.first()
                    {
                        app.set_code_font_family(selected.to_string(), window, cx);
                    }
                },
            );
            self.settings_form.code_font_family_combobox = Some(combo);
            self.settings_form._code_font_family_subscription = Some(sub);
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
                    }
                    | crate::plugin::SettingFieldKind::Directory {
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
                    crate::plugin::SettingFieldKind::Number { default, min, max } => {
                        if self.settings_form.plugin_text_inputs.contains_key(&map_key) {
                            continue;
                        }
                        let initial = self
                            .plugins
                            .settings_store()
                            .get(&plugin_id, &field.key)
                            .and_then(|v| v.as_f64())
                            .unwrap_or(*default);
                        let initial_str = if (initial - initial.round()).abs() < 1e-6 {
                            format!("{:.0}", initial)
                        } else {
                            format!("{initial}")
                        };
                        let min_v = *min;
                        let max_v = *max;
                        let input = cx.new(|cx| {
                            let mut state = InputState::new(window, cx).default_value(initial_str);
                            if let Some(m) = min_v {
                                state = state.min(m);
                            }
                            if let Some(m) = max_v {
                                state = state.max(m);
                            }
                            state
                        });
                        let pid = plugin_id.clone();
                        let fkey = field.key.clone();
                        let sub = cx.subscribe(&input, move |app, state, event, cx| {
                            if matches!(event, InputEvent::Change) {
                                let raw = state.read(cx).value().trim().to_owned();
                                if let Ok(mut parsed) = raw.parse::<f64>() {
                                    if let Some(m) = min_v {
                                        parsed = parsed.max(m);
                                    }
                                    if let Some(m) = max_v {
                                        parsed = parsed.min(m);
                                    }
                                    if let Some(num) = serde_json::Number::from_f64(parsed) {
                                        app.set_plugin_setting(
                                            &pid,
                                            &fkey,
                                            serde_json::Value::Number(num),
                                            cx,
                                        );
                                    }
                                }
                            }
                        });
                        self.settings_form.plugin_text_inputs.insert(map_key, input);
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
        self.settings_form.settings.theme = theme.clone();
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
        if let Some(name_input) = self.settings_form.theme_editor.name_input.clone() {
            name_input.update(cx, |input, cx| {
                input.set_placeholder(
                    t!("settings.theme_editor.name_placeholder").to_string(),
                    window,
                    cx,
                );
            });
        }
        if let Some(json_input) = self.settings_form.theme_editor.json_input.clone() {
            json_input.update(cx, |input, cx| {
                input.set_placeholder(
                    t!("settings.theme_editor.json_placeholder").to_string(),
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
                    crate::plugin::SettingFieldKind::String { placeholder, .. }
                    | crate::plugin::SettingFieldKind::Directory { placeholder, .. } => {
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
        self.plugins.refresh_locale_views(&locale, window, cx);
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
            // Page 1 is Appearance/Themes.
            SettingsSection::Repository => 2,
            // Pages 0..=2 are General, Appearance, Repository; injected feature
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

    pub fn refresh_settings_storage_summaries(&mut self, cx: &mut Context<Self>) {
        self.settings_form.storage_summary_generation = self
            .settings_form
            .storage_summary_generation
            .wrapping_add(1);
        self.settings_form.storage_summary_loaded = true;
        let generation = self.settings_form.storage_summary_generation;
        #[cfg(any(test, feature = "test-support"))]
        {
            let _ = (generation, cx);
            self.settings_form.log_storage_summary = githunk_logger::oplog::storage_summary();
            self.settings_form.cli_install_status = Some(self.host.cli_install_status());
        }
        #[cfg(not(any(test, feature = "test-support")))]
        {
            let host = Arc::clone(&self.host);
            cx.spawn(async move |app, cx| {
                let (log_summary, cli_status) = cx
                    .background_executor()
                    .spawn(async move {
                        (
                            githunk_logger::oplog::storage_summary(),
                            host.cli_install_status(),
                        )
                    })
                    .await;
                app.update(cx, |app, cx| {
                    if app.settings_form.storage_summary_generation == generation {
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
        self.settings_form.inputs_initialized = false;
        self.settings_form.branch_grouping_rule_inputs.clear();
        self.settings_form
            .branch_grouping_rule_subscriptions
            .clear();
        self.settings_form.code_diff_font_size_input = None;
        self.settings_form._code_diff_font_size_subscription = None;
        self.settings_form.code_font_family_combobox = None;
        self.settings_form._code_font_family_subscription = None;
        self.settings_form.theme_editor.close();
        self.settings_form.plugin_text_inputs.clear();
        self.settings_form.plugin_textarea_inputs.clear();
        self.settings_form._plugin_input_subscriptions.clear();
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
        if let Some(path) = self.settings_form.keymap_path.clone() {
            Self::write_config_file_async_or_sync(Arc::clone(&self.host), path, json);
        } else if let Some(callback) = &self.platform_callbacks.on_save_keymap_json {
            callback(json);
        }
    }

    fn serialize_settings_json(&self) -> Option<String> {
        let mut settings_to_save = self.settings_form.settings.clone();
        let plugin_snapshot = self.plugins.settings_store().snapshot();
        if !plugin_snapshot.is_empty() {
            settings_to_save.plugins = plugin_snapshot;
        }
        match serde_json::to_string_pretty(&settings_to_save) {
            Ok(json) => Some(json),
            Err(error) => {
                log::warn!("Could not serialize settings: {error}");
                None
            }
        }
    }

    fn write_config_file_sync(host: &dyn githunk_platform::AppHost, path: &Path, json: &str) {
        static CONFIG_WRITE_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> =
            std::sync::OnceLock::new();
        let _guard = CONFIG_WRITE_LOCK
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Err(error) = host.write_exported_file(path, json.as_bytes()) {
            log::warn!("Could not save {}: {error}", path.display());
        }
    }

    fn write_config_file_async_or_sync(
        host: Arc<dyn githunk_platform::AppHost>,
        path: PathBuf,
        json: String,
    ) {
        #[cfg(all(not(target_family = "wasm"), not(any(test, feature = "test-support"))))]
        {
            let host_clone = Arc::clone(&host);
            let path_clone = path.clone();
            let json_clone = json.clone();
            if githunk_executor::GithunkExecutor::global().spawn(
                githunk_executor::GithunkExecutorPool::DiffAndMetadata,
                move || {
                    Self::write_config_file_sync(host_clone.as_ref(), &path_clone, &json_clone);
                },
            ) {
                return;
            }
        }
        Self::write_config_file_sync(host.as_ref(), &path, &json);
    }

    pub fn save_settings(&self) {
        if self.detached_diff_host.is_some() {
            return;
        }
        let Some(json) = self.serialize_settings_json() else {
            return;
        };
        if let Some(path) = self.settings_form.settings_path.clone() {
            Self::write_config_file_async_or_sync(Arc::clone(&self.host), path, json);
        } else if let Some(callback) = &self.platform_callbacks.on_save_settings_json {
            callback(json);
        }
    }

    fn save_settings_sync(&self) {
        if self.detached_diff_host.is_some() {
            return;
        }
        let Some(json) = self.serialize_settings_json() else {
            return;
        };
        if let Some(path) = &self.settings_form.settings_path {
            Self::write_config_file_sync(self.host.as_ref(), path, &json);
        } else if let Some(callback) = &self.platform_callbacks.on_save_settings_json {
            callback(json);
        }
    }

    /// Debounces high-frequency settings updates (such as window bounds changes,
    /// dock/sidebar resize drags, or text inputs) and writes them off the UI thread.
    pub fn schedule_save_settings_debounced(&mut self, cx: &mut Context<Self>) {
        if self.detached_diff_host.is_some() {
            return;
        }
        if cfg!(any(test, feature = "test-support")) {
            self.save_settings_sync();
            return;
        }
        self.window_bounds_save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            let payload = this
                .update(cx, |app, _| {
                    app.window_bounds_save_task = None;
                    let json = app.serialize_settings_json()?;
                    Some((
                        app.settings_form.settings_path.clone(),
                        app.platform_callbacks.on_save_settings_json.clone(),
                        app.host.clone(),
                        json,
                    ))
                })
                .ok()
                .flatten();
            let Some((path, callback, host, json)) = payload else {
                return;
            };
            if let Some(path) = path {
                Self::write_config_file_async_or_sync(host, path, json);
            } else if let Some(callback) = callback {
                cx.update(|_| callback(json));
            }
        }));
    }

    pub fn flush_pending_settings_save(&mut self) {
        if self.window_bounds_save_task.take().is_some() {
            self.save_settings_sync();
        }
    }
}
