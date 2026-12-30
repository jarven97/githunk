use super::*;

use crate::settings::LanguagePreference;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{FontWeight, div, px};

pub(super) fn build_general_and_repo_pages(
    props: &mut SettingsProps<'_>,
    callbacks: &mut SettingsCallbacks,
    current_language: LanguagePreference,
) -> (SettingPage, SettingPage) {
    let general_page = build_general_page(props, callbacks, current_language);
    let repository_page = super::repo_page::build_repository_page(props, callbacks);
    (general_page, repository_page)
}

fn build_general_page(
    props: &mut SettingsProps<'_>,
    callbacks: &mut SettingsCallbacks,
    current_language: LanguagePreference,
) -> SettingPage {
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
                            .min_h(px(32.0))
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
                                        crate::keymap::kbd_keycaps_for_binding(hk)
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
                                        .icon(Icon::new(AssetIconName::X))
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

    let layout_group = {
        let layout = props.layout;
        let on_tab_top = callbacks.layout.on_set_tab_bar_placement.clone();
        let on_tab_standalone = callbacks.layout.on_set_tab_bar_placement.clone();
        let on_tab_embedded = callbacks.layout.on_set_tab_bar_placement.clone();
        let on_side_left = callbacks.layout.on_set_standalone_tab_bar_side.clone();
        let on_side_right = callbacks.layout.on_set_standalone_tab_bar_side.clone();
        let on_nav_left = callbacks.layout.on_set_sidebar_placement.clone();
        let on_nav_right = callbacks.layout.on_set_sidebar_placement.clone();
        let on_hover_open = callbacks.layout.on_set_nav_sidebar_hover_open.clone();
        SettingGroup::new()
            .title(crate::t!("settings.layout.title").to_string())
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let on_top = on_tab_top.clone();
                    let on_standalone = on_tab_standalone.clone();
                    let on_embedded = on_tab_embedded.clone();
                    setting_row(
                        "settings-layout-tab-bar-row",
                        crate::t!("layout.tab_bar_placement").to_string(),
                        None,
                        h_flex()
                            .gap_1p5()
                            .child(
                                Button::new("settings-tab-bar-top")
                                    .label(crate::t!("layout.tab_bar_top").to_string())
                                    .when(layout.tab_bar_placement == TabBarPlacement::Top, |b| {
                                        b.secondary().selected(true)
                                    })
                                    .when(layout.tab_bar_placement != TabBarPlacement::Top, |b| {
                                        b.ghost()
                                    })
                                    .on_click(move |_, window, cx| {
                                        on_top(TabBarPlacement::Top, window, cx)
                                    }),
                            )
                            .child(
                                Button::new("settings-tab-bar-standalone")
                                    .label(crate::t!("layout.tab_bar_standalone").to_string())
                                    .when(
                                        layout.tab_bar_placement
                                            == TabBarPlacement::SidebarStandalone,
                                        |b| b.secondary().selected(true),
                                    )
                                    .when(
                                        layout.tab_bar_placement
                                            != TabBarPlacement::SidebarStandalone,
                                        |b| b.ghost(),
                                    )
                                    .on_click(move |_, window, cx| {
                                        on_standalone(
                                            TabBarPlacement::SidebarStandalone,
                                            window,
                                            cx,
                                        )
                                    }),
                            )
                            .child(
                                Button::new("settings-tab-bar-embedded")
                                    .label(crate::t!("layout.tab_bar_embedded").to_string())
                                    .when(
                                        layout.tab_bar_placement
                                            == TabBarPlacement::SidebarEmbedded,
                                        |b| b.secondary().selected(true),
                                    )
                                    .when(
                                        layout.tab_bar_placement
                                            != TabBarPlacement::SidebarEmbedded,
                                        |b| b.ghost(),
                                    )
                                    .on_click(move |_, window, cx| {
                                        on_embedded(TabBarPlacement::SidebarEmbedded, window, cx)
                                    }),
                            ),
                        colors,
                    )
                })
                .keywords([
                    crate::t!("settings.layout.title").to_string(),
                    crate::t!("layout.tab_bar_placement").to_string(),
                    "tabs".to_owned(),
                    "vertical".to_owned(),
                    "sidebar".to_owned(),
                    "embedded".to_owned(),
                    "标签栏".to_owned(),
                    "垂直标签".to_owned(),
                    "嵌入".to_owned(),
                    "布局".to_owned(),
                ]),
            )
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let on_left = on_side_left.clone();
                    let on_right = on_side_right.clone();
                    let is_standalone = layout.tab_bar_placement.is_standalone();
                    setting_row(
                        "settings-layout-standalone-side-row",
                        crate::t!("layout.standalone_side").to_string(),
                        None,
                        h_flex()
                            .gap_1p5()
                            .child(
                                Button::new("settings-standalone-side-left")
                                    .disabled(!is_standalone)
                                    .label(crate::t!("layout.side_left").to_string())
                                    .when(
                                        layout.standalone_tab_bar_side
                                            == crate::settings::StandaloneTabBarSide::Left,
                                        |b| b.secondary().selected(true),
                                    )
                                    .when(
                                        layout.standalone_tab_bar_side
                                            != crate::settings::StandaloneTabBarSide::Left,
                                        |b| b.ghost(),
                                    )
                                    .on_click(move |_, _, cx| {
                                        on_left(crate::settings::StandaloneTabBarSide::Left, cx)
                                    }),
                            )
                            .child(
                                Button::new("settings-standalone-side-right")
                                    .disabled(!is_standalone)
                                    .label(crate::t!("layout.side_right").to_string())
                                    .when(
                                        layout.standalone_tab_bar_side
                                            == crate::settings::StandaloneTabBarSide::Right,
                                        |b| b.secondary().selected(true),
                                    )
                                    .when(
                                        layout.standalone_tab_bar_side
                                            != crate::settings::StandaloneTabBarSide::Right,
                                        |b| b.ghost(),
                                    )
                                    .on_click(move |_, _, cx| {
                                        on_right(crate::settings::StandaloneTabBarSide::Right, cx)
                                    }),
                            ),
                        colors,
                    )
                })
                .keywords([
                    crate::t!("layout.standalone_side").to_string(),
                    "left".to_owned(),
                    "right".to_owned(),
                    "standalone".to_owned(),
                    "左侧".to_owned(),
                    "右侧".to_owned(),
                    "独立侧栏".to_owned(),
                ]),
            )
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let on_left = on_nav_left.clone();
                    let on_right = on_nav_right.clone();
                    setting_row(
                        "settings-layout-sidebar-placement-row",
                        crate::t!("layout.sidebar_placement").to_string(),
                        None,
                        h_flex()
                            .gap_1p5()
                            .child(
                                Button::new("settings-sidebar-nav-left")
                                    .label(crate::t!("layout.sidebar_nav_left").to_string())
                                    .when(
                                        layout.sidebar_placement == SidebarPlacement::NavLeft,
                                        |b| b.secondary().selected(true),
                                    )
                                    .when(
                                        layout.sidebar_placement != SidebarPlacement::NavLeft,
                                        |b| b.ghost(),
                                    )
                                    .on_click(move |_, window, cx| {
                                        on_left(SidebarPlacement::NavLeft, window, cx)
                                    }),
                            )
                            .child(
                                Button::new("settings-sidebar-nav-right")
                                    .label(crate::t!("layout.sidebar_nav_right").to_string())
                                    .when(
                                        layout.sidebar_placement == SidebarPlacement::NavRight,
                                        |b| b.secondary().selected(true),
                                    )
                                    .when(
                                        layout.sidebar_placement != SidebarPlacement::NavRight,
                                        |b| b.ghost(),
                                    )
                                    .on_click(move |_, window, cx| {
                                        on_right(SidebarPlacement::NavRight, window, cx)
                                    }),
                            ),
                        colors,
                    )
                })
                .keywords([
                    crate::t!("layout.sidebar_placement").to_string(),
                    "swap".to_owned(),
                    "left".to_owned(),
                    "right".to_owned(),
                    "inspector".to_owned(),
                    "交换".to_owned(),
                    "侧边栏".to_owned(),
                ]),
            )
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let on_hover = on_hover_open.clone();
                    setting_row(
                        "settings-layout-hover-open-row",
                        crate::t!("layout.hover_open").to_string(),
                        Some(crate::t!("layout.hover_open_hint").to_string()),
                        Switch::new("settings-layout-hover-open")
                            .checked(layout.nav_sidebar_hover_open)
                            .on_click(move |checked, _, cx| on_hover(*checked, cx)),
                        colors,
                    )
                })
                .keywords([
                    crate::t!("layout.hover_open").to_string(),
                    "hover".to_owned(),
                    "peek".to_owned(),
                    "悬停".to_owned(),
                    "自动弹出".to_owned(),
                ]),
            )
    };

    let mut general_page = SettingPage::new(crate::t!("settings.general").to_string())
        .icon(Icon::new(AssetIconName::Settings))
        .default_open(true)
        .resettable(false)
        .group(layout_group)
        .group(language_group);
    if let Some(group) = startup_group {
        general_page = general_page.group(group);
    }
    if let Some(group) = cli_group {
        general_page = general_page.group(group);
    }
    if let Some(group) = super::plugin_sections::build_standalone_modules_group(props, callbacks) {
        general_page = general_page.group(group);
    }
    super::plugin_sections::append_plugin_groups(
        general_page,
        githunk_plugin_api::SettingsPlacement::General,
        props,
        callbacks,
    )
}
