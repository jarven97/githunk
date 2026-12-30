mod general_page;
mod keymap_plugins;
mod plugin_sections;
mod repo_page;
#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
pub mod theme_editor;
pub mod theme_editor_fields;
mod themes_page;

pub use theme_editor::{
    ClearThemeColorFieldCallback, SetThemeEditorDarkCallback, SetThemeEditorModeCallback,
    ThemeEditorCallbacks, ThemeEditorViewProps,
};
pub use theme_editor_fields::ThemeEditorMode;
pub use themes_page::{
    DeleteUserThemeCallback, EditUserThemeCallback, ImportDiscoveredThemeCallback,
    SetIconThemeCallback, ThemeStudioCallbacks, ThemeStudioProps,
};

use std::collections::HashMap;
use std::rc::Rc;

use crate::settings::{LanguagePreference, SidebarPlacement, TabBarPlacement, ThemePreference};
use crate::ui::layout_popover::{LayoutControlCallbacks, LayoutControlProps};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::setting::SettingsState;
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ElementId, Entity, FontWeight, Window, div, rems};

#[derive(Clone)]
pub struct BranchGroupingRuleRowProps {
    pub id: String,
    pub pattern: Entity<InputState>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub enum CliInstallStatusView {
    Installed { target: String },
    NotInstalled { target: String },
    Conflict { target: String, existing: String },
}

pub struct StartupSettingsProps<'a> {
    pub launch_at_login: bool,
    pub silent_start: bool,
    pub global_hotkey: Option<&'a str>,
    pub global_hotkey_error: Option<&'a str>,
    pub record_action_id: &'static str,
}

pub struct CliSettingsProps {
    pub status: Option<CliInstallStatusView>,
    pub busy: bool,
    pub feedback: Option<(bool, String)>,
}

