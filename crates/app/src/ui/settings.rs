use std::rc::Rc;

use crate::app::SettingsSection;
use crate::settings::{
    ActivityBranchScopePreference, ActivityDateBasisPreference, ActivitySettings,
    ActivityWeekStartPreference, LanguagePreference, ThemePreference,
};
use githunk_activity::cache::DiskCacheSummary;
use githunk_activity::format_bytes_human;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ElementId, Entity, FontWeight, Window, div, rems};

pub(crate) struct CustomCommandRowProps<'a> {
    pub(crate) id: &'a str,
    pub(crate) name: &'a Entity<InputState>,
    pub(crate) program: &'a Entity<InputState>,
    pub(crate) args: &'a Entity<InputState>,
}

pub(crate) struct BranchGroupingRuleRowProps<'a> {
    pub(crate) id: &'a str,
    pub(crate) pattern: &'a Entity<InputState>,
    pub(crate) error: Option<&'a str>,
}

pub(crate) struct AuthorAliasGroupRowProps<'a> {
    pub(crate) id: &'a str,
    pub(crate) display_name: &'a Entity<InputState>,
    pub(crate) emails: &'a Entity<InputState>,
    pub(crate) parsed_emails: Vec<String>,
    pub(crate) conflicts: Vec<String>,
}

pub(crate) struct SettingsProps<'a> {
    pub(crate) active_section: SettingsSection,
    pub(crate) current_theme: ThemePreference,
    pub(crate) current_language: LanguagePreference,
    pub(crate) branch_grouping_rules: Vec<BranchGroupingRuleRowProps<'a>>,
    pub(crate) custom_commands: Vec<CustomCommandRowProps<'a>>,
    pub(crate) activity_settings: &'a ActivitySettings,
    pub(crate) author_alias_groups: Vec<AuthorAliasGroupRowProps<'a>>,
    pub(crate) cache_summary: DiskCacheSummary,
    pub(crate) log_retention_days: Option<u32>,
    pub(crate) log_storage_summary: githunk_logger::LogStorageSummary,
    pub(crate) has_log_directory: bool,
}

pub(crate) type SetThemeCallback = Rc<dyn Fn(ThemePreference, &mut App)>;
pub(crate) type SetLanguageCallback = Rc<dyn Fn(LanguagePreference, &mut Window, &mut App)>;
pub(crate) type SetSettingsSectionCallback = Rc<dyn Fn(SettingsSection, &mut App)>;
pub(crate) type SetActivityBranchScopeCallback =
    Rc<dyn Fn(ActivityBranchScopePreference, &mut App)>;
pub(crate) type SetActivityBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub(crate) type SetActivityWeekStartCallback = Rc<dyn Fn(ActivityWeekStartPreference, &mut App)>;
pub(crate) type SetActivityDateBasisCallback = Rc<dyn Fn(ActivityDateBasisPreference, &mut App)>;
pub(crate) type SetActivityThresholdCallback = Rc<dyn Fn(u64, &mut App)>;
pub(crate) type ClearActivityCacheCallback = Rc<dyn Fn(&mut App)>;
pub(crate) type SetLogRetentionCallback = Rc<dyn Fn(Option<u32>, &mut App)>;
pub(crate) type AppActionCallback = Rc<dyn Fn(&mut App)>;
pub(crate) type WindowActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type RemoveItemCallback = Rc<dyn Fn(String, &mut App)>;

