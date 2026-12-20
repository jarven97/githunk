use std::rc::Rc;

use crate::settings::{
    ActivityBranchScopePreference, ActivityDateBasisPreference, ActivitySettings,
    ActivityWeekStartPreference, LanguagePreference, PetActivityScope, PetHabitatMode, PetSettings,
    PetSpecies, PetWanderZone, ThemePreference,
};
use githunk_activity::format_bytes_human;
use githunk_pet::{PetFacing, PetGrowthSnapshot, PetMotion, PetSpriteParams};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::group_box::GroupBoxVariant;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::setting::{
    SettingGroup, SettingItem, SettingPage, Settings, SettingsState,
};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ElementId, Entity, FontWeight, Window, div, px, rems};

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
    pub plugin_settings_sections: &'a [githunk_plugin_api::SettingsSectionSpec],
    pub plugin_settings_values: &'a std::collections::BTreeMap<String, serde_json::Value>,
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
    pub on_set_pet_reduced_motion: SetBoolCallback,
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
    props: SettingsProps<'_>,
    callbacks: SettingsCallbacks,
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

    // ── Page 0: General ──
    let appearance_group = {
        let on_set_theme = callbacks.on_set_theme.clone();
        SettingGroup::new()
            .title(crate::t!("settings.appearance").to_string())
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = cx.theme().colors;
                    let theme_button = |id: &'static str,
                                        label: String,
                                        preference: ThemePreference,
                                        selected: bool| {
                        let cb = on_set_theme.clone();
                        Button::new(id)
                            .label(label)
                            .when(selected, |button| button.secondary())
                            .when(!selected, |button| button.ghost())
                            .selected(selected)
                            .toggled(selected)
                            .on_click(move |_, window, cx| cb(preference, window, cx))
                    };
                    v_flex()
                        .id("settings-appearance")
                        .gap_3()
                        .child(h_flex().id("settings-theme-options").gap_2().children([
                            theme_button(
                                "settings-theme-system",
                                crate::t!("settings.theme.system").to_string(),
                                ThemePreference::System,
                                current_theme == ThemePreference::System,
                            ),
                            theme_button(
                                "settings-theme-light",
                                crate::t!("settings.theme.light").to_string(),
                                ThemePreference::Light,
                                current_theme == ThemePreference::Light,
                            ),
                            theme_button(
                                "settings-theme-dark",
                                crate::t!("settings.theme.dark").to_string(),
                                ThemePreference::Dark,
                                current_theme == ThemePreference::Dark,
                            ),
                        ]))
                        .child(
                            div()
                                .id("settings-theme-presets")
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .children(crate::themes::BUILTIN_THEMES.iter().map(|spec| {
                                    let selected = current_theme == spec.preference;
                                    let cb = on_set_theme.clone();
                                    let preference = spec.preference;
                                    let bg =
                                        gpui_kit::component::Colorize::parse_hex(spec.background)
                                            .unwrap_or(colors.background);
                                    let accent =
                                        gpui_kit::component::Colorize::parse_hex(spec.primary)
                                            .unwrap_or(colors.primary);
                                    let id = format!("settings-theme-{}", preference.as_str());
                                    Button::new(id)
                                        .when(selected, |button| button.primary())
                                        .when(!selected, |button| button.ghost())
                                        .selected(selected)
                                        .toggled(selected)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .child(
                                                    div()
                                                        .w_3()
                                                        .h_3()
                                                        .rounded_full()
                                                        .bg(bg)
                                                        .border_1()
                                                        .border_color(accent),
                                                )
                                                .child(spec.name),
                                        )
                                        .on_click(move |_, window, cx| cb(preference, window, cx))
                                })),
                        )
                })
                .keywords([
                    crate::t!("settings.appearance").to_string(),
                    crate::t!("settings.theme.system").to_string(),
                    crate::t!("settings.theme.light").to_string(),
                    crate::t!("settings.theme.dark").to_string(),
                    "theme".to_owned(),
                    "appearance".to_owned(),
                    "dark".to_owned(),
                    "light".to_owned(),
                    "主题".to_owned(),
                    "外观".to_owned(),
                    "深色".to_owned(),
                    "浅色".to_owned(),
                ]),
            )
            .item({
                let current_size =
                    crate::settings::sanitize_code_diff_font_size(props.code_diff_font_size);
                let on_set_size = callbacks.on_set_code_diff_font_size.clone();
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let mono_font = cx.theme().mono_font_family.clone();
                    let is_min = current_size <= crate::settings::CODE_DIFF_FONT_SIZE_MIN + 0.001;
                    let is_max = current_size >= crate::settings::CODE_DIFF_FONT_SIZE_MAX - 0.001;
                    let is_default = crate::settings::is_default_code_diff_font_size(&current_size);
                    let on_dec = on_set_size.clone();
                    let on_inc = on_set_size.clone();
                    let on_reset = on_set_size.clone();
                    v_flex()
                        .w_full()
                        .gap_2()
                        .child(setting_row(
                            "settings-code-font-size-row",
                            crate::t!("settings.code_diff_font_size.label").to_string(),
                            Some(crate::t!("settings.code_diff_font_size.description").to_string()),
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Button::new("settings-code-font-size-out")
                                        .debug_selector(|| "settings-code-font-size-out".into())
                                        .ghost()
                                        .small()
                                        .label("-")
                                        .disabled(is_min)
                                        .on_click(move |_, window, cx| {
                                            on_dec(
                                                crate::settings::code_diff_font_size_step_out(
                                                    current_size,
                                                ),
                                                window,
                                                cx,
                                            );
                                        }),
                                )
                                .child(
                                    div()
                                        .id("settings-code-font-size-value")
                                        .debug_selector(|| "settings-code-font-size-value".into())
                                        .min_w(px(44.0))
                                        .text_center()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(format!("{}px", current_size.round() as u32)),
                                )
                                .child(
                                    Button::new("settings-code-font-size-in")
                                        .debug_selector(|| "settings-code-font-size-in".into())
                                        .ghost()
                                        .small()
                                        .label("+")
                                        .disabled(is_max)
                                        .on_click(move |_, window, cx| {
                                            on_inc(
                                                crate::settings::code_diff_font_size_step_in(
                                                    current_size,
                                                ),
                                                window,
                                                cx,
                                            );
                                        }),
                                )
                                .child(
                                    Button::new("settings-code-font-size-reset")
                                        .debug_selector(|| "settings-code-font-size-reset".into())
                                        .ghost()
                                        .small()
                                        .label(
                                            crate::t!("settings.code_diff_font_size.reset")
                                                .to_string(),
                                        )
                                        .disabled(is_default)
                                        .on_click(move |_, window, cx| {
                                            on_reset(
                                                crate::settings::CODE_DIFF_FONT_SIZE_DEFAULT,
                                                window,
                                                cx,
                                            );
                                        }),
                                ),
                            colors,
                        ))
                        .child(
                            div()
                                .w_full()
                                .px_2p5()
                                .py_1p5()
                                .rounded_md()
                                .bg(colors.secondary)
                                .border_1()
                                .border_color(colors.border)
                                .font_family(mono_font)
                                .text_size(px(current_size))
                                .text_color(colors.foreground)
                                .child("let diff = \"hello\"; // 0123456789"),
                        )
                })
                .keywords([
                    crate::t!("settings.code_diff_font_size.label").to_string(),
                    "font".to_owned(),
                    "size".to_owned(),
                    "code".to_owned(),
                    "diff".to_owned(),
                    "字号".to_owned(),
                    "字体".to_owned(),
                    "代码".to_owned(),
                ])
            })
            .item({
                let highlight_commit_chain = props.highlight_commit_chain;
                let on_set_highlight = callbacks.on_set_highlight_commit_chain.clone();
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let on_set = on_set_highlight.clone();
                    setting_row(
                        "settings-highlight-commit-chain-row",
                        crate::t!("settings.highlight_commit_chain.label").to_string(),
                        Some(crate::t!("settings.highlight_commit_chain.description").to_string()),
                        Switch::new("settings-highlight-commit-chain")
                            .checked(highlight_commit_chain)
                            .on_click(move |checked, _, cx| on_set(*checked, cx)),
                        colors,
                    )
                })
                .keywords([
                    crate::t!("settings.highlight_commit_chain.label").to_string(),
                    "graph".to_owned(),
                    "commit".to_owned(),
                    "chain".to_owned(),
                    "highlight".to_owned(),
                    "dim".to_owned(),
                    "关联".to_owned(),
                    "高亮".to_owned(),
                    "提交链".to_owned(),
                ])
            })
    };

    let language_group = {
        let on_set_language = callbacks.on_set_language.clone();
        SettingGroup::new()
            .title(crate::t!("settings.language").to_string())
            .item(
                SettingItem::render(move |_, _, _| {
                    let language_button =
                        |id: &'static str,
                         label: String,
                         preference: LanguagePreference,
                         selected: bool| {
                            let cb = on_set_language.clone();
                            Button::new(id)
                                .label(label)
                                .when(selected, |button| button.secondary())
                                .when(!selected, |button| button.ghost())
                                .selected(selected)
                                .toggled(selected)
                                .on_click(move |_, window, cx| cb(preference, window, cx))
                        };
                    h_flex().id("settings-language-options").gap_2().children([
                        language_button(
                            "settings-language-auto",
                            crate::t!("settings.language.auto").to_string(),
                            LanguagePreference::Auto,
                            current_language == LanguagePreference::Auto,
                        ),
                        language_button(
                            "settings-language-zh-cn",
                            crate::t!("settings.language.zh_cn").to_string(),
                            LanguagePreference::SimplifiedChinese,
                            current_language == LanguagePreference::SimplifiedChinese,
                        ),
                        language_button(
                            "settings-language-en",
                            crate::t!("settings.language.en").to_string(),
                            LanguagePreference::English,
                            current_language == LanguagePreference::English,
                        ),
                    ])
                })
                .keywords([
                    crate::t!("settings.language").to_string(),
                    "language".to_owned(),
                    "locale".to_owned(),
                    "english".to_owned(),
                    "chinese".to_owned(),
                    "语言".to_owned(),
                    "中文".to_owned(),
                    "英文".to_owned(),
                ]),
            )
    };

    let startup_group = props.startup.zip(callbacks.startup).map(|(st, cbs)| {
        let launch_at_login = st.launch_at_login;
        let silent_start = st.silent_start;
        let global_hotkey = st.global_hotkey.map(str::to_owned);
        let global_hotkey_error = st.global_hotkey_error.map(str::to_owned);
        let record_action_id = st.record_action_id;
        let is_recording_global_hotkey = props.recording_keymap_action == Some(record_action_id);
        let on_set_launch_at_login = cbs.on_set_launch_at_login;
        let on_set_silent_start = cbs.on_set_silent_start;
        let on_start_record_global = callbacks.on_start_record_keymap.clone();
        let on_cancel_record_global = callbacks.on_cancel_record_keymap.clone();
        let on_clear_global_hotkey = cbs.on_clear_global_hotkey;
        SettingGroup::new()
            .title(crate::t!("settings.startup.title").to_string())
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let on_launch = on_set_launch_at_login.clone();
                    let on_silent = on_set_silent_start.clone();
                    let on_start = on_start_record_global.clone();
                    let on_cancel = on_cancel_record_global.clone();
                    let on_clear = on_clear_global_hotkey.clone();
                    let has_hotkey = global_hotkey.is_some();
                    let global_hotkey_binding = global_hotkey.clone();

                    let hotkey_box = h_flex()
                        .id("settings-global-hotkey-input-box")
                        .w(px(220.0))
                        .h(px(30.0))
                        .items_center()
                        .rounded_md()
                        .border_1()
                        .border_color(if is_recording_global_hotkey {
                            colors.primary
                        } else if global_hotkey_error.is_some() {
                            colors.danger
                        } else {
                            colors.border
                        })
                        .bg(if is_recording_global_hotkey {
                            colors.primary.opacity(0.08)
                        } else {
                            colors.background
                        })
                        .when(!is_recording_global_hotkey, |el| {
                            el.hover(|s| s.border_color(colors.primary.opacity(0.6)))
                        })
                        .child(
                            h_flex()
                                .id("settings-global-hotkey-record")
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .px_2p5()
                                .items_center()
                                .cursor_pointer()
                                .on_click(move |_, window, cx| {
                                    if !is_recording_global_hotkey {
                                        on_start(record_action_id.to_owned(), window, cx);
                                    }
                                })
                                .child(if is_recording_global_hotkey {
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.primary)
                                        .child(crate::t!("settings.keymap.recording").to_string())
                                        .into_any_element()
                                } else if let Some(ref hk) = global_hotkey_binding {
                                    crate::keymap::kbd_for_binding(hk)
                                        .outline()
                                        .into_any_element()
                                } else {
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(
                                            crate::t!("settings.startup.global_hotkey.unset")
                                                .to_string(),
                                        )
                                        .into_any_element()
                                }),
                        )
                        .when(is_recording_global_hotkey || has_hotkey, |box_el| {
                            box_el.child(
                                Button::new("settings-global-hotkey-clear")
                                    .ghost()
                                    .xsmall()
                                    .compact()
                                    .mr_1()
                                    .icon(Icon::new(AssetIconName::X).size_3())
                                    .tooltip(if is_recording_global_hotkey {
                                        crate::t!("common.cancel").to_string()
                                    } else {
                                        crate::t!("settings.startup.global_hotkey.clear")
                                            .to_string()
                                    })
                                    .on_click(move |_, _, cx| {
                                        if is_recording_global_hotkey {
                                            on_cancel(cx);
                                        } else {
                                            on_clear(cx);
                                        }
                                    }),
                            )
                        });

                    v_flex()
                        .id("settings-startup")
                        .w_full()
                        .gap_3()
                        .child(setting_row(
                            "settings-launch-at-login-row",
                            crate::t!("settings.startup.launch_at_login.label").to_string(),
                            Some(
                                crate::t!("settings.startup.launch_at_login.description")
                                    .to_string(),
                            ),
                            Switch::new("settings-launch-at-login")
                                .checked(launch_at_login)
                                .on_click(move |checked, _, cx| on_launch(*checked, cx)),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-silent-start-row",
                            crate::t!("settings.startup.silent_start.label").to_string(),
                            Some(
                                crate::t!("settings.startup.silent_start.description").to_string(),
                            ),
                            Switch::new("settings-silent-start")
                                .checked(silent_start)
                                .on_click(move |checked, _, cx| on_silent(*checked, cx)),
                            colors,
                        ))
                        .child(
                            v_flex()
                                .id("settings-global-hotkey-row")
                                .w_full()
                                .gap_1()
                                .child(setting_row(
                                    "settings-global-hotkey-header",
                                    crate::t!("settings.startup.global_hotkey.label").to_string(),
                                    Some(
                                        crate::t!("settings.startup.global_hotkey.description")
                                            .to_string(),
                                    ),
                                    hotkey_box,
                                    colors,
                                ))
                                .when_some(global_hotkey_error.clone(), |col, err| {
                                    col.child(div().text_xs().text_color(colors.danger).child(err))
                                }),
                        )
                })
                .keywords([
                    crate::t!("settings.startup.global_hotkey.label").to_string(),
                    "hotkey".to_owned(),
                    "global".to_owned(),
                    "shortcut".to_owned(),
                    "全局快捷键".to_owned(),
                    "唤起".to_owned(),
                    crate::t!("settings.startup.title").to_string(),
                    crate::t!("settings.startup.launch_at_login.label").to_string(),
                    crate::t!("settings.startup.silent_start.label").to_string(),
                    "startup".to_owned(),
                    "autostart".to_owned(),
                    "login".to_owned(),
                    "silent".to_owned(),
                    "tray".to_owned(),
                    "开机".to_owned(),
                    "自启".to_owned(),
                    "静默".to_owned(),
                    "托盘".to_owned(),
                ]),
            )
    });

    let cli_group = props.cli.zip(callbacks.cli).map(|(cli_props, cbs)| {
        let status = cli_props.status;
        let cli_busy = cli_props.busy;
        let cli_feedback = cli_props.feedback;
        let on_install_cli = cbs.on_install;
        let on_uninstall_cli = cbs.on_uninstall;
        SettingGroup::new()
            .title(crate::t!("settings.cli.title").to_string())
            .description(crate::t!("settings.cli.description").to_string())
            .pb_12()
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = cx.theme().colors;
                    let on_install = on_install_cli.clone();
                    let on_uninstall = on_uninstall_cli.clone();
                    let (status_label, status_color, is_installed, can_install) = match &status {
                        Some(CliInstallStatusView::Installed { target }) => (
                            crate::t!("settings.cli.status_installed", path = target).to_string(),
                            colors.success,
                            true,
                            false,
                        ),
                        Some(CliInstallStatusView::NotInstalled { target }) => (
                            crate::t!("settings.cli.status_not_installed", path = target)
                                .to_string(),
                            colors.muted_foreground,
                            false,
                            true,
                        ),
                        Some(CliInstallStatusView::Conflict { target, existing }) => (
                            crate::t!(
                                "settings.cli.status_conflict",
                                path = target,
                                existing = existing
                            )
                            .to_string(),
                            colors.warning,
                            false,
                            false,
                        ),
                        None => (
                            crate::t!("settings.cli.status_checking").to_string(),
                            colors.muted_foreground,
                            false,
                            false,
                        ),
                    };
                    v_flex()
                        .id("settings-cli-group")
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(div().text_xs().text_color(status_color).child(status_label))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .when(!is_installed, |row| {
                                            row.child(
                                                Button::new("settings-cli-install")
                                                    .label(
                                                        crate::t!("settings.cli.install")
                                                            .to_string(),
                                                    )
                                                    .primary()
                                                    .disabled(cli_busy || !can_install)
                                                    .on_click(move |_, _, cx| on_install(cx)),
                                            )
                                        })
                                        .when(is_installed, |row| {
                                            row.child(
                                                Button::new("settings-cli-uninstall")
                                                    .label(
                                                        crate::t!("settings.cli.uninstall")
                                                            .to_string(),
                                                    )
                                                    .ghost()
                                                    .disabled(cli_busy)
                                                    .on_click(move |_, _, cx| on_uninstall(cx)),
                                            )
                                        }),
                                ),
                        )
                        .when_some(cli_feedback.clone(), |col, (is_error, message)| {
                            col.child(
                                div()
                                    .text_xs()
                                    .text_color(if is_error {
                                        colors.danger
                                    } else {
                                        colors.muted_foreground
                                    })
                                    .child(message),
                            )
                        })
                })
                .keywords([
                    crate::t!("settings.cli.title").to_string(),
                    crate::t!("settings.cli.install").to_string(),
                    crate::t!("settings.cli.uninstall").to_string(),
                    "cli".to_owned(),
                    "shell".to_owned(),
                    "path".to_owned(),
                    "githunk".to_owned(),
                    "命令行".to_owned(),
                    "终端".to_owned(),
                ]),
            )
    });

    let mut general_page = SettingPage::new(crate::t!("settings.general").to_string())
        .icon(Icon::new(AssetIconName::Settings))
        .default_open(true)
        .resettable(false)
        .group(appearance_group)
        .group(language_group);
    if let Some(group) = startup_group {
        general_page = general_page.group(group);
    }
    if let Some(group) = cli_group {
        general_page = general_page.group(group);
    }

    // ── Page 1: Repository ──
    let branch_grouping_group = props
        .branch_grouping_rules
        .zip(callbacks.branch_grouping)
        .map(|(rules, cbs)| {
            let on_remove = cbs.on_remove_rule;
            let on_add = cbs.on_add_rule;
            SettingGroup::new()
                .title(crate::t!("settings.branch_grouping.label").to_string())
                .description(crate::t!("settings.branch_grouping.description").to_string())
                .item(
                    SettingItem::render(move |_, _, cx| {
                        let colors = cx.theme().colors;
                        let has_rules = !rules.is_empty();
                        v_flex()
                            .id("settings-branch-grouping")
                            .gap_3()
                            .when(has_rules, |content| {
                                content.child(v_flex().gap_3().children(
                                    rules.iter().enumerate().map(|(index, rule)| {
                                        branch_grouping_rule_row(
                                            rule,
                                            index,
                                            colors.danger,
                                            on_remove.clone(),
                                        )
                                    }),
                                ))
                            })
                            .when(!has_rules, |content| {
                                content.child(
                                    div().text_sm().text_color(colors.muted_foreground).child(
                                        crate::t!("settings.branch_grouping.empty").to_string(),
                                    ),
                                )
                            })
                            .child(
                                h_flex().child(
                                    Button::new("branch-grouping-add-rule")
                                        .label(
                                            crate::t!("settings.branch_grouping.add_rule")
                                                .to_string(),
                                        )
                                        .on_click({
                                            let on_add = on_add.clone();
                                            move |_, window, cx| on_add(window, cx)
                                        }),
                                ),
                            )
                    })
                    .keywords([
                        crate::t!("settings.branch_grouping.label").to_string(),
                        "branch".to_owned(),
                        "group".to_owned(),
                        "regex".to_owned(),
                        "separator".to_owned(),
                        "分支".to_owned(),
                        "分组".to_owned(),
                        "正则".to_owned(),
                    ]),
                )
        });

    let auto_refresh_group = {
        let interval = props.auto_refresh_interval_secs;
        let on_set_interval = callbacks.on_set_auto_refresh_interval.clone();
        SettingGroup::new()
            .title(crate::t!("settings.auto_refresh.title").to_string())
            .description(crate::t!("settings.auto_refresh.description").to_string())
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let interval_button = |id: &'static str, label: String, secs: Option<u32>| {
                        let selected = interval == secs;
                        let cb = on_set_interval.clone();
                        Button::new(id)
                            .small()
                            .label(label)
                            .when(selected, |b| b.secondary())
                            .when(!selected, |b| b.ghost())
                            .selected(selected)
                            .toggled(selected)
                            .on_click(move |_, _, cx| cb(secs, cx))
                    };
                    setting_row(
                        "settings-auto-refresh",
                        crate::t!("settings.auto_refresh.interval_label").to_string(),
                        None,
                        h_flex().flex_wrap().gap_1p5().children([
                            interval_button(
                                "settings-auto-refresh-off",
                                crate::t!("settings.auto_refresh.off").to_string(),
                                None,
                            ),
                            interval_button(
                                "settings-auto-refresh-1m",
                                crate::t!("settings.auto_refresh.1m").to_string(),
                                Some(60),
                            ),
                            interval_button(
                                "settings-auto-refresh-5m",
                                crate::t!("settings.auto_refresh.5m").to_string(),
                                Some(300),
                            ),
                            interval_button(
                                "settings-auto-refresh-10m",
                                crate::t!("settings.auto_refresh.10m").to_string(),
                                Some(600),
                            ),
                            interval_button(
                                "settings-auto-refresh-15m",
                                crate::t!("settings.auto_refresh.15m").to_string(),
                                Some(900),
                            ),
                            interval_button(
                                "settings-auto-refresh-30m",
                                crate::t!("settings.auto_refresh.30m").to_string(),
                                Some(1800),
                            ),
                        ]),
                        colors,
                    )
                })
                .keywords([
                    crate::t!("settings.auto_refresh.title").to_string(),
                    "auto refresh".to_owned(),
                    "polling".to_owned(),
                    "interval".to_owned(),
                    "自动刷新".to_owned(),
                    "刷新间隔".to_owned(),
                ]),
            )
    };

    let logs_group = props.logs.zip(callbacks.logs).map(|(log_props, cbs)| {
        let retention = log_props.retention_days;
        let files = log_props.files;
        let total_bytes = log_props.total_bytes;
        let has_log_dir = log_props.has_log_directory;
        let on_set_retention = cbs.on_set_retention_days;
        let on_clear_logs = cbs.on_clear_disk_logs;
        let on_open_dir = cbs.on_open_log_directory;
        SettingGroup::new()
            .title(crate::t!("settings.logs.title").to_string())
            .description(crate::t!("settings.logs.description").to_string())
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let retention_button = |id: &'static str, label: String, days: Option<u32>| {
                        let selected = retention == days;
                        let cb = on_set_retention.clone();
                        Button::new(id)
                            .small()
                            .label(label)
                            .when(selected, |b| b.secondary())
                            .when(!selected, |b| b.ghost())
                            .selected(selected)
                            .toggled(selected)
                            .on_click(move |_, _, cx| cb(days, cx))
                    };
                    v_flex()
                        .id("settings-logs")
                        .w_full()
                        .gap_3()
                        .child(setting_row(
                            "settings-logs-retention-row",
                            crate::t!("settings.logs.retention_label").to_string(),
                            None,
                            h_flex().flex_wrap().gap_1p5().children([
                                retention_button(
                                    "settings-log-retention-7",
                                    crate::t!("settings.logs.retention_7").to_string(),
                                    Some(7),
                                ),
                                retention_button(
                                    "settings-log-retention-30",
                                    crate::t!("settings.logs.retention_30").to_string(),
                                    Some(30),
                                ),
                                retention_button(
                                    "settings-log-retention-90",
                                    crate::t!("settings.logs.retention_90").to_string(),
                                    Some(90),
                                ),
                                retention_button(
                                    "settings-log-retention-forever",
                                    crate::t!("settings.logs.retention_forever").to_string(),
                                    None,
                                ),
                            ]),
                            colors,
                        ))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div().text_xs().text_color(colors.muted_foreground).child(
                                        crate::t!(
                                            "settings.logs.summary",
                                            files = files,
                                            size = format_bytes_human(total_bytes)
                                        )
                                        .to_string(),
                                    ),
                                )
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            Button::new("settings-logs-clear")
                                                .small()
                                                .label(crate::t!("settings.logs.clear").to_string())
                                                .disabled(files == 0 && total_bytes == 0)
                                                .on_click({
                                                    let on_clear_logs = on_clear_logs.clone();
                                                    move |_, _, cx| on_clear_logs(cx)
                                                }),
                                        )
                                        .when(has_log_dir, |row| {
                                            row.child(
                                                Button::new("settings-logs-open-dir")
                                                    .ghost()
                                                    .small()
                                                    .label(
                                                        crate::t!("settings.logs.open_folder")
                                                            .to_string(),
                                                    )
                                                    .on_click({
                                                        let on_open_dir = on_open_dir.clone();
                                                        move |_, _, cx| on_open_dir(cx)
                                                    }),
                                            )
                                        }),
                                ),
                        )
                })
                .keywords([
                    crate::t!("settings.logs.title").to_string(),
                    "log".to_owned(),
                    "logs".to_owned(),
                    "retention".to_owned(),
                    "clear".to_owned(),
                    "console".to_owned(),
                    "日志".to_owned(),
                    "保留".to_owned(),
                    "清理".to_owned(),
                    "控制台".to_owned(),
                ]),
            )
    });

    let reset_group = {
        let on_reset = callbacks.on_reset_defaults.clone();
        SettingGroup::new()
            .title(crate::t!("settings.reset.title").to_string())
            .description(crate::t!("settings.reset.description").to_string())
            .pb_12()
            .item(
                SettingItem::render(move |_, _, _| {
                    let on_reset = on_reset.clone();
                    h_flex().id("settings-reset-defaults").child(
                        Button::new("settings-reset-defaults-button")
                            .danger()
                            .label(crate::t!("settings.reset.action").to_string())
                            .on_click(move |_, window, cx| {
                                let on_reset = on_reset.clone();
                                window.open_dialog(cx, move |dialog, _, _| {
                                    let on_reset = on_reset.clone();
                                    dialog
                                        .title(
                                            crate::t!("settings.reset.confirm_title").to_string(),
                                        )
                                        .child(div().text_sm().child(
                                            crate::t!("settings.reset.confirm_body").to_string(),
                                        ))
                                        .footer(
                                            DialogFooter::new()
                                                .child(DialogClose::new().trigger(|button| {
                                                    button.label(
                                                        crate::t!("common.cancel").to_string(),
                                                    )
                                                }))
                                                .child(
                                                    DialogAction::new().child(
                                                        Button::new("settings-reset-confirm")
                                                            .danger()
                                                            .label(
                                                                crate::t!("settings.reset.action")
                                                                    .to_string(),
                                                            ),
                                                    ),
                                                ),
                                        )
                                        .on_ok(move |_, window, cx| {
                                            on_reset(window, cx);
                                            true
                                        })
                                });
                            }),
                    )
                })
                .keywords([
                    crate::t!("settings.reset.title").to_string(),
                    "reset".to_owned(),
                    "default".to_owned(),
                    "restore".to_owned(),
                    "重置".to_owned(),
                    "恢复默认".to_owned(),
                ]),
            )
    };

    let mut repository_page = SettingPage::new(crate::t!("settings.repository").to_string())
        .icon(Icon::new(AssetIconName::FolderGit2))
        .default_open(true)
        .resettable(false);
    if let Some(group) = branch_grouping_group {
        repository_page = repository_page.group(group);
    }
    repository_page = repository_page.group(auto_refresh_group);
    if let Some(group) = logs_group {
        repository_page = repository_page.group(group);
    }
    repository_page = repository_page.group(reset_group);

    // ── Page 2: Desktop Pet ──
    let pet_visible = pet_settings.species.is_visible();
    let pet_companion_group = {
        let pet_settings = pet_settings.clone();
        let pet_growth = pet_growth.clone();
        let pet_nickname_input = pet_nickname_input.clone();
        let pet_preview_stage = pet_preview_stage.clone();
        let on_set_species = callbacks.on_set_pet_species.clone();
        SettingGroup::new()
            .title(crate::t!("settings.pet.group_companion").to_string())
            .description(crate::t!("settings.pet.description").to_string())
            .item(
                SettingItem::render(move |_, _window, cx| {
                    let colors = &cx.theme().colors;
                    let species_button = |species: PetSpecies| {
                        let selected = pet_settings.species == species;
                        let cb = on_set_species.clone();
                        let id = format!("settings-pet-species-{species:?}").to_lowercase();
                        let label = species.label().to_string();
                        Button::new(id)
                            .when(selected, |button| button.secondary())
                            .when(!selected, |button| button.ghost())
                            .selected(selected)
                            .toggled(selected)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .when(species != PetSpecies::None, |row| {
                                        row.child(
                                            div().w(px(20.0)).h(px(20.0)).flex_shrink_0().child(
                                                githunk_pet::render_pet_canvas(PetSpriteParams {
                                                    species,
                                                    stage: pet_growth.stage,
                                                    mood: pet_growth.mood,
                                                    motion: PetMotion::Idle,
                                                    facing: PetFacing::Right,
                                                    accessory: None,
                                                    frame_tick: 0,
                                                    opacity: 1.0,
                                                    ..PetSpriteParams::default()
                                                }),
                                            ),
                                        )
                                    })
                                    .child(label),
                            )
                            .on_click(move |_, _, cx| cb(species, cx))
                    };

                    v_flex()
                        .id("settings-desktop-pet")
                        .w_full()
                        .gap_3()
                        .child(
                            h_flex()
                                .id("settings-pet-species-options")
                                .flex_wrap()
                                .gap_2()
                                .children([
                                    species_button(PetSpecies::Cat),
                                    species_button(PetSpecies::Dog),
                                    species_button(PetSpecies::Fox),
                                    species_button(PetSpecies::Shiba),
                                    species_button(PetSpecies::Dino),
                                    species_button(PetSpecies::None),
                                ]),
                        )
                        .when_some(pet_preview_stage.clone(), |col, preview| col.child(preview))
                        .when(pet_visible, |col| {
                            col.when_some(pet_nickname_input.clone(), |col, input_state| {
                                col.child(setting_row(
                                    "settings-pet-nickname-row",
                                    crate::t!("settings.pet.nickname").to_string(),
                                    None,
                                    Input::new(&input_state)
                                        .id("settings-pet-nickname-input")
                                        .aria_label(crate::t!("settings.pet.nickname").to_string())
                                        .w(px(240.0)),
                                    colors,
                                ))
                            })
                        })
                })
                .keywords([
                    crate::t!("settings.pet.title").to_string(),
                    "pet".to_owned(),
                    "companion".to_owned(),
                    "cat".to_owned(),
                    "dog".to_owned(),
                    "fox".to_owned(),
                    "shiba".to_owned(),
                    "dino".to_owned(),
                    "宠物".to_owned(),
                    "桌面宠物".to_owned(),
                    "小猫".to_owned(),
                    "小狗".to_owned(),
                    "小狐狸".to_owned(),
                    "柴犬".to_owned(),
                    "小恐龙".to_owned(),
                ]),
            )
    };

    let pet_behavior_group = pet_visible.then(|| {
        let pet_settings = pet_settings.clone();
        let on_set_habitat = callbacks.on_set_pet_habitat.clone();
        let on_set_allow_wander = callbacks.on_set_pet_allow_wander.clone();
        let on_set_wander_zone = callbacks.on_set_pet_wander_zone.clone();
        SettingGroup::new()
            .title(crate::t!("settings.pet.group_behavior").to_string())
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let habitat_button = |id: &'static str, label: String, mode: PetHabitatMode| {
                        let selected = pet_settings.habitat == mode;
                        let cb = on_set_habitat.clone();
                        Button::new(id)
                            .small()
                            .label(label)
                            .when(selected, |button| button.secondary())
                            .when(!selected, |button| button.ghost())
                            .selected(selected)
                            .toggled(selected)
                            .on_click(move |_, _, cx| cb(mode, cx))
                    };
                    let zone_button = |id: &'static str, label: String, zone: PetWanderZone| {
                        let selected = pet_settings.wander_zone == zone;
                        let cb = on_set_wander_zone.clone();
                        Button::new(id)
                            .small()
                            .label(label)
                            .when(selected, |button| button.secondary())
                            .when(!selected, |button| button.ghost())
                            .selected(selected)
                            .toggled(selected)
                            .on_click(move |_, _, cx| cb(zone, cx))
                    };
                    let on_set_allow_wander = on_set_allow_wander.clone();

                    v_flex()
                        .id("settings-pet-behavior")
                        .w_full()
                        .gap_3()
                        .child(setting_row(
                            "settings-pet-habitat-row",
                            crate::t!("settings.pet.habitat").to_string(),
                            None,
                            h_flex().gap_1p5().children([
                                habitat_button(
                                    "settings-pet-habitat-docked",
                                    crate::t!("settings.pet.habitat_docked").to_string(),
                                    PetHabitatMode::Docked,
                                ),
                                habitat_button(
                                    "settings-pet-habitat-roam",
                                    crate::t!("settings.pet.habitat_roam").to_string(),
                                    PetHabitatMode::FreeRoam,
                                ),
                            ]),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-allow-wander-row",
                            crate::t!("settings.pet.allow_wander").to_string(),
                            Some(crate::t!("settings.pet.allow_wander_desc").to_string()),
                            Switch::new("settings-pet-allow-wander")
                                .checked(pet_settings.allow_wander)
                                .on_click(move |next, _, cx| on_set_allow_wander(*next, cx)),
                            colors,
                        ))
                        .when(pet_settings.allow_wander, |col| {
                            col.child(setting_row(
                                "settings-pet-wander-zone-row",
                                crate::t!("settings.pet.wander_zone").to_string(),
                                None,
                                h_flex().gap_1p5().children([
                                    zone_button(
                                        "settings-pet-zone-edges",
                                        crate::t!("settings.pet.wander_zone_edges").to_string(),
                                        PetWanderZone::EdgesPreferred,
                                    ),
                                    zone_button(
                                        "settings-pet-zone-full",
                                        crate::t!("settings.pet.wander_zone_full").to_string(),
                                        PetWanderZone::FullWindow,
                                    ),
                                ]),
                                colors,
                            ))
                        })
                })
                .keywords([
                    crate::t!("settings.pet.habitat").to_string(),
                    crate::t!("settings.pet.allow_wander").to_string(),
                    "roam".to_owned(),
                    "wander".to_owned(),
                    "docked".to_owned(),
                    "漫游".to_owned(),
                    "栖息".to_owned(),
                ]),
            )
    });

    let pet_interactions_group = pet_visible.then(|| {
        let pet_settings = pet_settings.clone();
        let on_set_activity_scope = callbacks.on_set_pet_activity_scope.clone();
        let on_set_weekend_freeze = callbacks.on_set_pet_weekend_freeze.clone();
        let on_set_typing_accompaniment = callbacks.on_set_pet_typing_accompaniment.clone();
        let on_set_workspace_awareness = callbacks.on_set_pet_workspace_awareness.clone();
        let on_set_daily_routine = callbacks.on_set_pet_daily_routine.clone();
        let on_set_reduced_motion = callbacks.on_set_pet_reduced_motion.clone();
        SettingGroup::new()
            .title(crate::t!("settings.pet.group_interactions").to_string())
            .pb_12()
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let scope_button =
                        |id: &'static str, label: String, scope: PetActivityScope| {
                            let selected = pet_settings.activity_scope == scope;
                            let cb = on_set_activity_scope.clone();
                            Button::new(id)
                                .small()
                                .label(label)
                                .when(selected, |button| button.secondary())
                                .when(!selected, |button| button.ghost())
                                .selected(selected)
                                .toggled(selected)
                                .on_click(move |_, _, cx| cb(scope, cx))
                        };
                    let on_set_weekend_freeze = on_set_weekend_freeze.clone();
                    let on_set_typing_accompaniment = on_set_typing_accompaniment.clone();
                    let on_set_workspace_awareness = on_set_workspace_awareness.clone();
                    let on_set_daily_routine = on_set_daily_routine.clone();
                    let on_set_reduced_motion = on_set_reduced_motion.clone();

                    v_flex()
                        .id("settings-pet-interactions")
                        .w_full()
                        .gap_3()
                        .child(setting_row(
                            "settings-pet-activity-scope-row",
                            crate::t!("settings.pet.activity_scope").to_string(),
                            None,
                            h_flex().gap_1p5().children([
                                scope_button(
                                    "settings-pet-scope-all",
                                    crate::t!("settings.pet.activity_scope_all").to_string(),
                                    PetActivityScope::AllRepositories,
                                ),
                                scope_button(
                                    "settings-pet-scope-current",
                                    crate::t!("settings.pet.activity_scope_current").to_string(),
                                    PetActivityScope::CurrentRepository,
                                ),
                            ]),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-weekend-freeze-row",
                            crate::t!("settings.pet.weekend_freeze").to_string(),
                            Some(crate::t!("settings.pet.weekend_freeze_desc").to_string()),
                            Switch::new("settings-pet-weekend-freeze")
                                .checked(pet_settings.weekend_streak_freeze)
                                .on_click(move |next, _, cx| on_set_weekend_freeze(*next, cx)),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-typing-accompaniment-row",
                            crate::t!("settings.pet.typing_accompaniment").to_string(),
                            None,
                            Switch::new("settings-pet-typing-accompaniment")
                                .checked(pet_settings.typing_accompaniment)
                                .on_click(move |next, _, cx| {
                                    on_set_typing_accompaniment(*next, cx)
                                }),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-workspace-awareness-row",
                            crate::t!("settings.pet.workspace_awareness").to_string(),
                            None,
                            Switch::new("settings-pet-workspace-awareness")
                                .checked(pet_settings.workspace_awareness)
                                .on_click(move |next, _, cx| on_set_workspace_awareness(*next, cx)),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-daily-routine-row",
                            crate::t!("settings.pet.daily_routine").to_string(),
                            None,
                            Switch::new("settings-pet-daily-routine")
                                .checked(pet_settings.daily_routine_enabled)
                                .on_click(move |next, _, cx| on_set_daily_routine(*next, cx)),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-reduced-motion-row",
                            crate::t!("settings.pet.reduced_motion").to_string(),
                            None,
                            Switch::new("settings-pet-reduced-motion")
                                .checked(pet_settings.reduced_motion)
                                .on_click(move |next, _, cx| on_set_reduced_motion(*next, cx)),
                            colors,
                        ))
                })
                .keywords([
                    crate::t!("settings.pet.daily_routine").to_string(),
                    crate::t!("settings.pet.reduced_motion").to_string(),
                    "routine".to_owned(),
                    "streak".to_owned(),
                    "作息".to_owned(),
                    "动效".to_owned(),
                ]),
            )
    });

    let mut pet_page = SettingPage::new(crate::t!("settings.pet.title").to_string())
        .icon(Icon::new(AssetIconName::House))
        .default_open(true)
        .resettable(false)
        .group(pet_companion_group);
    if let Some(group) = pet_behavior_group {
        pet_page = pet_page.group(group);
    }
    if let Some(group) = pet_interactions_group {
        pet_page = pet_page.group(group);
    }

    // ── Page 3: Activity ──
    let act = props.activity_settings.clone();
    let activity_defaults_group = {
        let on_scope = callbacks.on_set_activity_branch_scope.clone();
        let on_merges = callbacks.on_set_activity_include_merges.clone();
        let on_mailmap = callbacks.on_set_activity_use_mailmap.clone();
        let on_week = callbacks.on_set_activity_week_start.clone();
        let on_basis = callbacks.on_set_activity_date_basis.clone();
        let on_threshold = callbacks.on_set_activity_threshold.clone();
        SettingGroup::new()
            .title(crate::t!("settings.activity.defaults_title").to_string())
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let scope_button =
                        |id: &'static str, label: String, pref: ActivityBranchScopePreference| {
                            let selected = act.branch_scope == pref;
                            let cb = on_scope.clone();
                            Button::new(id)
                                .small()
                                .label(label)
                                .when(selected, |b| b.secondary())
                                .when(!selected, |b| b.ghost())
                                .selected(selected)
                                .toggled(selected)
                                .on_click(move |_, _, cx| cb(pref, cx))
                        };
                    let week_button =
                        |id: &'static str, label: String, pref: ActivityWeekStartPreference| {
                            let selected = act.week_start == pref;
                            let cb = on_week.clone();
                            Button::new(id)
                                .small()
                                .label(label)
                                .when(selected, |b| b.secondary())
                                .when(!selected, |b| b.ghost())
                                .selected(selected)
                                .toggled(selected)
                                .on_click(move |_, _, cx| cb(pref, cx))
                        };
                    let basis_button =
                        |id: &'static str, label: String, pref: ActivityDateBasisPreference| {
                            let selected = act.date_basis == pref;
                            let cb = on_basis.clone();
                            Button::new(id)
                                .small()
                                .label(label)
                                .when(selected, |b| b.secondary())
                                .when(!selected, |b| b.ghost())
                                .selected(selected)
                                .toggled(selected)
                                .on_click(move |_, _, cx| cb(pref, cx))
                        };
                    let threshold_button = |id: &'static str, value: u64| {
                        let selected = act.large_commit_threshold == value;
                        let cb = on_threshold.clone();
                        Button::new(id)
                            .small()
                            .label(
                                crate::t!("settings.activity.threshold_lines", count = value)
                                    .to_string(),
                            )
                            .when(selected, |b| b.secondary())
                            .when(!selected, |b| b.ghost())
                            .selected(selected)
                            .toggled(selected)
                            .on_click(move |_, _, cx| cb(value, cx))
                    };
                    let on_merges = on_merges.clone();
                    let on_mailmap = on_mailmap.clone();

                    v_flex()
                        .id("settings-activity-panel")
                        .w_full()
                        .gap_3()
                        .child(setting_row(
                            "settings-activity-scope-row",
                            crate::t!("activity.branch_scope").to_string(),
                            None,
                            h_flex().flex_wrap().gap_1p5().children([
                                scope_button(
                                    "settings-activity-scope-local",
                                    crate::t!("activity.scope_local_and_head").to_string(),
                                    ActivityBranchScopePreference::LocalBranchesAndHead,
                                ),
                                scope_button(
                                    "settings-activity-scope-head",
                                    crate::t!("activity.scope_head_only").to_string(),
                                    ActivityBranchScopePreference::HeadOnly,
                                ),
                                scope_button(
                                    "settings-activity-scope-all",
                                    crate::t!("activity.scope_all_refs").to_string(),
                                    ActivityBranchScopePreference::AllRefs,
                                ),
                            ]),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-activity-merges-row",
                            crate::t!("activity.include_merges").to_string(),
                            None,
                            Switch::new("settings-activity-merges")
                                .checked(act.include_merges)
                                .on_click(move |next, _, cx| on_merges(*next, cx)),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-activity-mailmap-row",
                            crate::t!("activity.use_mailmap").to_string(),
                            None,
                            Switch::new("settings-activity-mailmap")
                                .checked(act.use_mailmap)
                                .on_click(move |next, _, cx| on_mailmap(*next, cx)),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-activity-week-row",
                            crate::t!("activity.week_start").to_string(),
                            None,
                            h_flex().gap_1p5().children([
                                week_button(
                                    "settings-activity-week-sun",
                                    crate::t!("activity.week_sunday").to_string(),
                                    ActivityWeekStartPreference::Sunday,
                                ),
                                week_button(
                                    "settings-activity-week-mon",
                                    crate::t!("activity.week_monday").to_string(),
                                    ActivityWeekStartPreference::Monday,
                                ),
                            ]),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-activity-basis-row",
                            crate::t!("activity.date_basis").to_string(),
                            None,
                            h_flex().gap_1p5().children([
                                basis_button(
                                    "settings-activity-basis-author",
                                    crate::t!("activity.date_author").to_string(),
                                    ActivityDateBasisPreference::AuthorDate,
                                ),
                                basis_button(
                                    "settings-activity-basis-committer",
                                    crate::t!("activity.date_committer").to_string(),
                                    ActivityDateBasisPreference::CommitterDate,
                                ),
                            ]),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-activity-threshold-row",
                            crate::t!("settings.activity.large_commit_threshold").to_string(),
                            None,
                            h_flex().gap_1p5().children([
                                threshold_button("settings-threshold-300", 300),
                                threshold_button("settings-threshold-500", 500),
                                threshold_button("settings-threshold-1000", 1000),
                            ]),
                            colors,
                        ))
                })
                .keywords([
                    crate::t!("settings.activity.defaults_title").to_string(),
                    "activity".to_owned(),
                    "merges".to_owned(),
                    "mailmap".to_owned(),
                    "week".to_owned(),
                    "threshold".to_owned(),
                    "活跃度".to_owned(),
                    "合并".to_owned(),
                    "大提交".to_owned(),
                ]),
            )
    };

    let activity_aliases_group =
        props
            .author_alias_groups
            .zip(callbacks.author_aliases)
            .map(|(groups, cbs)| {
                let on_add = cbs.on_add_group;
                let on_remove = cbs.on_remove_group;
                SettingGroup::new()
                    .title(crate::t!("settings.activity.aliases_title").to_string())
                    .description(crate::t!("settings.activity.aliases_description").to_string())
                    .item(
                        SettingItem::render(move |_, _, cx| {
                            let colors = cx.theme().colors;
                            let has_groups = !groups.is_empty();
                            v_flex()
                                .id("settings-activity-aliases")
                                .gap_3()
                                .when(has_groups, |col| {
                                    col.child(v_flex().gap_3().children(groups.iter().map(|row| {
                                        author_alias_group_row(row, colors, on_remove.clone())
                                    })))
                                })
                                .when(!has_groups, |col| {
                                    col.child(
                                        div().text_sm().text_color(colors.muted_foreground).child(
                                            crate::t!("settings.activity.aliases_empty")
                                                .to_string(),
                                        ),
                                    )
                                })
                                .child(
                                    h_flex().child(
                                        Button::new("settings-alias-add")
                                            .label(
                                                crate::t!("settings.activity.alias_add")
                                                    .to_string(),
                                            )
                                            .on_click({
                                                let on_add = on_add.clone();
                                                move |_, window, cx| on_add(window, cx)
                                            }),
                                    ),
                                )
                        })
                        .keywords([
                            crate::t!("settings.activity.aliases_title").to_string(),
                            "alias".to_owned(),
                            "author".to_owned(),
                            "email".to_owned(),
                            "作者".to_owned(),
                            "别名".to_owned(),
                            "邮箱".to_owned(),
                        ]),
                    )
            });

    let activity_cache_group = props
        .activity_cache
        .zip(callbacks.on_clear_activity_cache)
        .map(|(cache, on_clear_cache)| {
            SettingGroup::new()
                .title(crate::t!("settings.activity.cache_title").to_string())
                .pb_12()
                .item(
                    SettingItem::render(move |_, _, cx| {
                        let colors = cx.theme().colors;
                        h_flex()
                            .id("settings-activity-cache")
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div().text_xs().text_color(colors.muted_foreground).child(
                                    crate::t!(
                                        "settings.activity.cache_summary",
                                        repos = cache.files,
                                        commits = cache.commits,
                                        size = format_bytes_human(cache.total_bytes)
                                    )
                                    .to_string(),
                                ),
                            )
                            .child(
                                Button::new("settings-activity-clear-cache")
                                    .small()
                                    .label(crate::t!("settings.activity.cache_clear").to_string())
                                    .disabled(cache.files == 0)
                                    .on_click({
                                        let on_clear_cache = on_clear_cache.clone();
                                        move |_, _, cx| on_clear_cache(cx)
                                    }),
                            )
                    })
                    .keywords([
                        crate::t!("settings.activity.cache_title").to_string(),
                        "cache".to_owned(),
                        "clear".to_owned(),
                        "缓存".to_owned(),
                        "清理".to_owned(),
                    ]),
                )
        });

    let mut activity_page = SettingPage::new(crate::t!("settings.activity.title").to_string())
        .icon(Icon::new(AssetIconName::Activity))
        .default_open(true)
        .resettable(false)
        .group(activity_defaults_group);
    if let Some(group) = activity_aliases_group {
        activity_page = activity_page.group(group);
    }
    if let Some(group) = activity_cache_group {
        activity_page = activity_page.group(group);
    }

    // ── Page 4: Shortcuts ──
    let keymap_store = props.keymap.clone();
    let recording_action = props.recording_keymap_action.map(str::to_owned);
    let conflicts = keymap_store.detect_conflicts();
    let has_custom_keymaps = !keymap_store.bindings.is_empty();
    let mut shortcuts_page = SettingPage::new(crate::t!("settings.keymap.title").to_string())
        .icon(Icon::new(AssetIconName::Terminal))
        .default_open(true)
        .resettable(false)
        .group({
            let on_reset_all = callbacks.on_reset_all_keymaps.clone();
            SettingGroup::new().item(
                SettingItem::render(move |_, _, cx| {
                    let colors = cx.theme().colors;
                    let on_reset_all = on_reset_all.clone();
                    h_flex()
                        .id("settings-keymap-header")
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(crate::t!("settings.keymap.hint").to_string()),
                        )
                        .child(
                            Button::new("settings-keymap-reset-all")
                                .ghost()
                                .small()
                                .label(crate::t!("settings.keymap.reset_all").to_string())
                                .disabled(!has_custom_keymaps)
                                .on_click(move |_, _, cx| on_reset_all(cx)),
                        )
                })
                .keywords([
                    crate::t!("settings.keymap.title").to_string(),
                    "shortcut".to_owned(),
                    "shortcuts".to_owned(),
                    "keymap".to_owned(),
                    "keybinding".to_owned(),
                    "快捷键".to_owned(),
                    "键位".to_owned(),
                ]),
            )
        });

    let last_category = crate::keymap::ActionCategory::ALL.last().copied();
    for category in crate::keymap::ActionCategory::ALL {
        let cat_title = crate::t!(category.label_key()).to_string();
        let mut group = SettingGroup::new().title(cat_title.clone());
        if Some(category) == last_category {
            group = group.pb_12();
        }
        for spec in crate::keymap::ACTION_REGISTRY
            .iter()
            .filter(|spec| spec.category == category)
        {
            let action_id = spec.id.to_owned();
            let action_label = crate::t!(spec.label_key).to_string();
            let primary_keystroke = keymap_store.primary_keystroke(spec.id);
            let is_unbound = keymap_store.is_unbound(spec.id);
            let is_customized = keymap_store.is_customized(spec.id);
            let is_recording = recording_action.as_deref() == Some(spec.id);
            let conflict_labels: Vec<String> = conflicts
                .get(spec.id)
                .map(|ids| {
                    ids.iter()
                        .filter_map(|id| crate::keymap::action_spec(id))
                        .map(|other| crate::t!(other.label_key).to_string())
                        .collect()
                })
                .unwrap_or_default();
            let on_start = callbacks.on_start_record_keymap.clone();
            let on_cancel = callbacks.on_cancel_record_keymap.clone();
            let on_unbind = callbacks.on_unbind_keymap.clone();
            let on_reset = callbacks.on_reset_keymap_action.clone();
            let row_label = action_label.clone();
            let row_id = action_id.clone();
            group = group.item(
                SettingItem::render(move |_, _, cx| {
                    let colors = cx.theme().colors;
                    let id_for_record = row_id.clone();
                    let id_for_unbind = row_id.clone();
                    let id_for_reset = row_id.clone();
                    let on_start = on_start.clone();
                    let on_cancel = on_cancel.clone();
                    let on_unbind = on_unbind.clone();
                    let on_reset = on_reset.clone();
                    v_flex()
                        .id(ElementId::Name(
                            format!("settings-keymap-row-{row_id}").into(),
                        ))
                        .w_full()
                        .gap_1()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(colors.foreground)
                                        .child(row_label.clone()),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            h_flex()
                                                .id(ElementId::Name(
                                                    format!("settings-keymap-input-box-{row_id}")
                                                        .into(),
                                                ))
                                                .w(px(220.0))
                                                .h(px(30.0))
                                                .items_center()
                                                .rounded_md()
                                                .border_1()
                                                .border_color(if is_recording {
                                                    colors.primary
                                                } else if !conflict_labels.is_empty() {
                                                    colors.warning
                                                } else {
                                                    colors.border
                                                })
                                                .bg(if is_recording {
                                                    colors.primary.opacity(0.08)
                                                } else {
                                                    colors.background
                                                })
                                                .when(!is_recording, |el| {
                                                    el.hover(|s| {
                                                        s.border_color(colors.primary.opacity(0.6))
                                                    })
                                                })
                                                .child(
                                                    h_flex()
                                                        .id(ElementId::Name(
                                                            format!(
                                                                "settings-keymap-record-{row_id}"
                                                            )
                                                            .into(),
                                                        ))
                                                        .flex_1()
                                                        .min_w_0()
                                                        .h_full()
                                                        .px_2p5()
                                                        .items_center()
                                                        .cursor_pointer()
                                                        .on_click(move |_, window, cx| {
                                                            if !is_recording {
                                                                on_start(
                                                                    id_for_record.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            }
                                                        })
                                                        .child(if is_recording {
                                                            div()
                                                                .truncate()
                                                                .text_xs()
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(colors.primary)
                                                                .child(
                                                                    crate::t!(
                                                                        "settings.keymap.recording"
                                                                    )
                                                                    .to_string(),
                                                                )
                                                                .into_any_element()
                                                        } else if let Some(ref ks) =
                                                            primary_keystroke
                                                        {
                                                            crate::keymap::kbd_for_binding(ks)
                                                                .outline()
                                                                .into_any_element()
                                                        } else {
                                                            div()
                                                                .truncate()
                                                                .text_xs()
                                                                .text_color(colors.muted_foreground)
                                                                .child(
                                                                    crate::t!(
                                                                        "settings.keymap.unbound"
                                                                    )
                                                                    .to_string(),
                                                                )
                                                                .into_any_element()
                                                        }),
                                                )
                                                .when(is_recording || !is_unbound, |box_el| {
                                                    box_el.child(
                                                        Button::new(ElementId::Name(
                                                            format!(
                                                                "settings-keymap-clear-{row_id}"
                                                            )
                                                            .into(),
                                                        ))
                                                        .ghost()
                                                        .xsmall()
                                                        .compact()
                                                        .mr_1()
                                                        .icon(Icon::new(AssetIconName::X).size_3())
                                                        .tooltip(if is_recording {
                                                            crate::t!("common.cancel").to_string()
                                                        } else {
                                                            crate::t!("settings.keymap.unbind")
                                                                .to_string()
                                                        })
                                                        .on_click(move |_, _, cx| {
                                                            if is_recording {
                                                                on_cancel(cx);
                                                            } else {
                                                                on_unbind(
                                                                    id_for_unbind.clone(),
                                                                    cx,
                                                                );
                                                            }
                                                        }),
                                                    )
                                                }),
                                        )
                                        .when(is_customized, |row| {
                                            row.child(
                                                Button::new(ElementId::Name(
                                                    format!("settings-keymap-reset-{row_id}")
                                                        .into(),
                                                ))
                                                .small()
                                                .ghost()
                                                .compact()
                                                .icon(
                                                    Icon::new(AssetIconName::RotateCcw).size_3p5(),
                                                )
                                                .tooltip(
                                                    crate::t!("settings.keymap.reset").to_string(),
                                                )
                                                .on_click(move |_, _, cx| {
                                                    on_reset(id_for_reset.clone(), cx)
                                                }),
                                            )
                                        }),
                                ),
                        )
                        .when(!conflict_labels.is_empty(), |col| {
                            col.child(
                                div().text_xs().text_color(colors.warning).child(
                                    crate::t!(
                                        "settings.keymap.conflict_warning",
                                        actions = conflict_labels.join(", ")
                                    )
                                    .to_string(),
                                ),
                            )
                        })
                })
                .keywords([
                    action_label,
                    cat_title.clone(),
                    action_id,
                    "shortcut".to_owned(),
                    "keymap".to_owned(),
                    "快捷键".to_owned(),
                ]),
            );
        }
        shortcuts_page = shortcuts_page.group(group);
    }

    let mut settings_widget = Settings::new("githunk-settings")
        .state(props.settings_state)
        .sidebar_width(sidebar_width)
        .sidebar_size_range(px(180.0)..px(320.0))
        .with_group_variant(GroupBoxVariant::Normal)
        .page(general_page)
        .page(repository_page)
        .page(pet_page)
        .page(activity_page)
        .page(shortcuts_page);

    if !props.plugin_settings_sections.is_empty() {
        let mut plugins_page = SettingPage::new(crate::t!("settings.plugins.title").to_string())
            .description(crate::t!("settings.plugins.description").to_string());
        for section in props.plugin_settings_sections {
            let mut group = SettingGroup::new().title(section.title.clone());
            if let Some(desc) = &section.description {
                group = group.description(desc.clone());
            }
            let plugin_values = props
                .plugin_settings_values
                .get(section.plugin_id)
                .and_then(|v| v.as_object());
            for field in &section.fields {
                let plugin_id = section.plugin_id.to_owned();
                let key = field.key.clone();
                let label = field.label.clone();
                let description = field.description.clone().unwrap_or_default();
                let current_val = plugin_values.and_then(|map| map.get(&field.key)).cloned();
                let kind = field.kind.clone();
                let on_set = callbacks.on_set_plugin_setting.clone();
                let keywords = vec![
                    section.title.clone(),
                    section.plugin_id.to_owned(),
                    label.clone(),
                    key.clone(),
                ];
                group = group.item(
                    SettingItem::render(move |_, _, cx| {
                        let colors = cx.theme();
                        let control: gpui_kit::AnyElement = match &kind {
                            githunk_plugin_api::SettingFieldKind::Bool { default } => {
                                let checked = current_val
                                    .as_ref()
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(*default);
                                let on_set = on_set.clone();
                                let pid = plugin_id.clone();
                                let k = key.clone();
                                Switch::new(ElementId::Name(
                                    format!("plugin-setting-bool-{pid}-{k}").into(),
                                ))
                                .checked(checked)
                                .on_click(move |next, _, cx| {
                                    if let Some(cb) = &on_set {
                                        cb(
                                            pid.clone(),
                                            k.clone(),
                                            serde_json::Value::Bool(*next),
                                            cx,
                                        );
                                    }
                                })
                                .into_any_element()
                            }
                            githunk_plugin_api::SettingFieldKind::Select { default, options } => {
                                let selected = current_val
                                    .as_ref()
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(default.as_str())
                                    .to_owned();
                                let mut row = h_flex().gap_1().flex_wrap();
                                for opt in options {
                                    let is_active = opt.value == selected;
                                    let on_set = on_set.clone();
                                    let pid = plugin_id.clone();
                                    let k = key.clone();
                                    let val = opt.value.clone();
                                    let mut btn = Button::new(ElementId::Name(
                                        format!("plugin-setting-select-{pid}-{k}-{}", opt.value)
                                            .into(),
                                    ))
                                    .xsmall()
                                    .label(opt.label.clone());
                                    btn = if is_active {
                                        btn.primary()
                                    } else {
                                        btn.ghost()
                                    };
                                    row = row.child(btn.on_click(move |_, _, cx| {
                                        if let Some(cb) = &on_set {
                                            cb(
                                                pid.clone(),
                                                k.clone(),
                                                serde_json::Value::String(val.clone()),
                                                cx,
                                            );
                                        }
                                    }));
                                }
                                row.into_any_element()
                            }
                            githunk_plugin_api::SettingFieldKind::Number { default, min, max } => {
                                let val = current_val
                                    .as_ref()
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(*default);
                                let min_v = *min;
                                let max_v = *max;
                                let dec_val = (val - 1.0).max(min_v.unwrap_or(f64::NEG_INFINITY));
                                let inc_val = (val + 1.0).min(max_v.unwrap_or(f64::INFINITY));
                                let can_dec = min_v.is_none_or(|m| val > m);
                                let can_inc = max_v.is_none_or(|m| val < m);
                                let on_set_dec = on_set.clone();
                                let pid_dec = plugin_id.clone();
                                let k_dec = key.clone();
                                let on_set_inc = on_set.clone();
                                let pid_inc = plugin_id.clone();
                                let k_inc = key.clone();
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("plugin-setting-num-dec-{plugin_id}-{key}")
                                                .into(),
                                        ))
                                        .xsmall()
                                        .ghost()
                                        .label("-")
                                        .disabled(!can_dec)
                                        .on_click(
                                            move |_, _, cx| {
                                                if let Some(cb) = &on_set_dec
                                                    && let Some(num) =
                                                        serde_json::Number::from_f64(dec_val)
                                                {
                                                    cb(
                                                        pid_dec.clone(),
                                                        k_dec.clone(),
                                                        serde_json::Value::Number(num),
                                                        cx,
                                                    );
                                                }
                                            },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .min_w(px(36.0))
                                            .text_center()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(colors.foreground)
                                            .child(if (val - val.round()).abs() < 1e-6 {
                                                format!("{:.0}", val)
                                            } else {
                                                format!("{val:.1}")
                                            }),
                                    )
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("plugin-setting-num-inc-{plugin_id}-{key}")
                                                .into(),
                                        ))
                                        .xsmall()
                                        .ghost()
                                        .label("+")
                                        .disabled(!can_inc)
                                        .on_click(
                                            move |_, _, cx| {
                                                if let Some(cb) = &on_set_inc
                                                    && let Some(num) =
                                                        serde_json::Number::from_f64(inc_val)
                                                {
                                                    cb(
                                                        pid_inc.clone(),
                                                        k_inc.clone(),
                                                        serde_json::Value::Number(num),
                                                        cx,
                                                    );
                                                }
                                            },
                                        ),
                                    )
                                    .into_any_element()
                            }
                            githunk_plugin_api::SettingFieldKind::String { default, .. } => {
                                let text = current_val
                                    .as_ref()
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(default.as_str())
                                    .to_owned();
                                Tag::secondary().child(text).into_any_element()
                            }
                            githunk_plugin_api::SettingFieldKind::Secret { .. } => {
                                Tag::secondary().child("••••••").into_any_element()
                            }
                        };
                        h_flex()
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
                                            .child(label.clone()),
                                    )
                                    .when(!description.is_empty(), |col| {
                                        col.child(
                                            div()
                                                .text_xs()
                                                .text_color(colors.muted_foreground)
                                                .child(description.clone()),
                                        )
                                    }),
                            )
                            .child(control)
                    })
                    .keywords(keywords),
                );
            }
            plugins_page = plugins_page.group(group);
        }
        settings_widget = settings_widget.page(plugins_page);
    }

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