pub struct LogSettingsProps {
    pub retention_days: Option<u32>,
    pub files: usize,
    pub total_bytes: u64,
    pub has_log_directory: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginManagerStatus {
    Active,
    Lazy,
    Disabled,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct PluginManagerItemProps {
    pub id: &'static str,
    pub name: String,
    pub version: &'static str,
    pub toggleable: bool,
    pub enabled: bool,
    pub status: PluginManagerStatus,
}

pub struct SettingsProps<'a> {
    pub settings_state: &'a Entity<SettingsState>,
    pub current_theme: ThemePreference,
    pub code_font_family: String,
    pub code_font_family_combobox: Option<Entity<crate::fonts::CodeFontComboboxState>>,
    pub code_diff_font_size: f32,
    pub code_diff_font_size_input: Option<Entity<InputState>>,
    pub highlight_commit_chain: bool,
    pub inline_blame_enabled: bool,
    pub graph_show_author_avatars: bool,
    pub layout: LayoutControlProps,
    pub startup: Option<StartupSettingsProps<'a>>,
    pub current_language: LanguagePreference,
    pub branch_grouping_rules: Option<Vec<BranchGroupingRuleRowProps>>,
    pub auto_refresh_interval_secs: Option<u32>,
    pub logs: Option<LogSettingsProps>,
    pub cli: Option<CliSettingsProps>,
    pub keymap: &'a crate::keymap::KeymapStore,
    pub recording_keymap_action: Option<&'a str>,
    pub plugin_shortcuts: &'a [githunk_plugin_api::PluginShortcutSpec],
    pub plugin_settings_sections: &'a [githunk_plugin_api::SettingsSectionSpec],
    pub plugin_settings_page_headers: HashMap<String, Vec<PluginSettingsPageHeaderRenderer>>,
    pub plugin_settings_values: &'a std::collections::BTreeMap<String, serde_json::Value>,
    pub plugin_text_inputs: &'a HashMap<(String, String), Entity<InputState>>,
    pub plugin_textarea_inputs:
        &'a HashMap<(String, String), Entity<gpui_kit::component::input::TextareaState>>,
    pub plugins: Vec<PluginManagerItemProps>,
    pub theme_studio: ThemeStudioProps,
}

pub type PluginSettingsPageHeaderRenderer =
    Rc<dyn Fn(&mut Window, &mut App) -> Option<gpui_kit::AnyElement>>;
pub type SetThemeCallback = Rc<dyn Fn(ThemePreference, &mut Window, &mut App)>;
pub type SetCodeFontFamilyCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type SetCodeDiffFontSizeCallback = Rc<dyn Fn(f32, &mut Window, &mut App)>;
pub type SetLanguageCallback = Rc<dyn Fn(LanguagePreference, &mut Window, &mut App)>;
pub type SetBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub type SetOptionalU32Callback = Rc<dyn Fn(Option<u32>, &mut App)>;
pub type AppActionCallback = Rc<dyn Fn(&mut App)>;
pub type WindowActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type RemoveItemCallback = Rc<dyn Fn(String, &mut App)>;
pub type StartRecordKeymapCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type SetPluginSettingCallback = Rc<dyn Fn(String, String, serde_json::Value, &mut App)>;
pub type SetPluginEnabledCallback = Rc<dyn Fn(String, bool, &mut App)>;

pub struct StartupSettingsCallbacks {
    pub on_set_launch_at_login: SetBoolCallback,
    pub on_set_silent_start: SetBoolCallback,
    pub on_clear_global_hotkey: AppActionCallback,
}

pub struct CliSettingsCallbacks {
    pub on_install: AppActionCallback,
    pub on_uninstall: AppActionCallback,
}

pub struct LogSettingsCallbacks {
    pub on_set_retention_days: SetOptionalU32Callback,
    pub on_clear_disk_logs: AppActionCallback,
    pub on_open_log_directory: AppActionCallback,
}

pub struct BranchGroupingCallbacks {
    pub on_add_rule: WindowActionCallback,
    pub on_remove_rule: RemoveItemCallback,
}

pub struct SettingsCallbacks {
    pub on_set_theme: SetThemeCallback,
    pub on_set_code_font_family: SetCodeFontFamilyCallback,
    pub on_set_code_diff_font_size: SetCodeDiffFontSizeCallback,
    pub on_set_highlight_commit_chain: SetBoolCallback,
    pub on_set_inline_blame_enabled: SetBoolCallback,
    pub on_set_graph_show_author_avatars: SetBoolCallback,
    pub layout: LayoutControlCallbacks,
    pub startup: Option<StartupSettingsCallbacks>,
    pub on_set_language: SetLanguageCallback,
    pub branch_grouping: Option<BranchGroupingCallbacks>,
    pub on_set_auto_refresh_interval: SetOptionalU32Callback,
    pub logs: Option<LogSettingsCallbacks>,
    pub cli: Option<CliSettingsCallbacks>,
    pub on_start_record_keymap: StartRecordKeymapCallback,
    pub on_cancel_record_keymap: AppActionCallback,
    pub on_unbind_keymap: RemoveItemCallback,
    pub on_reset_keymap_action: RemoveItemCallback,
    pub on_reset_all_keymaps: AppActionCallback,
    pub on_set_plugin_setting: Option<SetPluginSettingCallback>,
    pub on_set_plugin_enabled: Option<SetPluginEnabledCallback>,
    pub on_reset_defaults: WindowActionCallback,
    pub theme_studio: ThemeStudioCallbacks,
}

fn branch_grouping_rule_row(
    row: &BranchGroupingRuleRowProps,
    position: usize,
    danger: gpui_kit::Hsla,
    on_remove: RemoveItemCallback,
) -> impl IntoElement {
    let id = row.id.clone();
    let input_id = ElementId::Name(format!("branch-grouping-rule-{id}").into());
    let remove_id = ElementId::Name(format!("branch-grouping-remove-{id}").into());
    let error_id = ElementId::Name(format!("branch-grouping-error-{id}").into());
    let label = crate::t!(
        "settings.branch_grouping.rule_label",
        position = position + 1
    )
    .to_string();
    let remove_rule_id = id.clone();
    let input = Input::new(&row.pattern)
        .id(input_id)
        .aria_label(label.clone())
        .flex_1()
        .min_w_0()
        .when(row.error.is_some(), |input| input.border_color(danger));

    v_flex()
        .id(ElementId::Name(
            format!("branch-grouping-rule-row-{id}").into(),
        ))
        .gap_2()
        .child(div().text_xs().child(label))
        .child(
            h_flex().gap_2().items_center().child(input).child(
                Button::new(remove_id)
                    .ghost()
                    .label(crate::t!("settings.branch_grouping.remove_rule").to_string())
                    .on_click(move |_, _, cx| on_remove(remove_rule_id.clone(), cx)),
            ),
        )
        .when_some(row.error.clone(), |content, error| {
            content.child(
                div()
                    .id(error_id)
                    .role(gpui_kit::Role::Alert)
                    .aria_label(error.clone())
                    .text_color(danger)
                    .child(
                        crate::t!("settings.branch_grouping.invalid_regex", error = error)
                            .to_string(),
                    ),
            )
        })
}

fn setting_row(
    id: impl Into<ElementId>,
    label: String,
    hint: Option<String>,
    control: impl IntoElement,
    colors: &gpui_kit::component::ThemeColor,
) -> gpui_kit::AnyElement {
    h_flex()
        .id(id)
        .w_full()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(label),
                )
                .when_some(hint, |col, hint| {
                    col.child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(hint),
                    )
                }),
        )
        .child(div().flex_shrink_0().child(control))
        .into_any_element()
}

pub fn render(
    mut props: SettingsProps<'_>,
    mut callbacks: SettingsCallbacks,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let colors = cx.theme().colors;
    let current_language = props.current_language;
    let sidebar_width = rems(14.).to_pixels(window.rem_size());

    let (general_page, repository_page) =
        general_page::build_general_and_repo_pages(&mut props, &mut callbacks, current_language);
    let themes_page = themes_page::build_themes_page(&props, &callbacks);
    let settings_widget = keymap_plugins::build_keymap_and_plugin_pages(
        props,
        callbacks,
        sidebar_width,
        general_page,
        themes_page,
        repository_page,
    );

    div()
        .id("settings-page")
        .debug_selector(|| "settings-page".into())
        .flex_1()
        .size_full()
        .min_h_0()
        .overflow_hidden()
        .bg(colors.background)
        .text_color(colors.foreground)
        .child(settings_widget)
}
