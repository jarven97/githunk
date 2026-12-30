use std::collections::HashMap;

use githunk_ui::themes::{
    BUILTIN_FILE_ICON_THEME_ID, DiscoveredExternalTheme, ExternalThemeKind, ThemeService,
    import_color_themes_from_file, import_icon_theme_from_file, parse_any_color_theme_json,
    scan_local_editor_themes,
};
use githunk_ui::ui::settings::theme_editor_fields::{
    THEME_COLOR_FIELDS, ThemeEditorMode, find_color_field, hsla_to_hex, parse_hex_to_hsla,
    theme_config_to_pretty_json,
};
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_kit::component::{ThemeConfig, ThemeMode};

use super::*;

#[derive(Default)]
pub struct ThemeEditorState {
    pub open: bool,
    pub editing_original_name: Option<String>,
    pub mode: ThemeEditorMode,
    pub original_draft: Option<ThemeConfig>,
    pub draft: Option<ThemeConfig>,
    pub name_input: Option<Entity<InputState>>,
    pub _name_subscription: Option<Subscription>,
    pub json_input: Option<Entity<TextareaState>>,
    pub _json_subscription: Option<Subscription>,
    pub color_pickers: HashMap<&'static str, Entity<ColorPickerState>>,
    pub _color_picker_subscriptions: Vec<Subscription>,
    pub error: Option<String>,
    pub dirty: bool,
    /// Suppresses recursive change events while programmatically syncing inputs.
    pub syncing: bool,
}

impl ThemeEditorState {
    pub fn close(&mut self) {
        self.open = false;
        self.editing_original_name = None;
        self.mode = ThemeEditorMode::Visual;
        self.original_draft = None;
        self.draft = None;
        self.name_input = None;
        self._name_subscription = None;
        self.json_input = None;
        self._json_subscription = None;
        self.color_pickers.clear();
        self._color_picker_subscriptions.clear();
        self.error = None;
        self.dirty = false;
        self.syncing = false;
    }

    pub fn view_props(&self) -> ui::ThemeEditorViewProps {
        let draft = self.draft.as_ref();
        ui::ThemeEditorViewProps {
            open: self.open,
            editing_original_name: self.editing_original_name.clone(),
            mode: self.mode,
            is_dark: draft.is_some_and(|d| d.mode.is_dark()),
            dirty: self.dirty,
            name_input: self.name_input.clone(),
            json_input: self.json_input.clone(),
            color_pickers: self.color_pickers.clone(),
            draft_colors: draft.map(|d| d.colors.clone()).unwrap_or_default(),
            error: self.error.clone(),
        }
    }
}

fn with_app_label(base: &str, app_label: &str) -> String {
    let base = base.trim();
    let app = app_label.trim();
    if app.is_empty() {
        return base.to_owned();
    }
    let suffix = format!("({app})");
    if base.ends_with(&suffix) {
        base.to_owned()
    } else if base.is_empty() {
        app.to_owned()
    } else {
        format!("{base} {suffix}")
    }
}

impl AppShell {
    pub(crate) fn ensure_theme_studio_editor_initialized(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        ThemeService::ensure_initialized(cx);
    }

    pub(crate) fn set_file_icon_theme(
        &mut self,
        theme_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        ThemeService::set_active_icon_theme(Some(&theme_id), cx);
        self.settings_form.settings.file_icon_theme = Some(theme_id);
        self.save_settings();
        window.refresh();
        cx.notify();
    }

