mod general_page;
mod keymap_plugins;
mod pet_activity;
mod plugin_sections;
mod repo_page;
#[cfg(all(test, not(target_family = "wasm")))]
mod tests;

use std::collections::HashMap;
use std::rc::Rc;

use crate::settings::{
    ActivityBranchScopePreference, ActivityDateBasisPreference, ActivitySettings,
    ActivityWeekStartPreference, LanguagePreference, PetActivityScope, PetHabitatMode, PetSettings,
    PetSpecies, PetWanderZone, ThemePreference,
};
use githunk_pet::PetGrowthSnapshot;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::setting::SettingsState;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ElementId, Entity, FontWeight, Window, div, rems};

#[derive(Clone)]
pub struct BranchGroupingRuleRowProps {
    pub id: String,
    pub pattern: Entity<InputState>,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct AuthorAliasGroupRowProps {
    pub id: String,
    pub display_name: Entity<InputState>,
    pub emails: Entity<InputState>,
    pub parsed_emails: Vec<String>,
    pub conflicts: Vec<String>,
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

pub struct ActivityCacheSettingsProps {
    pub files: usize,
    pub commits: usize,
    pub total_bytes: u64,
}

pub struct SettingsProps<'a> {
    pub settings_state: &'a Entity<SettingsState>,
    pub current_theme: ThemePreference,
    pub code_diff_font_size: f32,
    pub highlight_commit_chain: bool,
    pub startup: Option<StartupSettingsProps<'a>>,
    pub pet_settings: &'a PetSettings,
    pub pet_growth: &'a PetGrowthSnapshot,
    pub pet_nickname_input: Option<Entity<InputState>>,
    pub pet_preview_stage: Option<Entity<githunk_pet::PetPreviewStageView>>,
    pub current_language: LanguagePreference,
    pub branch_grouping_rules: Option<Vec<BranchGroupingRuleRowProps>>,
    pub activity_settings: &'a ActivitySettings,
    pub author_alias_groups: Option<Vec<AuthorAliasGroupRowProps>>,
    pub activity_cache: Option<ActivityCacheSettingsProps>,
    pub auto_refresh_interval_secs: Option<u32>,
    pub logs: Option<LogSettingsProps>,
    pub cli: Option<CliSettingsProps>,
    pub keymap: &'a crate::keymap::KeymapStore,
    pub recording_keymap_action: Option<&'a str>,
    pub plugin_shortcuts: &'a [githunk_plugin_api::PluginShortcutSpec],
    pub plugin_settings_sections: &'a [githunk_plugin_api::SettingsSectionSpec],
    pub plugin_settings_values: &'a std::collections::BTreeMap<String, serde_json::Value>,
    pub plugin_text_inputs: &'a HashMap<(String, String), Entity<InputState>>,
    pub plugin_textarea_inputs:
        &'a HashMap<(String, String), Entity<gpui_kit::component::input::TextareaState>>,
}

pub type SetThemeCallback = Rc<dyn Fn(ThemePreference, &mut Window, &mut App)>;
pub type SetCodeDiffFontSizeCallback = Rc<dyn Fn(f32, &mut Window, &mut App)>;
pub type SetPetSpeciesCallback = Rc<dyn Fn(PetSpecies, &mut App)>;
pub type SetPetHabitatCallback = Rc<dyn Fn(PetHabitatMode, &mut App)>;
pub type SetPetWanderZoneCallback = Rc<dyn Fn(PetWanderZone, &mut App)>;
pub type SetPetActivityScopeCallback = Rc<dyn Fn(PetActivityScope, &mut App)>;
pub type SetLanguageCallback = Rc<dyn Fn(LanguagePreference, &mut Window, &mut App)>;
pub type SetActivityBranchScopeCallback = Rc<dyn Fn(ActivityBranchScopePreference, &mut App)>;
pub type SetBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub type SetActivityWeekStartCallback = Rc<dyn Fn(ActivityWeekStartPreference, &mut App)>;
pub type SetActivityDateBasisCallback = Rc<dyn Fn(ActivityDateBasisPreference, &mut App)>;
pub type SetActivityThresholdCallback = Rc<dyn Fn(u64, &mut App)>;
pub type SetOptionalU32Callback = Rc<dyn Fn(Option<u32>, &mut App)>;
pub type AppActionCallback = Rc<dyn Fn(&mut App)>;
pub type WindowActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type RemoveItemCallback = Rc<dyn Fn(String, &mut App)>;
pub type StartRecordKeymapCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type SetPluginSettingCallback = Rc<dyn Fn(String, String, serde_json::Value, &mut App)>;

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

pub struct AuthorAliasesCallbacks {
    pub on_add_group: WindowActionCallback,
    pub on_remove_group: RemoveItemCallback,
}

pub struct SettingsCallbacks {
    pub on_set_theme: SetThemeCallback,
    pub on_set_code_diff_font_size: SetCodeDiffFontSizeCallback,
    pub on_set_highlight_commit_chain: SetBoolCallback,
    pub startup: Option<StartupSettingsCallbacks>,
    pub on_set_pet_species: SetPetSpeciesCallback,
    pub on_set_pet_habitat: SetPetHabitatCallback,
    pub on_set_pet_allow_wander: SetBoolCallback,
    pub on_set_pet_wander_zone: SetPetWanderZoneCallback,
    pub on_set_pet_activity_scope: SetPetActivityScopeCallback,
    pub on_set_pet_weekend_freeze: SetBoolCallback,
    pub on_set_pet_typing_accompaniment: SetBoolCallback,
    pub on_set_pet_workspace_awareness: SetBoolCallback,
    pub on_set_pet_daily_routine: SetBoolCallback,
    pub on_set_pet_quiet_mode: SetBoolCallback,
    pub on_set_language: SetLanguageCallback,
    pub branch_grouping: Option<BranchGroupingCallbacks>,
    pub on_set_activity_branch_scope: SetActivityBranchScopeCallback,
    pub on_set_activity_include_merges: SetBoolCallback,
    pub on_set_activity_use_mailmap: SetBoolCallback,
    pub on_set_activity_week_start: SetActivityWeekStartCallback,
    pub on_set_activity_date_basis: SetActivityDateBasisCallback,
    pub on_set_activity_threshold: SetActivityThresholdCallback,
    pub author_aliases: Option<AuthorAliasesCallbacks>,
    pub on_clear_activity_cache: Option<AppActionCallback>,
    pub on_set_auto_refresh_interval: SetOptionalU32Callback,
    pub logs: Option<LogSettingsCallbacks>,
    pub cli: Option<CliSettingsCallbacks>,
    pub on_start_record_keymap: StartRecordKeymapCallback,
    pub on_cancel_record_keymap: AppActionCallback,
    pub on_unbind_keymap: RemoveItemCallback,
    pub on_reset_keymap_action: RemoveItemCallback,
    pub on_reset_all_keymaps: AppActionCallback,
    pub on_set_plugin_setting: Option<SetPluginSettingCallback>,
    pub on_reset_defaults: WindowActionCallback,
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

fn author_alias_group_row(
    row: &AuthorAliasGroupRowProps,
    colors: gpui_kit::component::ThemeColor,
    on_remove: RemoveItemCallback,
) -> impl IntoElement {
    let id = row.id.clone();
    let remove_id = id.clone();
    let name_input_id = ElementId::Name(format!("settings-alias-name-{id}").into());
    let emails_input_id = ElementId::Name(format!("settings-alias-emails-{id}").into());

    v_flex()
        .id(ElementId::Name(format!("settings-alias-row-{id}").into()))
        .gap_2()
        .p_3()
        .rounded_md()
        .bg(colors.sidebar)
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .child(crate::t!("settings.activity.alias_name_label").to_string()),
                )
                .child(
                    Button::new(ElementId::Name(
                        format!("settings-alias-remove-{id}").into(),
                    ))
                    .ghost()
                    .small()
                    .label(crate::t!("common.remove").to_string())
                    .on_click(move |_, _, cx| on_remove(remove_id.clone(), cx)),
                ),
        )
        .child(
            Input::new(&row.display_name)
                .id(name_input_id)
                .aria_label(crate::t!("settings.activity.alias_name_label").to_string())
                .w_full(),
        )
        .child(
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .child(crate::t!("settings.activity.alias_emails_label").to_string()),
                )
                .child(
                    Input::new(&row.emails)
                        .id(emails_input_id)
                        .aria_label(crate::t!("settings.activity.alias_emails_label").to_string())
                        .w_full(),
                ),
        )
        .when(!row.parsed_emails.is_empty(), |col| {
            col.child(
                div().flex().flex_wrap().gap_1p5().children(
                    row.parsed_emails
                        .iter()
                        .cloned()
                        .map(|email| Tag::secondary().small().child(email)),
                ),
            )
        })
        .when(!row.conflicts.is_empty(), |col| {
            col.child(
                div()
                    .id(ElementId::Name(
                        format!("settings-alias-conflict-{id}").into(),
                    ))
                    .role(gpui_kit::Role::Alert)
                    .text_xs()
                    .text_color(colors.danger)
                    .child(row.conflicts.join(" · ")),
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
    let current_theme = props.current_theme;
    let pet_settings = props.pet_settings.clone();
    let pet_growth = props.pet_growth.clone();
    let pet_nickname_input = props.pet_nickname_input.clone();
    let pet_preview_stage = props.pet_preview_stage.clone();
    let current_language = props.current_language;
    let sidebar_width = rems(14.).to_pixels(window.rem_size());

    let (general_page, repository_page) = general_page::build_general_and_repo_pages(
        &mut props,
        &mut callbacks,
        current_theme,
        current_language,
    );
    let (pet_page, activity_page) = pet_activity::build_pet_and_activity_pages(
        &mut props,
        &mut callbacks,
        pet_settings,
        pet_growth,
        pet_nickname_input,
        pet_preview_stage,
    );
    let settings_widget = keymap_plugins::build_keymap_and_plugin_pages(
        props,
        callbacks,
        sidebar_width,
        general_page,
        repository_page,
        pet_page,
        activity_page,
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
