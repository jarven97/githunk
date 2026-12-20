use super::*;
use gpui_kit::Pixels;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::group_box::GroupBoxVariant;
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage, Settings};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{ElementId, FontWeight, div, px};

#[allow(clippy::too_many_arguments)]
pub(super) fn build_keymap_and_plugin_pages(
    props: SettingsProps<'_>,
    callbacks: SettingsCallbacks,
    sidebar_width: Pixels,
    general_page: SettingPage,
    repository_page: SettingPage,
    pet_page: SettingPage,
    activity_page: SettingPage,
) -> Settings {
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

    settings_widget
}