    fn open_theme_editor_with_draft(
        &mut self,
        draft: ThemeConfig,
        editing_original_name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        ThemeService::ensure_initialized(cx);
        let initial_name = draft.name.to_string();
        let initial_json = theme_config_to_pretty_json(&draft).unwrap_or_default();

        let name_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx)
                .placeholder(t!("settings.theme_editor.name_placeholder").to_string());
            if !initial_name.is_empty() {
                state.set_value(initial_name, window, cx);
            }
            state
        });
        let name_sub = cx.subscribe_in(&name_input, window, |app, state, event, window, cx| {
            if matches!(event, InputEvent::Change) && !app.settings_form.theme_editor.syncing {
                let next_name = state.read(cx).value().to_string();
                app.on_theme_editor_name_changed(next_name, window, cx);
            }
        });

        let json_input = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .placeholder(t!("settings.theme_editor.json_placeholder").to_string());
            if !initial_json.is_empty() {
                state.set_value(initial_json, window, cx);
            }
            state
        });
        let json_sub = cx.subscribe(&json_input, |app, _, event, cx| {
            if matches!(event, InputEvent::Change) && !app.settings_form.theme_editor.syncing {
                app.settings_form.theme_editor.dirty = true;
                app.settings_form.theme_editor.error = None;
                cx.notify();
            }
        });

        let mut color_pickers = HashMap::with_capacity(THEME_COLOR_FIELDS.len());
        let mut color_subs = Vec::with_capacity(THEME_COLOR_FIELDS.len());
        for spec in THEME_COLOR_FIELDS {
            let key = spec.key;
            let initial_hsla = (spec.get)(&draft.colors).and_then(|s| parse_hex_to_hsla(s));
            let picker = cx.new(|cx| {
                let state = ColorPickerState::new(window, cx);
                if let Some(color) = initial_hsla {
                    state.default_value(color)
                } else {
                    state
                }
            });
            let sub = cx.subscribe_in(
                &picker,
                window,
                move |app, _, event: &ColorPickerEvent, window, cx| {
                    if app.settings_form.theme_editor.syncing {
                        return;
                    }
                    if let ColorPickerEvent::Change(Some(hsla)) = event {
                        app.set_theme_editor_color_field(key, *hsla, window, cx);
                    }
                },
            );
            color_pickers.insert(key, picker);
            color_subs.push(sub);
        }

        let editor = &mut self.settings_form.theme_editor;
        editor.open = true;
        editor.editing_original_name = editing_original_name;
        editor.mode = ThemeEditorMode::Visual;
        editor.original_draft = Some(draft.clone());
        editor.draft = Some(draft);
        editor.name_input = Some(name_input);
        editor._name_subscription = Some(name_sub);
        editor.json_input = Some(json_input);
        editor._json_subscription = Some(json_sub);
        editor.color_pickers = color_pickers;
        editor._color_picker_subscriptions = color_subs;
        editor.error = None;
        editor.dirty = false;
        editor.syncing = false;
        cx.notify();
    }

    pub(crate) fn duplicate_active_theme_into_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        ThemeService::ensure_initialized(cx);
        let is_dark = cx.theme().is_dark();
        let draft = ThemeService::duplicate_active_for_editing(
            &self.settings_form.settings.theme,
            is_dark,
            cx,
        );
        self.open_theme_editor_with_draft(draft, None, window, cx);
    }

    pub(crate) fn open_theme_editor_for_existing(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        ThemeService::ensure_initialized(cx);
        let Some(existing) = ThemeService::resolve_color_theme(&name, cx) else {
            return;
        };
        let draft = (*existing).clone();
        self.open_theme_editor_with_draft(draft, Some(name), window, cx);
    }

    pub(crate) fn close_theme_editor(&mut self, cx: &mut Context<Self>) {
        self.settings_form.theme_editor.close();
        cx.notify();
    }

    fn sync_theme_editor_widgets_from_draft(
        &mut self,
        sync_name: bool,
        sync_json: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.settings_form.theme_editor.draft.clone() else {
            return;
        };
        self.settings_form.theme_editor.syncing = true;
        if sync_name && let Some(name_input) = self.settings_form.theme_editor.name_input.clone() {
            let target = draft.name.to_string();
            name_input.update(cx, |state, cx| state.set_value(target, window, cx));
        }
        if sync_json
            && let Some(json_input) = self.settings_form.theme_editor.json_input.clone()
            && let Ok(pretty) = theme_config_to_pretty_json(&draft)
        {
            json_input.update(cx, |state, cx| state.set_value(pretty, window, cx));
        }
        let pickers: Vec<(&'static str, Entity<ColorPickerState>)> = self
            .settings_form
            .theme_editor
            .color_pickers
            .iter()
            .map(|(&k, v)| (k, v.clone()))
            .collect();
        for (key, picker) in pickers {
            if let Some(spec) = find_color_field(key) {
                let parsed = (spec.get)(&draft.colors).and_then(|s| parse_hex_to_hsla(s));
                picker.update(cx, |state, cx| {
                    if let Some(color) = parsed {
                        state.set_value(color, window, cx);
                    } else {
                        state.clear_value(window, cx);
                    }
                });
            }
        }
        self.settings_form.theme_editor.syncing = false;
    }

    fn parse_theme_editor_json_into_draft(&mut self, cx: &App) -> Result<ThemeConfig, String> {
        let Some(json_input) = self.settings_form.theme_editor.json_input.as_ref() else {
            return Err(t!("settings.theme_editor.error_not_initialized").to_string());
        };
        let raw = json_input.read(cx).value().to_string();
        if raw.trim().is_empty() {
            return Err(t!("settings.theme_editor.error_empty_json").to_string());
        }
        let fallback_name = self
            .settings_form
            .theme_editor
            .draft
            .as_ref()
            .map(|d| d.name.to_string())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Custom Theme".to_owned());
        let themes = parse_any_color_theme_json(&raw, &fallback_name)?;
        themes
            .into_iter()
            .next()
            .ok_or_else(|| t!("settings.theme_editor.error_no_theme").to_string())
    }

    pub(crate) fn set_theme_editor_mode(
        &mut self,
        next_mode: ThemeEditorMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.theme_editor.mode == next_mode {
            return;
        }
        match next_mode {
            ThemeEditorMode::Json => {
                if let Some(draft) = self.settings_form.theme_editor.draft.clone() {
                    match theme_config_to_pretty_json(&draft) {
                        Ok(pretty) => {
                            self.settings_form.theme_editor.syncing = true;
                            if let Some(json_input) =
                                self.settings_form.theme_editor.json_input.clone()
                            {
                                json_input
                                    .update(cx, |state, cx| state.set_value(pretty, window, cx));
                            }
                            self.settings_form.theme_editor.syncing = false;
                            self.settings_form.theme_editor.error = None;
                            self.settings_form.theme_editor.mode = ThemeEditorMode::Json;
                        }
                        Err(err) => {
                            self.settings_form.theme_editor.error = Some(err);
                        }
                    }
                }
            }
            ThemeEditorMode::Visual => match self.parse_theme_editor_json_into_draft(cx) {
                Ok(parsed) => {
                    self.settings_form.theme_editor.draft = Some(parsed);
                    self.settings_form.theme_editor.error = None;
                    self.settings_form.theme_editor.mode = ThemeEditorMode::Visual;
                    self.sync_theme_editor_widgets_from_draft(true, false, window, cx);
                }
                Err(err) => {
                    self.settings_form.theme_editor.error = Some(err);
                }
            },
        }
        cx.notify();
    }

    fn on_theme_editor_name_changed(
        &mut self,
        next_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.theme_editor.mode == ThemeEditorMode::Json {
            match self.parse_theme_editor_json_into_draft(cx) {
                Ok(parsed) => {
                    self.settings_form.theme_editor.draft = Some(parsed);
                }
                Err(err) => {
                    self.settings_form.theme_editor.error = Some(err);
                    cx.notify();
                    return;
                }
            }
        }
        if let Some(draft) = self.settings_form.theme_editor.draft.as_mut() {
            draft.name = next_name.into();
            self.settings_form.theme_editor.dirty = true;
            self.settings_form.theme_editor.error = None;
            if self.settings_form.theme_editor.mode == ThemeEditorMode::Json
                && let Ok(pretty) = theme_config_to_pretty_json(draft)
                && let Some(json_input) = self.settings_form.theme_editor.json_input.clone()
            {
                self.settings_form.theme_editor.syncing = true;
                json_input.update(cx, |state, cx| state.set_value(pretty, window, cx));
                self.settings_form.theme_editor.syncing = false;
            }
            cx.notify();
        }
    }

    pub(crate) fn set_theme_editor_is_dark(
        &mut self,
        is_dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.theme_editor.mode == ThemeEditorMode::Json {
            match self.parse_theme_editor_json_into_draft(cx) {
                Ok(parsed) => {
                    self.settings_form.theme_editor.draft = Some(parsed);
                }
                Err(err) => {
                    self.settings_form.theme_editor.error = Some(err);
                    cx.notify();
                    return;
                }
            }
        }
        if let Some(draft) = self.settings_form.theme_editor.draft.as_mut() {
            let next_mode = if is_dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            if draft.mode == next_mode {
                return;
            }
            draft.mode = next_mode;
            self.settings_form.theme_editor.dirty = true;
            self.settings_form.theme_editor.error = None;
            if let Ok(pretty) = theme_config_to_pretty_json(draft)
                && let Some(json_input) = self.settings_form.theme_editor.json_input.clone()
            {
                self.settings_form.theme_editor.syncing = true;
                json_input.update(cx, |state, cx| state.set_value(pretty, window, cx));
                self.settings_form.theme_editor.syncing = false;
            }
            cx.notify();
        }
    }

    pub(crate) fn set_theme_editor_color_field(
        &mut self,
        key: &'static str,
        color: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(spec) = find_color_field(key) else {
            return;
        };
        let hex = hsla_to_hex(color);
        if let Some(draft) = self.settings_form.theme_editor.draft.as_mut() {
            (spec.set)(&mut draft.colors, Some(hex.into()));
            self.settings_form.theme_editor.dirty = true;
            self.settings_form.theme_editor.error = None;
            if let Ok(pretty) = theme_config_to_pretty_json(draft)
                && let Some(json_input) = self.settings_form.theme_editor.json_input.clone()
            {
                self.settings_form.theme_editor.syncing = true;
                json_input.update(cx, |state, cx| state.set_value(pretty, window, cx));
                self.settings_form.theme_editor.syncing = false;
            }
            cx.notify();
        }
    }

    pub(crate) fn clear_theme_editor_color_field(
        &mut self,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(spec) = find_color_field(key) else {
            return;
        };
        if let Some(draft) = self.settings_form.theme_editor.draft.as_mut() {
            (spec.set)(&mut draft.colors, None);
            self.settings_form.theme_editor.dirty = true;
            self.settings_form.theme_editor.error = None;
            self.settings_form.theme_editor.syncing = true;
            if let Some(picker) = self
                .settings_form
                .theme_editor
                .color_pickers
                .get(key)
                .cloned()
            {
                picker.update(cx, |state, cx| state.clear_value(window, cx));
            }
            if let Ok(pretty) = theme_config_to_pretty_json(draft)
                && let Some(json_input) = self.settings_form.theme_editor.json_input.clone()
            {
                json_input.update(cx, |state, cx| state.set_value(pretty, window, cx));
            }
            self.settings_form.theme_editor.syncing = false;
            cx.notify();
        }
    }

    pub(crate) fn reset_theme_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(original) = self.settings_form.theme_editor.original_draft.clone() else {
            return;
        };
        self.settings_form.theme_editor.draft = Some(original);
        self.settings_form.theme_editor.dirty = false;
        self.settings_form.theme_editor.error = None;
        self.sync_theme_editor_widgets_from_draft(true, true, window, cx);
        cx.notify();
    }

    pub(crate) fn save_theme_editor(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let themes = if self.settings_form.theme_editor.mode == ThemeEditorMode::Json {
            let Some(json_input) = self.settings_form.theme_editor.json_input.as_ref() else {
                return;
            };
            let raw = json_input.read(cx).value().to_string();
            if raw.trim().is_empty() {
                self.settings_form.theme_editor.error =
                    Some(t!("settings.theme_editor.error_empty_json").to_string());
                cx.notify();
                return;
            }
            let fallback_name = self
                .settings_form
                .theme_editor
                .name_input
                .as_ref()
                .map(|i| i.read(cx).value().trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Custom Theme".to_owned());
            match parse_any_color_theme_json(&raw, &fallback_name) {
                Ok(parsed) => parsed,
                Err(err) => {
                    githunk_logger::app_log::warn(
                        "settings",
                        "save-custom-theme",
                        format!("error={err}"),
                    );
                    self.settings_form.theme_editor.error = Some(err);
                    cx.notify();
                    return;
                }
            }
        } else {
            let Some(mut draft) = self.settings_form.theme_editor.draft.clone() else {
                return;
            };
            let trimmed_name = draft.name.trim().to_owned();
            if trimmed_name.is_empty() {
                self.settings_form.theme_editor.error =
                    Some(t!("settings.theme_editor.error_empty_name").to_string());
                cx.notify();
                return;
            }
            draft.name = trimmed_name.into();
            vec![draft]
        };

        let original_name = self
            .settings_form
            .theme_editor
            .editing_original_name
            .clone();

        for theme in &themes {
            let target_name = theme.name.trim();
            if target_name.is_empty() {
                self.settings_form.theme_editor.error =
                    Some(t!("settings.theme_editor.error_empty_name").to_string());
                cx.notify();
                return;
            }
            let is_same_as_original = original_name
                .as_deref()
                .is_some_and(|orig| orig == target_name);
            if !is_same_as_original && ThemeService::resolve_color_theme(target_name, cx).is_some()
            {
                self.settings_form.theme_editor.error = Some(
                    t!(
                        "settings.theme_editor.error_name_conflict",
                        name = target_name
                    )
                    .to_string(),
                );
                cx.notify();
                return;
            }
        }

        match ThemeService::save_user_color_themes(themes, true, cx) {
            Ok(names) => {
                if let Some(first) = names.first().cloned() {
                    if let Some(old_name) = original_name
                        && old_name != first
                    {
                        ThemeService::delete_user_color_theme(&old_name, cx);
                    }
                    githunk_logger::app_log::info(
                        "settings",
                        "save-custom-theme",
                        format!("theme={first}"),
                    );
                    self.settings_form.theme_editor.close();
                    self.set_theme(ThemePreference::named(first.as_str()), cx);
                } else {
                    self.settings_form.theme_editor.close();
                    cx.notify();
                }
            }
            Err(err) => {
                githunk_logger::app_log::error(
                    "settings",
                    "save-custom-theme",
                    format!("error={err}"),
                );
                self.settings_form.theme_editor.error = Some(err);
                cx.notify();
            }
        }
    }

    pub(crate) fn delete_user_color_theme(
        &mut self,
        name: String,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ThemeService::delete_user_color_theme(&name, cx) {
            if self.settings_form.settings.theme == ThemePreference::named(name.as_str()) {
                self.set_theme(ThemePreference::System, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn delete_user_icon_theme(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ThemeService::delete_user_icon_theme(&id, cx) {
            if self.settings_form.settings.file_icon_theme.as_deref() == Some(id.as_str()) {
                self.settings_form.settings.file_icon_theme =
                    Some(BUILTIN_FILE_ICON_THEME_ID.to_owned());
                self.save_settings();
            }
            window.refresh();
            cx.notify();
        }
    }

    pub(crate) fn scan_local_external_themes(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.external_themes_scanning {
            return;
        }
        self.settings_form.external_themes_scanning = true;
        self.settings_form.external_theme_error = None;
        cx.notify();

        let started = web_time::Instant::now();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let found = bg.spawn(async move { scan_local_editor_themes() }).await;
            let count = found.len();
            let summary = found
                .iter()
                .map(|item| format!("{}:{}", item.app_label, item.display_name))
                .collect::<Vec<_>>()
                .join(", ");
            githunk_logger::app_log::timed(
                "settings",
                "scan-external-themes",
                format!("found={count} [{summary}]"),
                started,
            );
            let _ = this.update(cx, |this, cx| {
                this.settings_form.external_themes_scanning = false;
                this.settings_form.discovered_external_themes = found;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn import_discovered_external_theme(
        &mut self,
        item: DiscoveredExternalTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_form.external_theme_error = None;
        cx.notify();
        let started = web_time::Instant::now();
        let bg = cx.background_executor().clone();
        match item.kind {
            ExternalThemeKind::ColorTheme => {
                cx.spawn(async move |this, cx| {
                    let json_path = item.json_path.clone();
                    let app_label = item.app_label.clone();
                    let display_name = item.display_name.clone();
                    let imported = bg
                        .spawn(async move {
                            import_color_themes_from_file(&json_path).map(|mut themes| {
                                for cfg in &mut themes {
                                    cfg.name = with_app_label(cfg.name.as_ref(), &app_label).into();
                                }
                                themes
                            })
                        })
                        .await;
                    match imported {
                        Ok(themes) => {
                            let _ = this.update(cx, |this, cx| {
                                match ThemeService::save_user_color_themes(themes, true, cx) {
                                    Ok(names) => {
                                        this.settings_form.external_theme_error = None;
                                        if let Some(first) = names.first().cloned() {
                                            githunk_logger::app_log::timed(
                                                "settings",
                                                "import-color-theme",
                                                format!(
                                                    "app={} theme={} count={} path={}",
                                                    item.app_label,
                                                    first,
                                                    names.len(),
                                                    item.json_path.display()
                                                ),
                                                started,
                                            );
                                            this.set_theme(
                                                ThemePreference::named(first.as_str()),
                                                cx,
                                            );
                                        }
                                    }
                                    Err(err) => {
                                        githunk_logger::app_log::error(
                                            "settings",
                                            "import-color-theme",
                                            format!(
                                                "app={} name={} path={} save_failed={err}",
                                                item.app_label,
                                                display_name,
                                                item.json_path.display()
                                            ),
                                        );
                                        this.settings_form.external_theme_error = Some(err);
                                    }
                                }
                                cx.notify();
                            });
                        }
                        Err(err) => {
                            githunk_logger::app_log::error(
                                "settings",
                                "import-color-theme",
                                format!(
                                    "app={} name={} path={} error={err}",
                                    item.app_label,
                                    display_name,
                                    item.json_path.display()
                                ),
                            );
                            let _ = this.update(cx, |this, cx| {
                                this.settings_form.external_theme_error = Some(err);
                                cx.notify();
                            });
                        }
                    }
                })
                .detach();
            }
            ExternalThemeKind::IconTheme => {
                cx.spawn_in(window, async move |this, cx| {
                    let json_path = item.json_path.clone();
                    let root_dir = item.root_dir.clone();
                    let labeled_name = with_app_label(&item.display_name, &item.app_label);
                    let display_name = item.display_name.clone();
                    let imported = bg
                        .spawn(async move {
                            import_icon_theme_from_file(
                                &json_path,
                                Some(&root_dir),
                                Some(&labeled_name),
                            )
                        })
                        .await;
                    match imported {
                        Ok(pack) => {
                            let display = pack.name.clone();
                            let _ = this.update_in(cx, |this, window, cx| {
                                match ThemeService::save_user_icon_theme(&pack, true, true, cx) {
                                    Ok(id) => {
                                        this.settings_form.external_theme_error = None;
                                        githunk_logger::app_log::timed(
                                            "settings",
                                            "import-icon-theme",
                                            format!(
                                                "app={} theme={} id={} path={}",
                                                item.app_label,
                                                display,
                                                id,
                                                item.json_path.display()
                                            ),
                                            started,
                                        );
                                        this.settings_form.settings.file_icon_theme = Some(id);
                                        this.save_settings();
                                        window.refresh();
                                    }
                                    Err(err) => {
                                        githunk_logger::app_log::error(
                                            "settings",
                                            "import-icon-theme",
                                            format!(
                                                "app={} name={} path={} register_failed={err}",
                                                item.app_label,
                                                display_name,
                                                item.json_path.display()
                                            ),
                                        );
                                        this.settings_form.external_theme_error = Some(err);
                                    }
                                }
                                cx.notify();
                            });
                        }
                        Err(err) => {
                            githunk_logger::app_log::error(
                                "settings",
                                "import-icon-theme",
                                format!(
                                    "app={} name={} path={} error={err}",
                                    item.app_label,
                                    display_name,
                                    item.json_path.display()
                                ),
                            );
                            let _ = this.update(cx, |this, cx| {
                                this.settings_form.external_theme_error = Some(err);
                                cx.notify();
                            });
                        }
                    }
                })
                .detach();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::with_app_label;

    #[test]
    fn with_app_label_appends_editor_name_without_duplicating() {
        assert_eq!(
            with_app_label("Dark Modern", "VS Code"),
            "Dark Modern (VS Code)"
        );
        assert_eq!(
            with_app_label("Material Icon Theme", "Cursor"),
            "Material Icon Theme (Cursor)"
        );
        assert_eq!(with_app_label("One Dark (Zed)", "Zed"), "One Dark (Zed)");
        assert_eq!(with_app_label("Custom", ""), "Custom");
    }
}