pub(crate) struct SettingsCallbacks {
    pub(crate) on_set_section: SetSettingsSectionCallback,
    pub(crate) on_set_theme: SetThemeCallback,
    pub(crate) on_set_language: SetLanguageCallback,
    pub(crate) on_add_branch_rule: WindowActionCallback,
    pub(crate) on_remove_branch_rule: RemoveItemCallback,
    pub(crate) on_add_custom_command: WindowActionCallback,
    pub(crate) on_remove_custom_command: RemoveItemCallback,
    pub(crate) on_set_activity_branch_scope: SetActivityBranchScopeCallback,
    pub(crate) on_set_activity_include_merges: SetActivityBoolCallback,
    pub(crate) on_set_activity_use_mailmap: SetActivityBoolCallback,
    pub(crate) on_set_activity_week_start: SetActivityWeekStartCallback,
    pub(crate) on_set_activity_date_basis: SetActivityDateBasisCallback,
    pub(crate) on_set_activity_threshold: SetActivityThresholdCallback,
    pub(crate) on_add_alias_group: WindowActionCallback,
    pub(crate) on_remove_alias_group: RemoveItemCallback,
    pub(crate) on_clear_activity_cache: ClearActivityCacheCallback,
    pub(crate) on_set_log_retention_days: SetLogRetentionCallback,
    pub(crate) on_clear_disk_logs: AppActionCallback,
    pub(crate) on_open_log_directory: AppActionCallback,
    pub(crate) on_reset_defaults: WindowActionCallback,
}

fn custom_command_row(
    row: CustomCommandRowProps<'_>,
    on_remove: RemoveItemCallback,
) -> impl IntoElement {
    let id = row.id.to_string();
    let remove_id = id.clone();
    let field = |label: String, state: &Entity<InputState>, key: &str| {
        let input_id = ElementId::Name(format!("custom-command-{key}-{id}").into());
        v_flex()
            .gap_1()
            .child(div().text_xs().child(label.clone()))
            .child(Input::new(state).id(input_id).aria_label(label).w_full())
    };

    v_flex()
        .id(ElementId::Name(format!("custom-command-{id}").into()))
        .gap_2()
        .child(field(
            crate::t!("custom_command.name_label").to_string(),
            row.name,
            "name",
        ))
        .child(field(
            crate::t!("custom_command.program_label").to_string(),
            row.program,
            "program",
        ))
        .child(field(
            crate::t!("custom_command.args_label").to_string(),
            row.args,
            "args",
        ))
        .child(
            Button::new(ElementId::Name(
                format!("custom-command-remove-{id}").into(),
            ))
            .ghost()
            .label(crate::t!("custom_command.remove").to_string())
            .on_click(move |_, _, cx| on_remove(remove_id.clone(), cx)),
        )
}

fn branch_grouping_rule_row(
    row: BranchGroupingRuleRowProps<'_>,
    position: usize,
    danger: gpui_kit::Hsla,
    on_remove: RemoveItemCallback,
) -> impl IntoElement {
    let id = row.id.to_owned();
    let input_id = ElementId::Name(format!("branch-grouping-rule-{id}").into());
    let remove_id = ElementId::Name(format!("branch-grouping-remove-{id}").into());
    let error_id = ElementId::Name(format!("branch-grouping-error-{id}").into());
    let label = crate::t!(
        "settings.branch_grouping.rule_label",
        position = position + 1
    )
    .to_string();
    let remove_rule_id = id.clone();
    let input = Input::new(row.pattern)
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
        .when_some(row.error, |content, error| {
            content.child(
                div()
                    .id(error_id)
                    .role(gpui_kit::Role::Alert)
                    .aria_label(error)
                    .text_color(danger)
                    .child(
                        crate::t!("settings.branch_grouping.invalid_regex", error = error)
                            .to_string(),
                    ),
            )
        })
}

