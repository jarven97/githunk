use std::rc::Rc;

use crate::settings::{FontSizePreference, LanguagePreference, ThemePreference};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, h_flex, v_flex};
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

pub(crate) struct SettingsProps<'a> {
    pub(crate) current_theme: ThemePreference,
    pub(crate) current_font_size: FontSizePreference,
    pub(crate) current_language: LanguagePreference,
    pub(crate) branch_grouping_rules: Vec<BranchGroupingRuleRowProps<'a>>,
    pub(crate) custom_commands: Vec<CustomCommandRowProps<'a>>,
}

pub(crate) type SetThemeCallback = Rc<dyn Fn(ThemePreference, &mut App)>;
pub(crate) type SetFontSizeCallback = Rc<dyn Fn(FontSizePreference, &mut App)>;
pub(crate) type SetLanguageCallback = Rc<dyn Fn(LanguagePreference, &mut Window, &mut App)>;
pub(crate) type WindowActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type RemoveItemCallback = Rc<dyn Fn(String, &mut App)>;

pub(crate) struct SettingsCallbacks {
    pub(crate) on_set_theme: SetThemeCallback,
    pub(crate) on_set_font_size: SetFontSizeCallback,
    pub(crate) on_set_language: SetLanguageCallback,
    pub(crate) on_add_branch_rule: WindowActionCallback,
    pub(crate) on_remove_branch_rule: RemoveItemCallback,
    pub(crate) on_add_custom_command: WindowActionCallback,
    pub(crate) on_remove_custom_command: RemoveItemCallback,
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
            .small()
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
        .small()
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
                    .small()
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
                    .text_xs()
                    .text_color(danger)
                    .child(
                        crate::t!("settings.branch_grouping.invalid_regex", error = error)
                            .to_string(),
                    ),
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
    let current_theme = props.current_theme;
    let current_font_size = props.current_font_size;
    let current_language = props.current_language;
    let sidebar_width = rems(12.).to_pixels(window.rem_size());
    let content_width = rems(44.).to_pixels(window.rem_size());

    let theme_button =
        |id: &'static str, label: String, preference: ThemePreference, selected: bool| {
            let on_set_theme = callbacks.on_set_theme.clone();
            Button::new(id)
                .label(label)
                .small()
                .when(selected, |button| button.secondary())
                .when(!selected, |button| button.ghost())
                .selected(selected)
                .toggled(selected)
                .on_click(move |_, _, cx| on_set_theme(preference, cx))
        };
    let font_size_button =
        |id: &'static str, label: String, preference: FontSizePreference, selected: bool| {
            let on_set_font_size = callbacks.on_set_font_size.clone();
            Button::new(id)
                .label(label)
                .small()
                .when(selected, |button| button.secondary())
                .when(!selected, |button| button.ghost())
                .selected(selected)
                .toggled(selected)
                .on_click(move |_, _, cx| on_set_font_size(preference, cx))
        };
    let language_button =
        |id: &'static str, label: String, preference: LanguagePreference, selected: bool| {
            let on_set_language = callbacks.on_set_language.clone();
            Button::new(id)
                .label(label)
                .small()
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
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.muted_foreground)
                        .child(crate::t!("settings.title").to_string()),
                )
                .child(
                    Button::new("settings-general")
                        .label(crate::t!("settings.general").to_string())
                        .small()
                        .ghost()
                        .w_full()
                        .justify_start()
                        .selected(true),
                ),
        )
        .child(
            div()
                .id("settings-content")
                .flex_1()
                .min_w_0()
                .overflow_y_scrollbar()
                .p_6()
                .child(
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
                                            div().text_sm().font_weight(FontWeight::MEDIUM).child(
                                                crate::t!("settings.appearance").to_string(),
                                            ),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(colors.muted_foreground)
                                                .child(
                                                    crate::t!("settings.appearance.description")
                                                        .to_string(),
                                                ),
                                        ),
                                )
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
                                        .children(crate::themes::BUILTIN_THEMES.iter().map(
                                            |spec| {
                                                let selected = current_theme == spec.preference;
                                                let on_set_theme = callbacks.on_set_theme.clone();
                                                let preference = spec.preference;
                                                let bg = gpui_kit::component::Colorize::parse_hex(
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
                                                    .small()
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
                                .id("settings-font-size")
                                .gap_3()
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(crate::t!("settings.font_size").to_string()),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(colors.muted_foreground)
                                                .child(
                                                    crate::t!("settings.font_size.description")
                                                        .to_string(),
                                                ),
                                        ),
                                )
                                .child(h_flex().id("settings-font-size-options").gap_2().children([
                                    font_size_button(
                                        "settings-font-size-compact",
                                        crate::t!("settings.font_size.compact").to_string(),
                                        FontSizePreference::Compact,
                                        current_font_size == FontSizePreference::Compact,
                                    ),
                                    font_size_button(
                                        "settings-font-size-default",
                                        crate::t!("settings.font_size.default").to_string(),
                                        FontSizePreference::Default,
                                        current_font_size == FontSizePreference::Default,
                                    ),
                                    font_size_button(
                                        "settings-font-size-medium",
                                        crate::t!("settings.font_size.medium").to_string(),
                                        FontSizePreference::Medium,
                                        current_font_size == FontSizePreference::Medium,
                                    ),
                                    font_size_button(
                                        "settings-font-size-large",
                                        crate::t!("settings.font_size.large").to_string(),
                                        FontSizePreference::Large,
                                        current_font_size == FontSizePreference::Large,
                                    ),
                                ])),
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
                                                .child(crate::t!("settings.language").to_string()),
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
                                .child(h_flex().id("settings-language-options").gap_2().children(
                                    [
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
                                )),
                        )
                        .child(
                            v_flex()
                                .id("settings-branch-grouping")
                                .gap_3()
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .child(
                                            div().text_sm().font_weight(FontWeight::MEDIUM).child(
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
                                    content.child(v_flex().gap_3().children(
                                        props.branch_grouping_rules.into_iter().enumerate().map(
                                            move |(index, rule)| {
                                                branch_grouping_rule_row(
                                                    rule,
                                                    index,
                                                    colors.danger,
                                                    on_remove_branch_rule.clone(),
                                                )
                                            },
                                        ),
                                    ))
                                })
                                .when(!has_branch_rules, |content| {
                                    content.child(
                                        div().text_sm().text_color(colors.muted_foreground).child(
                                            crate::t!("settings.branch_grouping.empty").to_string(),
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
                                            div().text_sm().font_weight(FontWeight::MEDIUM).child(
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
                                            .child(crate::t!("custom_command.empty").to_string()),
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
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(crate::t!("custom_command.help").to_string()),
                                ),
                        ),
                ),
        )
}
