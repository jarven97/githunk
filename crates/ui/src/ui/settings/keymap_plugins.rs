use super::*;
use gpui_kit::Pixels;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::group_box::GroupBoxVariant;
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage, Settings};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{ElementId, FontWeight, div, px};

#[allow(clippy::too_many_arguments)]
fn build_shortcut_row(
    action_id: String,
    action_label: String,
    cat_title: String,
    primary_keystroke: Option<String>,
    is_customized: bool,
    is_recording: bool,
    conflict_labels: Vec<String>,
    callbacks: &SettingsCallbacks,
) -> SettingItem {
    let on_start = callbacks.on_start_record_keymap.clone();
    let on_cancel = callbacks.on_cancel_record_keymap.clone();
    let on_unbind = callbacks.on_unbind_keymap.clone();
    let on_reset = callbacks.on_reset_keymap_action.clone();
    let row_label = action_label.clone();
    let row_id = action_id.clone();
    let has_binding = primary_keystroke.is_some();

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
                                        format!("settings-keymap-input-box-{row_id}").into(),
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
                                        el.hover(|s| s.border_color(colors.primary.opacity(0.6)))
                                    })
                                    .child(
                                        h_flex()
                                            .id(ElementId::Name(
                                                format!("settings-keymap-record-{row_id}").into(),
                                            ))
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .px_2p5()
                                            .items_center()
                                            .cursor_pointer()
                                            .on_click(move |_, window, cx| {
                                                if !is_recording {
                                                    on_start(id_for_record.clone(), window, cx);
                                                }
                                            })
                                            .child(if is_recording {
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(colors.primary)
                                                    .child(
                                                        crate::t!("settings.keymap.recording")
                                                            .to_string(),
                                                    )
                                                    .into_any_element()
                                            } else if let Some(ref ks) = primary_keystroke {
                                                crate::keymap::kbd_keycaps_for_binding(ks)
                                            } else {
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!("settings.keymap.unbound")
                                                            .to_string(),
                                                    )
                                                    .into_any_element()
                                            }),
                                    )
                                    .when(is_recording || has_binding, |box_el| {
                                        box_el.child(
                                            Button::new(ElementId::Name(
                                                format!("settings-keymap-clear-{row_id}").into(),
                                            ))
                                            .ghost()
                                            .xsmall()
                                            .compact()
                                            .mr_1()
                                            .icon(Icon::new(AssetIconName::X).size_3())
                                            .tooltip(if is_recording {
                                                crate::t!("common.cancel").to_string()
                                            } else {
                                                crate::t!("settings.keymap.unbind").to_string()
                                            })
                                            .on_click(move |_, _, cx| {
                                                if is_recording {
                                                    on_cancel(cx);
                                                } else {
                                                    on_unbind(id_for_unbind.clone(), cx);
                                                }
                                            }),
                                        )
                                    }),
                            )
                            .when(is_customized, |row| {
                                row.child(
                                    Button::new(ElementId::Name(
                                        format!("settings-keymap-reset-{row_id}").into(),
                                    ))
                                    .small()
                                    .ghost()
                                    .compact()
                                    .icon(Icon::new(AssetIconName::RotateCcw).size_3p5())
                                    .tooltip(crate::t!("settings.keymap.reset").to_string())
                                    .on_click(move |_, _, cx| on_reset(id_for_reset.clone(), cx)),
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
        cat_title,
        action_id,
        "shortcut".to_owned(),
        "keymap".to_owned(),
        "快捷键".to_owned(),
    ])
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_keymap_and_plugin_pages(
    props: SettingsProps<'_>,
    callbacks: SettingsCallbacks,
    sidebar_width: Pixels,
    general_page: SettingPage,
    repository_page: SettingPage,
    activity_page: SettingPage,
) -> Settings {
    // ── Page: Shortcuts ──
    let locale = crate::i18n::current();
    let keymap_store = props.keymap.clone();
    let recording_action = props.recording_keymap_action.map(str::to_owned);
    let conflicts = keymap_store.detect_conflicts_with_plugins(props.plugin_shortcuts);
    let has_custom_keymaps = !keymap_store.bindings.is_empty();

    let resolve_conflict_label = |id: &str| -> Option<String> {
        if let Some(other) = crate::keymap::action_spec(id) {
            return Some(crate::t!(other.label_key).to_string());
        }
        props
            .plugin_shortcuts
            .iter()
            .find(|s| s.command_id == id)
            .map(|s| s.label.resolve(&locale).to_owned())
    };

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

    let mut plugin_groups: Vec<(String, Vec<&githunk_plugin_api::PluginShortcutSpec>)> = Vec::new();
    for spec in props.plugin_shortcuts {
        let cat = spec.category.resolve(&locale).to_owned();
        if let Some((_, list)) = plugin_groups.iter_mut().find(|(title, _)| *title == cat) {
            list.push(spec);
        } else {
            plugin_groups.push((cat, vec![spec]));
        }
    }

    let last_category = crate::keymap::ActionCategory::ALL.last().copied();
    let has_plugin_groups = !plugin_groups.is_empty();
    for category in crate::keymap::ActionCategory::ALL {
        let cat_title = crate::t!(category.label_key()).to_string();
        let mut group = SettingGroup::new().title(cat_title.clone());
        if !has_plugin_groups && Some(category) == last_category {
            group = group.pb_12();
        }
        for spec in crate::keymap::ACTION_REGISTRY
            .iter()
            .filter(|spec| spec.category == category)
        {
            let conflict_labels: Vec<String> = conflicts
                .get(spec.id)
                .map(|ids| {
                    ids.iter()
                        .filter_map(|id| resolve_conflict_label(id))
                        .collect()
                })
                .unwrap_or_default();
            group = group.item(build_shortcut_row(
                spec.id.to_owned(),
                crate::t!(spec.label_key).to_string(),
                cat_title.clone(),
                keymap_store.primary_keystroke(spec.id),
                keymap_store.is_customized(spec.id),
                recording_action.as_deref() == Some(spec.id),
                conflict_labels,
                &callbacks,
            ));
        }
        shortcuts_page = shortcuts_page.group(group);
    }

    let last_plugin_group_ix = plugin_groups.len().saturating_sub(1);
    for (ix, (cat_title, specs)) in plugin_groups.into_iter().enumerate() {
        let mut group = SettingGroup::new().title(cat_title.clone());
        if ix == last_plugin_group_ix {
            group = group.pb_12();
        }
        for spec in specs {
            let conflict_labels: Vec<String> = conflicts
                .get(&spec.command_id)
                .map(|ids| {
                    ids.iter()
                        .filter_map(|id| resolve_conflict_label(id))
                        .collect()
                })
                .unwrap_or_default();
            group = group.item(build_shortcut_row(
                spec.command_id.clone(),
                spec.label.resolve(&locale).to_owned(),
                cat_title.clone(),
                keymap_store.primary_plugin_shortcut_keystroke(spec),
                keymap_store.is_customized(&spec.command_id),
                recording_action.as_deref() == Some(spec.command_id.as_str()),
                conflict_labels,
                &callbacks,
            ));
        }
        shortcuts_page = shortcuts_page.group(group);
    }

    shortcuts_page = super::plugin_sections::append_plugin_groups(
        shortcuts_page,
        githunk_plugin_api::SettingsPlacement::Shortcuts,
        &props,
        &callbacks,
    );

    let plugin_pages = super::plugin_sections::build_plugin_pages(&props, &callbacks);
    let plugins_manager_page = build_plugins_manager_page(&props, &callbacks);

    let mut settings_widget = Settings::new("githunk-settings")
        .state(props.settings_state)
        .sidebar_width(sidebar_width)
        .sidebar_size_range(px(180.0)..px(320.0))
        .with_group_variant(GroupBoxVariant::Normal)
        .page(general_page)
        .page(repository_page)
        .page(activity_page)
        .page(plugins_manager_page);
    for page in plugin_pages {
        settings_widget = settings_widget.page(page);
    }
    settings_widget = settings_widget.page(shortcuts_page);

    settings_widget
}


fn build_plugins_manager_page(
    props: &SettingsProps<'_>,
    callbacks: &SettingsCallbacks,
) -> SettingPage {
    let is_zh = crate::i18n::current().to_ascii_lowercase().starts_with("zh");
    let title = if is_zh { "插件" } else { "Plugins" };
    let desc = if is_zh {
        "启用或停用可选插件。停用后将卸载其运行态视图、事件监听与后台任务。"
    } else {
        "Enable or disable optional plugins. Disabled plugins release their runtime views and event listeners."
    };

    let mut optional_group = SettingGroup::new().title(if is_zh {
        "可选插件"
    } else {
        "Optional Plugins"
    });
    let mut core_group = SettingGroup::new()
        .title(if is_zh {
            "核心内置"
        } else {
            "Core Built-in"
        })
        .pb_12();

    let mut has_optional = false;
    let mut has_core = false;

    for item in &props.plugins {
        let pid = item.id.to_owned();
        let name = item.name.clone();
        let version = item.version;
        let enabled = item.enabled;
        let toggleable = item.toggleable;
        let status_label = match &item.status {
            PluginManagerStatus::Active => if is_zh { "运行中" } else { "Active" }.to_owned(),
            PluginManagerStatus::Lazy => if is_zh { "按需加载" } else { "On demand" }.to_owned(),
            PluginManagerStatus::Disabled => if is_zh { "已停用" } else { "Disabled" }.to_owned(),
            PluginManagerStatus::Failed(err) => {
                if is_zh {
                    format!("异常: {err}")
                } else {
                    format!("Failed: {err}")
                }
            }
        };
        let status_is_active = matches!(item.status, PluginManagerStatus::Active | PluginManagerStatus::Lazy);
        let on_toggle = callbacks.on_set_plugin_enabled.clone();
        let keywords = vec![
            name.clone(),
            pid.clone(),
            "plugin".to_owned(),
            "plugins".to_owned(),
            "extension".to_owned(),
            "插件".to_owned(),
        ];

        let row_item = SettingItem::render(move |_, _, cx| {
            let colors = cx.theme().colors;
            let pid_cb = pid.clone();
            let on_toggle = on_toggle.clone();
            let control = if toggleable {
                gpui_kit::component::switch::Switch::new(ElementId::Name(
                    format!("settings-plugin-toggle-{pid}").into(),
                ))
                .checked(enabled)
                .on_click(move |next, _, cx| {
                    if let Some(cb) = &on_toggle {
                        cb(pid_cb.clone(), *next, cx);
                    }
                })
                .into_any_element()
            } else {
                Tag::secondary()
                    .small()
                    .child(if is_zh { "核心" } else { "Core" })
                    .into_any_element()
            };

            h_flex()
                .id(ElementId::Name(format!("settings-plugin-row-{pid}").into()))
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
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(name.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(format!("v{version}")),
                                )
                                .child(
                                    Tag::secondary()
                                        .small()
                                        .text_color(if status_is_active {
                                            colors.foreground
                                        } else {
                                            colors.muted_foreground
                                        })
                                        .child(status_label.clone()),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(pid.clone()),
                        ),
                )
                .child(div().flex_shrink_0().child(control))
                .into_any_element()
        })
        .keywords(keywords);

        if item.toggleable {
            has_optional = true;
            optional_group = optional_group.item(row_item);
        } else {
            has_core = true;
            core_group = core_group.item(row_item);
        }
    }

    let mut page = SettingPage::new(title)
        .description(desc)
        .icon(Icon::new(AssetIconName::LayoutDashboard))
        .default_open(true)
        .resettable(false);
    if has_optional {
        page = page.group(optional_group);
    }
    if has_core {
        page = page.group(core_group);
    }
    page
}