/// Wraps a `Switch` inside a horizontal row so `v_flex()`'s default
/// `align-items: stretch` does not expand the switch's hit target across the
/// trailing whitespace of the row.
#[cfg(all(test, not(target_family = "wasm")))]
fn switch_row(switch: Switch) -> impl IntoElement {
    h_flex().w_full().items_center().child(switch)
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use gpui_kit::{Context, MouseButton, Window, point, px};
    use std::cell::Cell;
    use std::rc::Rc;

    struct SwitchRowTestView {
        checked: Rc<Cell<bool>>,
    }

    impl gpui_kit::Render for SwitchRowTestView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let checked_cell = Rc::clone(&self.checked);
            let is_checked = self.checked.get();
            v_flex().w(px(600.0)).p_2().child(switch_row(
                Switch::new("test-settings-switch")
                    .checked(is_checked)
                    .label("Enable")
                    .on_click(move |next, _, _| {
                        checked_cell.set(*next);
                    }),
            ))
        }
    }

    #[gpui_kit::test]
    fn clicking_trailing_row_whitespace_does_not_toggle_switch(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let checked = Rc::new(Cell::new(false));
        let checked_view = Rc::clone(&checked);
        let (_view, cx) = cx.add_window_view(|_, _| SwitchRowTestView {
            checked: checked_view,
        });
        cx.run_until_parked();

        // Click far to the right in the trailing whitespace of the 600px row.
        cx.simulate_click(point(px(540.0), px(18.0)), gpui_kit::Modifiers::none());
        cx.run_until_parked();
        assert!(
            !checked.get(),
            "clicking empty row whitespace must not toggle the switch"
        );

        // Click directly on the switch track at the left side of the row.
        cx.simulate_mouse_down(
            point(px(20.0), px(18.0)),
            MouseButton::Left,
            gpui_kit::Modifiers::none(),
        );
        cx.simulate_mouse_up(
            point(px(20.0), px(18.0)),
            MouseButton::Left,
            gpui_kit::Modifiers::none(),
        );
        cx.run_until_parked();
        assert!(
            checked.get(),
            "clicking the switch itself must toggle its checked state"
        );
    }
}
