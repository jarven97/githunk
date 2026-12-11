use crate::GitHunk;
use crate::settings::{LanguagePreference, ThemePreference};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{ElementId, FontWeight, div, rems};

fn custom_command_row(
    row: &crate::CustomCommandInput,
    app_entity: &gpui_kit::WeakEntity<GitHunk>,
) -> impl IntoElement {
    let id = row.id().to_string();
    let remove_id = id.clone();
    let remove_app = app_entity.clone();
    let field = |label: String,
                 state: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
                 key: &str| {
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
            row.name(),
            "name",
        ))
        .child(field(
            crate::t!("custom_command.program_label").to_string(),
            row.program(),
            "program",
        ))
        .child(field(
            crate::t!("custom_command.args_label").to_string(),
            row.args(),
            "args",
        ))
        .child(
            Button::new(ElementId::Name(
                format!("custom-command-remove-{id}").into(),
            ))
            .small()
            .ghost()
            .label(crate::t!("custom_command.remove").to_string())
            .on_click(move |_, _, cx| {
                remove_app
                    .update(cx, |app, cx| app.remove_custom_command(&remove_id, cx))
                    .ok();
            }),
        )
}

fn branch_grouping_rule_row(
    row: &crate::BranchGroupingRuleInput,
    position: usize,
    error: Option<&str>,
    danger: gpui_kit::Hsla,
    app_entity: &gpui_kit::WeakEntity<GitHunk>,
) -> impl IntoElement {
    let id = row.id().to_owned();
    let input_id = ElementId::Name(format!("branch-grouping-rule-{id}").into());
    let remove_id = ElementId::Name(format!("branch-grouping-remove-{id}").into());
    let error_id = ElementId::Name(format!("branch-grouping-error-{id}").into());
    let label = crate::t!(
        "settings.branch_grouping.rule_label",
        position = position + 1
    )
    .to_string();
    let remove_app = app_entity.clone();
    let remove_rule_id = id.clone();
    let input = Input::new(row.pattern())
        .id(input_id)
        .aria_label(label.clone())
        .small()
        .flex_1()
        .min_w_0()
        .when(error.is_some(), |input| input.border_color(danger));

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
                    .on_click(move |_, _, cx| {
                        remove_app
                            .update(cx, |app, cx| {
                                app.remove_branch_grouping_rule(&remove_rule_id, cx)
                            })
                            .ok();
                    }),
            ),
        )
        .when_some(error, |content, error| {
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
    app: &GitHunk,
    cx: &mut gpui_kit::Context<GitHunk>,
    window: &mut gpui_kit::Window,
) -> impl IntoElement {
    let colors = cx.theme().colors;
    let app_entity = cx.weak_entity();
    let current_theme = app.settings_form.settings.theme;
    let current_language = app.settings_form.settings.language;
    let sidebar_width = rems(12.).to_pixels(window.rem_size());
    let content_width = rems(44.).to_pixels(window.rem_size());

    let theme_button =
        |id: &'static str, label: String, preference: ThemePreference, selected: bool| {
            let app_entity = app_entity.clone();
            Button::new(id)
                .label(label)
                .small()
                .when(selected, |button| button.secondary())
                .when(!selected, |button| button.ghost())
                .selected(selected)
                .toggled(selected)
                .on_click(move |_, _, cx| {
                    app_entity
                        .update(cx, |app, cx| app.set_theme(preference, cx))
                        .ok();
                })
        };
    let language_button =
        |id: &'static str, label: String, preference: LanguagePreference, selected: bool| {
            let app_entity = app_entity.clone();
            Button::new(id)
                .label(label)
                .small()
                .when(selected, |button| button.secondary())
                .when(!selected, |button| button.ghost())
                .selected(selected)
                .toggled(selected)
                .on_click(move |_, window, cx| {
                    app_entity
                        .update(cx, |app, cx| app.set_language(preference, window, cx))
                        .ok();
                })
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
                                .when(
                                    !app.settings_form.branch_grouping_rule_inputs.is_empty(),
                                    |content| {
                                        content.child(
                                            v_flex().gap_3().children(
                                                app.settings_form
                                                    .branch_grouping_rule_inputs
                                                    .iter()
                                                    .enumerate()
                                                    .map(|(index, rule)| {
                                                        branch_grouping_rule_row(
                                                            rule,
                                                            index,
                                                            app.settings_form
                                                                .settings
                                                                .branch_grouping_separator
                                                                .error(rule.id()),
                                                            colors.danger,
                                                            &app_entity,
                                                        )
                                                    }),
                                            ),
                                        )
                                    },
                                )
                                .when(
                                    app.settings_form.branch_grouping_rule_inputs.is_empty(),
                                    |content| {
                                        content.child(
                                            div()
                                                .text_sm()
                                                .text_color(colors.muted_foreground)
                                                .child(
                                                    crate::t!("settings.branch_grouping.empty")
                                                        .to_string(),
                                                ),
                                        )
                                    },
                                )
                                .child(
                                    Button::new("branch-grouping-add-rule")
                                        .label(
                                            crate::t!("settings.branch_grouping.add_rule")
                                                .to_string(),
                                        )
                                        .on_click({
                                            let app_entity = app_entity.clone();
                                            move |_, window, cx| {
                                                app_entity
                                                    .update(cx, |app, cx| {
                                                        app.add_branch_grouping_rule(window, cx)
                                                    })
                                                    .ok();
                                            }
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
                                .when(
                                    !app.settings_form.custom_command_inputs.is_empty(),
                                    |content| {
                                        content.child(
                                            v_flex().gap_3().children(
                                                app.settings_form.custom_command_inputs.iter().map(
                                                    |row| custom_command_row(row, &app_entity),
                                                ),
                                            ),
                                        )
                                    },
                                )
                                .when(
                                    app.settings_form.custom_command_inputs.is_empty(),
                                    |content| {
                                        content.child(
                                            div()
                                                .text_sm()
                                                .text_color(colors.muted_foreground)
                                                .child(
                                                    crate::t!("custom_command.empty").to_string(),
                                                ),
                                        )
                                    },
                                )
                                .child(
                                    h_flex().gap_3().child(
                                        Button::new("custom-command-add")
                                            .label(crate::t!("custom_command.add").to_string())
                                            .on_click({
                                                let app_entity = app_entity.clone();
                                                move |_, window, cx| {
                                                    app_entity
                                                        .update(cx, |app, cx| {
                                                            app.add_custom_command(window, cx)
                                                        })
                                                        .ok();
                                                }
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
