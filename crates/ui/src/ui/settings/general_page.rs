use super::*;

use crate::settings::{LanguagePreference, ThemePreference};
use githunk_activity::format_bytes_human;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{FontWeight, div, px};

pub(super) fn build_general_and_repo_pages(
    props: &mut SettingsProps<'_>,
    callbacks: &mut SettingsCallbacks,
    current_theme: ThemePreference,
    current_language: LanguagePreference,
) -> (SettingPage, SettingPage) {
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

    let startup_group = props
        .startup
        .take()
        .zip(callbacks.startup.take())
        .map(|(st, cbs)| {
            let launch_at_login = st.launch_at_login;
            let silent_start = st.silent_start;
            let global_hotkey = st.global_hotkey.map(str::to_owned);
            let global_hotkey_error = st.global_hotkey_error.map(str::to_owned);
            let record_action_id = st.record_action_id;
            let is_recording_global_hotkey =
                props.recording_keymap_action == Some(record_action_id);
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
                                            .child(
                                                crate::t!("settings.keymap.recording").to_string(),
                                            )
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
                                    crate::t!("settings.startup.silent_start.description")
                                        .to_string(),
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
                                        crate::t!("settings.startup.global_hotkey.label")
                                            .to_string(),
                                        Some(
                                            crate::t!("settings.startup.global_hotkey.description")
                                                .to_string(),
                                        ),
                                        hotkey_box,
                                        colors,
                                    ))
                                    .when_some(global_hotkey_error.clone(), |col, err| {
                                        col.child(
                                            div().text_xs().text_color(colors.danger).child(err),
                                        )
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

    let cli_group = props
        .cli
        .take()
        .zip(callbacks.cli.take())
        .map(|(cli_props, cbs)| {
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
                        let (status_label, status_color, is_installed, can_install) = match &status
                        {
                            Some(CliInstallStatusView::Installed { target }) => (
                                crate::t!("settings.cli.status_installed", path = target)
                                    .to_string(),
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
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(status_color)
                                            .child(status_label),
                                    )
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
        .take()
        .zip(callbacks.branch_grouping.take())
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

    let logs_group = props
        .logs
        .take()
        .zip(callbacks.logs.take())
        .map(|(log_props, cbs)| {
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
                        let retention_button =
                            |id: &'static str, label: String, days: Option<u32>| {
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
                                                    .label(
                                                        crate::t!("settings.logs.clear")
                                                            .to_string(),
                                                    )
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

    (general_page, repository_page)
}
