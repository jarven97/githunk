use super::*;

use githunk_activity::format_bytes_human;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::div;
use gpui_kit::prelude::*;

pub(super) fn build_repository_page(
    props: &mut SettingsProps<'_>,
    callbacks: &mut SettingsCallbacks,
) -> SettingPage {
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
    super::plugin_sections::append_plugin_groups(
        repository_page,
        githunk_plugin_api::SettingsPlacement::Repository,
        props,
        callbacks,
    )
}