fn author_alias_group_row(
    row: AuthorAliasGroupRowProps<'_>,
    colors: gpui_kit::component::ThemeColor,
    on_remove: RemoveItemCallback,
) -> impl IntoElement {
    let id = row.id.to_owned();
    let remove_id = id.clone();
    let name_input_id = ElementId::Name(format!("settings-alias-name-{id}").into());
    let emails_input_id = ElementId::Name(format!("settings-alias-emails-{id}").into());

    v_flex()
        .id(ElementId::Name(format!("settings-alias-row-{id}").into()))
        .gap_2()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(colors.border)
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
                    .label(crate::t!("custom_command.remove").to_string())
                    .on_click(move |_, _, cx| on_remove(remove_id.clone(), cx)),
                ),
        )
        .child(
            Input::new(row.display_name)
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
                    Input::new(row.emails)
                        .id(emails_input_id)
                        .aria_label(crate::t!("settings.activity.alias_emails_label").to_string())
                        .w_full(),
                ),
        )
        .when(!row.parsed_emails.is_empty(), |col| {
            col.child(
                div().flex().flex_wrap().gap_1p5().children(
                    row.parsed_emails
                        .into_iter()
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

pub(crate) fn render(
    props: SettingsProps<'_>,
    callbacks: SettingsCallbacks,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let colors = cx.theme().colors;
    let active_section = props.active_section;
    let current_theme = props.current_theme;
    let current_language = props.current_language;
    let sidebar_width = rems(12.).to_pixels(window.rem_size());
    let content_width = rems(44.).to_pixels(window.rem_size());
    let on_set_section_general = callbacks.on_set_section.clone();
    let on_set_section_activity = callbacks.on_set_section.clone();

    let theme_button =
        |id: &'static str, label: String, preference: ThemePreference, selected: bool| {
            let on_set_theme = callbacks.on_set_theme.clone();
            Button::new(id)
                .label(label)
                .when(selected, |button| button.secondary())
                .when(!selected, |button| button.ghost())
                .selected(selected)
                .toggled(selected)
                .on_click(move |_, _, cx| on_set_theme(preference, cx))
        };
    let language_button =
        |id: &'static str, label: String, preference: LanguagePreference, selected: bool| {
            let on_set_language = callbacks.on_set_language.clone();
            Button::new(id)
                .label(label)
                .when(selected, |button| button.secondary())
                .when(!selected, |button| button.ghost())
                .selected(selected)
                .toggled(selected)
                .on_click(move |_, window, cx| on_set_language(preference, window, cx))
        };

    let has_branch_rules = !props.branch_grouping_rules.is_empty();
    let has_custom_commands = !props.custom_commands.is_empty();
    let on_remove_branch_rule = callbacks.on_remove_branch_rule.clone();
    let on_remove_custom_command = callbacks.on_remove_custom_command.clone();
    let on_add_branch_rule = callbacks.on_add_branch_rule.clone();
    let on_add_custom_command = callbacks.on_add_custom_command.clone();

    let activity_content = {
        let act = props.activity_settings;
        let has_alias_groups = !props.author_alias_groups.is_empty();
        let on_add_alias_group = callbacks.on_add_alias_group.clone();
        let on_remove_alias_group = callbacks.on_remove_alias_group.clone();
        let on_clear_cache = callbacks.on_clear_activity_cache.clone();

        let scope_button =
            |id: &'static str, label: String, pref: ActivityBranchScopePreference| {
                let selected = act.branch_scope == pref;
                let cb = callbacks.on_set_activity_branch_scope.clone();
                Button::new(id)
                    .label(label)
                    .when(selected, |b| b.secondary())
                    .when(!selected, |b| b.ghost())
                    .selected(selected)
                    .toggled(selected)
                    .on_click(move |_, _, cx| cb(pref, cx))
            };
        let week_button = |id: &'static str, label: String, pref: ActivityWeekStartPreference| {
            let selected = act.week_start == pref;
            let cb = callbacks.on_set_activity_week_start.clone();
            Button::new(id)
                .label(label)
                .when(selected, |b| b.secondary())
                .when(!selected, |b| b.ghost())
                .selected(selected)
                .toggled(selected)
                .on_click(move |_, _, cx| cb(pref, cx))
        };
        let basis_button = |id: &'static str, label: String, pref: ActivityDateBasisPreference| {
            let selected = act.date_basis == pref;
            let cb = callbacks.on_set_activity_date_basis.clone();
            Button::new(id)
                .label(label)
                .when(selected, |b| b.secondary())
                .when(!selected, |b| b.ghost())
                .selected(selected)
                .toggled(selected)
                .on_click(move |_, _, cx| cb(pref, cx))
        };
        let threshold_button = |id: &'static str, value: u64| {
            let selected = act.large_commit_threshold == value;
            let cb = callbacks.on_set_activity_threshold.clone();
            Button::new(id)
                .label(crate::t!("settings.activity.threshold_lines", count = value).to_string())
                .when(selected, |b| b.secondary())
                .when(!selected, |b| b.ghost())
                .selected(selected)
                .toggled(selected)
                .on_click(move |_, _, cx| cb(value, cx))
        };
        let on_merges = callbacks.on_set_activity_include_merges.clone();
        let on_mailmap = callbacks.on_set_activity_use_mailmap.clone();
        let cache = props.cache_summary;

        v_flex()
            .id("settings-activity-panel")
            .w_full()
            .max_w(content_width)
            .gap_6()
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::t!("settings.activity.title").to_string()),
            )
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div().text_sm().font_weight(FontWeight::MEDIUM).child(
                                    crate::t!("settings.activity.defaults_title").to_string(),
                                ),
                            )
                            .child(div().text_sm().text_color(colors.muted_foreground).child(
                                crate::t!("settings.activity.defaults_description").to_string(),
                            )),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(crate::t!("activity.branch_scope").to_string()),
                            )
                            .child(h_flex().flex_wrap().gap_2().children([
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
                            ])),
                    )
                    .child(
                        Switch::new("settings-activity-merges")
                            .checked(act.include_merges)
                            .label(crate::t!("activity.include_merges").to_string())
                            .on_click(move |next, _, cx| on_merges(*next, cx)),
                    )
                    .child(
                        Switch::new("settings-activity-mailmap")
                            .checked(act.use_mailmap)
                            .label(crate::t!("activity.use_mailmap").to_string())
                            .on_click(move |next, _, cx| on_mailmap(*next, cx)),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(crate::t!("activity.week_start").to_string()),
                            )
                            .child(h_flex().gap_2().children([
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
                            ])),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(crate::t!("activity.date_basis").to_string()),
                            )
                            .child(h_flex().gap_2().children([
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
                            ])),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(div().text_xs().text_color(colors.muted_foreground).child(
                                crate::t!("settings.activity.large_commit_threshold").to_string(),
                            ))
                            .child(h_flex().gap_2().children([
                                threshold_button("settings-threshold-300", 300),
                                threshold_button("settings-threshold-500", 500),
                                threshold_button("settings-threshold-1000", 1000),
                            ])),
                    ),
            )
            .child(
                v_flex()
                    .id("settings-activity-aliases")
                    .gap_3()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div().text_sm().font_weight(FontWeight::MEDIUM).child(
                                    crate::t!("settings.activity.aliases_title").to_string(),
                                ),
                            )
                            .child(div().text_sm().text_color(colors.muted_foreground).child(
                                crate::t!("settings.activity.aliases_description").to_string(),
                            )),
                    )
                    .when(has_alias_groups, move |col| {
                        col.child(v_flex().gap_3().children(
                            props.author_alias_groups.into_iter().map(move |row| {
                                author_alias_group_row(row, colors, on_remove_alias_group.clone())
                            }),
                        ))
                    })
                    .when(!has_alias_groups, |col| {
                        col.child(
                            div()
                                .text_sm()
                                .text_color(colors.muted_foreground)
                                .child(crate::t!("settings.activity.aliases_empty").to_string()),
                        )
                    })
                    .child(
                        Button::new("settings-alias-add")
                            .label(crate::t!("settings.activity.alias_add").to_string())
                            .on_click(move |_, window, cx| on_add_alias_group(window, cx)),
                    ),
            )
            .child(
                v_flex()
                    .id("settings-activity-cache")
                    .gap_3()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(crate::t!("settings.activity.cache_title").to_string()),
                            )
                            .child(
                                div().text_sm().text_color(colors.muted_foreground).child(
                                    crate::t!(
                                        "settings.activity.cache_summary",
                                        repos = cache.files,
                                        commits = cache.commits,
                                        size = format_bytes_human(cache.total_bytes)
                                    )
                                    .to_string(),
                                ),
                            ),
                    )
                    .child(
                        Button::new("settings-activity-clear-cache")
                            .label(crate::t!("settings.activity.cache_clear").to_string())
                            .disabled(cache.files == 0)
                            .on_click(move |_, _, cx| on_clear_cache(cx)),
                    ),
            )
    };

    div()
        .id("settings-page")
        .debug_selector(|| "settings-page".into())
        .size_full()
        .flex()
        .bg(colors.background)
        .text_color(colors.foreground)
        .child(
            div()
                .id("settings-sidebar")
                .w(sidebar_width)
                .flex_shrink_0()
                .flex_col()
                .gap_1()
                .p_3()
                .border_r_1()
                .border_color(colors.border)
                .bg(colors.sidebar)
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.muted_foreground)
                        .child(crate::t!("settings.title").to_string()),
                )
                .child(
                    Button::new("settings-general")
                        .label(crate::t!("settings.general").to_string())
                        .when(active_section == SettingsSection::General, |b| {
                            b.secondary()
                        })
                        .when(active_section != SettingsSection::General, |b| b.ghost())
                        .w_full()
                        .justify_start()
                        .selected(active_section == SettingsSection::General)
                        .on_click(move |_, _, cx| {
                            on_set_section_general(SettingsSection::General, cx)
                        }),
                )
                .child(
                    Button::new("settings-activity")
                        .label(crate::t!("settings.activity.title").to_string())
                        .when(active_section == SettingsSection::Activity, |b| {
                            b.secondary()
                        })
                        .when(active_section != SettingsSection::Activity, |b| b.ghost())
                        .w_full()
                        .justify_start()
                        .selected(active_section == SettingsSection::Activity)
                        .on_click(move |_, _, cx| {
                            on_set_section_activity(SettingsSection::Activity, cx)
                        }),
                ),
        )
        .child(
            div()
                .id("settings-content")
                .flex_1()
                .min_w_0()
                .overflow_y_scrollbar()
                .p_6()
                .when(active_section == SettingsSection::Activity, |content| {
                    content.child(activity_content)
                })
                .when(active_section == SettingsSection::General, |content| {
                    content.child(
                        v_flex()
                            .w_full()
                            .max_w(content_width)
                            .gap_6()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(crate::t!("settings.general").to_string()),
                            )
                            .child(
                                v_flex()
                                    .id("settings-appearance")
                                    .gap_3()
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(
                                                        crate::t!("settings.appearance")
                                                            .to_string(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!(
                                                            "settings.appearance.description"
                                                        )
                                                        .to_string(),
                                                    ),
                                            ),
                                    )
                                    .child(h_flex().id("settings-theme-options").gap_2().children(
                                        [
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
                                        ],
                                    ))
                                    .child(
                                        div()
                                            .id("settings-theme-presets")
                                            .flex()
                                            .flex_wrap()
                                            .gap_2()
                                            .children(crate::themes::BUILTIN_THEMES.iter().map(
                                                |spec| {
                                                    let selected = current_theme == spec.preference;
                                                    let on_set_theme =
                                                        callbacks.on_set_theme.clone();
                                                    let preference = spec.preference;
                                                    let bg =
                                                        gpui_kit::component::Colorize::parse_hex(
                                                            spec.background,
                                                        )
                                                        .unwrap_or(colors.background);
                                                    let accent =
                                                        gpui_kit::component::Colorize::parse_hex(
                                                            spec.primary,
                                                        )
                                                        .unwrap_or(colors.primary);
                                                    let id = format!(
                                                        "settings-theme-{}",
                                                        preference.as_str()
                                                    );
                                                    Button::new(id)
                                                        .when(selected, |button| button.primary())
                                                        .when(!selected, |button| button.outline())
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
                                                        .on_click(move |_, _, cx| {
                                                            on_set_theme(preference, cx)
                                                        })
                                                },
                                            )),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .id("settings-language")
                                    .gap_3()
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(
                                                        crate::t!("settings.language").to_string(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!("settings.language.description")
                                                            .to_string(),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex().id("settings-language-options").gap_2().children(
                                            [
                                                language_button(
                                                    "settings-language-auto",
                                                    crate::t!("settings.language.auto").to_string(),
                                                    LanguagePreference::Auto,
                                                    current_language == LanguagePreference::Auto,
                                                ),
                                                language_button(
                                                    "settings-language-zh-cn",
                                                    crate::t!("settings.language.zh_cn")
                                                        .to_string(),
                                                    LanguagePreference::SimplifiedChinese,
                                                    current_language
                                                        == LanguagePreference::SimplifiedChinese,
                                                ),
                                                language_button(
                                                    "settings-language-en",
                                                    crate::t!("settings.language.en").to_string(),
                                                    LanguagePreference::English,
                                                    current_language == LanguagePreference::English,
                                                ),
                                            ],
                                        ),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .id("settings-branch-grouping")
                                    .gap_3()
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(
                                                        crate::t!("settings.branch_grouping.label")
                                                            .to_string(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!(
                                                            "settings.branch_grouping.description"
                                                        )
                                                        .to_string(),
                                                    ),
                                            ),
                                    )
                                    .when(has_branch_rules, move |content| {
                                        content.child(
                                            v_flex().gap_3().children(
                                                props
                                                    .branch_grouping_rules
                                                    .into_iter()
                                                    .enumerate()
                                                    .map(move |(index, rule)| {
                                                        branch_grouping_rule_row(
                                                            rule,
                                                            index,
                                                            colors.danger,
                                                            on_remove_branch_rule.clone(),
                                                        )
                                                    }),
                                            ),
                                        )
                                    })
                                    .when(!has_branch_rules, |content| {
                                        content.child(
                                            div()
                                                .text_sm()
                                                .text_color(colors.muted_foreground)
                                                .child(
                                                    crate::t!("settings.branch_grouping.empty")
                                                        .to_string(),
                                                ),
                                        )
                                    })
                                    .child(
                                        Button::new("branch-grouping-add-rule")
                                            .label(
                                                crate::t!("settings.branch_grouping.add_rule")
                                                    .to_string(),
                                            )
                                            .on_click(move |_, window, cx| {
                                                on_add_branch_rule(window, cx)
                                            }),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .id("settings-custom-commands")
                                    .gap_3()
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(
                                                        crate::t!("custom_command.settings_title")
                                                            .to_string(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!(
                                                            "custom_command.settings_description"
                                                        )
                                                        .to_string(),
                                                    ),
                                            ),
                                    )
                                    .when(has_custom_commands, move |content| {
                                        content.child(v_flex().gap_3().children(
                                            props.custom_commands.into_iter().map(move |row| {
                                                custom_command_row(
                                                    row,
                                                    on_remove_custom_command.clone(),
                                                )
                                            }),
                                        ))
                                    })
                                    .when(!has_custom_commands, |content| {
                                        content.child(
                                            div()
                                                .text_sm()
                                                .text_color(colors.muted_foreground)
                                                .child(
                                                    crate::t!("custom_command.empty").to_string(),
                                                ),
                                        )
                                    })
                                    .child(
                                        h_flex().gap_3().child(
                                            Button::new("custom-command-add")
                                                .label(crate::t!("custom_command.add").to_string())
                                                .on_click(move |_, window, cx| {
                                                    on_add_custom_command(window, cx)
                                                }),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_color(colors.muted_foreground)
                                            .child(crate::t!("custom_command.help").to_string()),
                                    ),
                            )
                            .child({
                                let retention = props.log_retention_days;
                                let summary = props.log_storage_summary;
                                let has_log_dir = props.has_log_directory;
                                let on_set_retention = callbacks.on_set_log_retention_days.clone();
                                let on_clear_logs = callbacks.on_clear_disk_logs.clone();
                                let on_open_dir = callbacks.on_open_log_directory.clone();
                                let retention_button =
                                    |id: &'static str, label: String, days: Option<u32>| {
                                        let selected = retention == days;
                                        let cb = on_set_retention.clone();
                                        Button::new(id)
                                            .label(label)
                                            .when(selected, |b| b.secondary())
                                            .when(!selected, |b| b.ghost())
                                            .selected(selected)
                                            .toggled(selected)
                                            .on_click(move |_, _, cx| cb(days, cx))
                                    };
                                v_flex()
                                    .id("settings-logs")
                                    .gap_3()
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(
                                                        crate::t!("settings.logs.title")
                                                            .to_string(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!("settings.logs.description")
                                                            .to_string(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!(
                                                            "settings.logs.summary",
                                                            files = summary.files,
                                                            size = format_bytes_human(
                                                                summary.total_bytes
                                                            )
                                                        )
                                                        .to_string(),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!("settings.logs.retention_label")
                                                            .to_string(),
                                                    ),
                                            )
                                            .child(h_flex().flex_wrap().gap_2().children([
                                                retention_button(
                                                    "settings-log-retention-7",
                                                    crate::t!("settings.logs.retention_7")
                                                        .to_string(),
                                                    Some(7),
                                                ),
                                                retention_button(
                                                    "settings-log-retention-30",
                                                    crate::t!("settings.logs.retention_30")
                                                        .to_string(),
                                                    Some(30),
                                                ),
                                                retention_button(
                                                    "settings-log-retention-90",
                                                    crate::t!("settings.logs.retention_90")
                                                        .to_string(),
                                                    Some(90),
                                                ),
                                                retention_button(
                                                    "settings-log-retention-forever",
                                                    crate::t!("settings.logs.retention_forever")
                                                        .to_string(),
                                                    None,
                                                ),
                                            ])),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                Button::new("settings-logs-clear")
                                                    .label(
                                                        crate::t!("settings.logs.clear")
                                                            .to_string(),
                                                    )
                                                    .disabled(
                                                        summary.files == 0
                                                            && summary.total_bytes == 0,
                                                    )
                                                    .on_click(move |_, _, cx| on_clear_logs(cx)),
                                            )
                                            .when(has_log_dir, |row| {
                                                row.child(
                                                    Button::new("settings-logs-open-dir")
                                                        .ghost()
                                                        .label(
                                                            crate::t!("settings.logs.open_folder")
                                                                .to_string(),
                                                        )
                                                        .on_click(move |_, _, cx| on_open_dir(cx)),
                                                )
                                            }),
                                    )
                            })
                            .child({
                                let on_reset = callbacks.on_reset_defaults.clone();
                                v_flex()
                                    .id("settings-reset-defaults")
                                    .gap_3()
                                    .pt_4()
                                    .border_t_1()
                                    .border_color(colors.border)
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(
                                                        crate::t!("settings.reset.title")
                                                            .to_string(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!("settings.reset.description")
                                                            .to_string(),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex().child(
                                            Button::new("settings-reset-defaults-button")
                                                .danger()
                                                .label(
                                                    crate::t!("settings.reset.action").to_string(),
                                                )
                                                .on_click(move |_, window, cx| {
                                                    let on_reset = on_reset.clone();
                                                    window.open_dialog(cx, move |dialog, _, _| {
                                                        let on_reset = on_reset.clone();
                                                        dialog
                                                            .title(
                                                                crate::t!(
                                                                    "settings.reset.confirm_title"
                                                                )
                                                                .to_string(),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .child(
                                                                        crate::t!(
                                                                            "settings.reset.confirm_body"
                                                                        )
                                                                        .to_string(),
                                                                    ),
                                                            )
                                                            .footer(
                                                                DialogFooter::new()
                                                                    .child(
                                                                        DialogClose::new()
                                                                            .trigger(|button| {
                                                                                button.label(
                                                                                    crate::t!(
                                                                                        "common.cancel"
                                                                                    )
                                                                                    .to_string(),
                                                                                )
                                                                            }),
                                                                    )
                                                                    .child(
                                                                        DialogAction::new().child(
                                                                            Button::new(
                                                                                "settings-reset-confirm",
                                                                            )
                                                                            .danger()
                                                                            .label(
                                                                                crate::t!(
                                                                                    "settings.reset.action"
                                                                                )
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
                                        ),
                                    )
                            }),
                    )
                }),
        )
}
