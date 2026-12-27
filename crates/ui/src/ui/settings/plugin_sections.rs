use std::collections::HashMap;

use githunk_plugin_api::{SettingFieldKind, SettingsPlacement, SettingsSectionSpec};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{ElementId, FontWeight, div, px};

use super::{SettingsCallbacks, SettingsProps};

pub(super) fn append_plugin_groups(
    mut page: SettingPage,
    placement: SettingsPlacement,
    props: &SettingsProps<'_>,
    callbacks: &SettingsCallbacks,
) -> SettingPage {
    let mut matching: Vec<(usize, &SettingsSectionSpec)> = props
        .plugin_settings_sections
        .iter()
        .enumerate()
        .filter(|(_, section)| section.placement == placement)
        .collect();
    matching.sort_by_key(|(ix, section)| (section.order, *ix));

    let locale = rust_i18n::locale().to_string();
    for (_, section) in matching {
        page = page.group(build_plugin_group(section, &locale, props, callbacks));
    }
    page
}

/// Builds a Settings group for toggleable modules that do not contribute a
/// dedicated top-level `SettingsPlacement::Page`, ensuring every toggleable
/// plugin exposes an enable/disable switch in Settings.
pub(super) fn build_standalone_modules_group(
    props: &SettingsProps<'_>,
    callbacks: &SettingsCallbacks,
) -> Option<SettingGroup> {
    let mut covered_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for section in props.plugin_settings_sections {
        if let SettingsPlacement::Page { id, .. } = &section.placement {
            covered_ids.insert(id.as_str());
            covered_ids.insert(section.plugin_id);
        }
    }
    let standalone: Vec<_> = props
        .plugins
        .iter()
        .filter(|item| item.toggleable && !covered_ids.contains(item.id))
        .collect();
    if standalone.is_empty() {
        return None;
    }

    let mut group = SettingGroup::new()
        .title(crate::t!("settings.modules.title").to_string())
        .description(crate::t!("settings.modules.description").to_string());
    for item in standalone {
        let pid = item.id.to_owned();
        let name = item.name.clone();
        let version = item.version;
        let enabled = item.enabled;
        let on_toggle = callbacks.on_set_plugin_enabled.clone();
        group = group.item(
            SettingItem::render(move |_, _, cx| {
                let colors = cx.theme().colors;
                let pid_cb = pid.clone();
                let on_toggle = on_toggle.clone();
                h_flex()
                    .id(ElementId::Name(format!("settings-module-row-{pid}").into()))
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        v_flex()
                            .gap_0p5()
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
                            ),
                    )
                    .child(
                        Switch::new(ElementId::Name(
                            format!("settings-module-toggle-{pid}").into(),
                        ))
                        .checked(enabled)
                        .on_click(move |next, _, cx| {
                            if let Some(cb) = &on_toggle {
                                cb(pid_cb.clone(), *next, cx);
                            }
                        }),
                    )
                    .into_any_element()
            })
            .keywords([item.name.clone(), item.id.to_owned()]),
        );
    }
    Some(group)
}

/// Builds native top-level sidebar pages contributed by plugins via
/// [`SettingsPlacement::Page`], grouping sections with the same `page.id` into
/// one page ordered by `section.order`.
pub(super) fn build_plugin_pages(
    props: &SettingsProps<'_>,
    callbacks: &SettingsCallbacks,
) -> Vec<SettingPage> {
    struct PageMeta<'a> {
        title: String,
        description: Option<String>,
        icon: Option<AssetIconName>,
        sections: Vec<(usize, &'a SettingsSectionSpec)>,
    }

    let locale = rust_i18n::locale().to_string();
    let mut page_order: Vec<String> = Vec::new();
    let mut page_meta: HashMap<String, PageMeta<'_>> = HashMap::new();

    for (ix, section) in props.plugin_settings_sections.iter().enumerate() {
        let SettingsPlacement::Page {
            id,
            title,
            description,
            icon,
        } = &section.placement
        else {
            continue;
        };
        if !page_meta.contains_key(id) {
            page_order.push(id.clone());
            page_meta.insert(
                id.clone(),
                PageMeta {
                    title: title.resolve(&locale).to_owned(),
                    description: description.as_ref().map(|d| d.resolve(&locale).to_owned()),
                    icon: *icon,
                    sections: Vec::new(),
                },
            );
        }
        if let Some(entry) = page_meta.get_mut(id) {
            entry.sections.push((ix, section));
        }
    }

    let mut pages = Vec::with_capacity(page_order.len());
    for id in page_order {
        let Some(PageMeta {
            title,
            description,
            icon,
            mut sections,
        }) = page_meta.remove(&id)
        else {
            continue;
        };
        sections.sort_by_key(|(ix, section)| (section.order, *ix));
        let mut page = SettingPage::new(title.clone())
            .default_open(true)
            .resettable(false);
        if let Some(desc) = description {
            page = page.description(desc);
        }
        if let Some(icon_name) = icon {
            page = page.icon(Icon::new(icon_name));
        }

        // Optional feature modules manage their own enable switch directly inside
        // their injected settings page so the Settings UI never exposes "Plugins".
        let toggle_item = props
            .plugins
            .iter()
            .find(|item| item.id == id && item.toggleable)
            .or_else(|| {
                sections.first().and_then(|(_, s)| {
                    props
                        .plugins
                        .iter()
                        .find(|item| item.id == s.plugin_id && item.toggleable)
                })
            });
        let page_enabled = toggle_item.is_none_or(|item| item.enabled);
        if let Some(item) = toggle_item {
            let is_zh = locale.to_ascii_lowercase().starts_with("zh");
            let pid = item.id.to_owned();
            let enabled = item.enabled;
            let toggle_label = if is_zh {
                format!("启用{title}")
            } else {
                format!("Enable {title}")
            };
            let on_toggle = callbacks.on_set_plugin_enabled.clone();
            let mut toggle_group = SettingGroup::new().item(
                SettingItem::render(move |_, _, cx| {
                    let colors = cx.theme().colors;
                    let pid_cb = pid.clone();
                    let on_toggle = on_toggle.clone();
                    h_flex()
                        .id(ElementId::Name(
                            format!("settings-feature-row-{pid}").into(),
                        ))
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(colors.foreground)
                                .child(toggle_label.clone()),
                        )
                        .child(
                            Switch::new(ElementId::Name(
                                format!("settings-feature-toggle-{pid}").into(),
                            ))
                            .checked(enabled)
                            .on_click(move |next, _, cx| {
                                if let Some(cb) = &on_toggle {
                                    cb(pid_cb.clone(), *next, cx);
                                }
                            }),
                        )
                        .into_any_element()
                })
                .keywords([title.clone()]),
            );
            if !page_enabled {
                toggle_group = toggle_group.pb_12();
            }
            page = page.group(toggle_group);
        }

        if page_enabled {
            if let Some(headers) = props.plugin_settings_page_headers.get(&id)
                && !headers.is_empty()
            {
                let mut header_group = SettingGroup::new();
                for renderer in headers {
                    let renderer = renderer.clone();
                    header_group = header_group.item(SettingItem::render(move |_, window, cx| {
                        renderer(window, cx).unwrap_or_else(|| div().into_any_element())
                    }));
                }
                page = page.group(header_group);
            }
            let last_ix = sections.len().saturating_sub(1);
            for (pos, (_, section)) in sections.into_iter().enumerate() {
                let mut group = build_plugin_group(section, &locale, props, callbacks);
                if pos == last_ix {
                    group = group.pb_12();
                }
                page = page.group(group);
            }
        }
        pages.push(page);
    }
    pages
}

fn build_plugin_group(
    section: &SettingsSectionSpec,
    locale: &str,
    props: &SettingsProps<'_>,
    callbacks: &SettingsCallbacks,
) -> SettingGroup {
    let mut group = SettingGroup::new().title(section.title.resolve(locale).to_owned());
    if let Some(desc) = &section.description {
        group = group.description(desc.resolve(locale).to_owned());
    }
    let plugin_values = props
        .plugin_settings_values
        .get(section.plugin_id)
        .and_then(|v| v.as_object());

    for field in &section.fields {
        let plugin_id = section.plugin_id.to_owned();
        let key = field.key.clone();
        let label = field.label.resolve(locale).to_owned();
        let description = field
            .description
            .as_ref()
            .map(|d| d.resolve(locale).to_owned())
            .unwrap_or_default();
        let current_val = plugin_values.and_then(|map| map.get(&field.key)).cloned();
        let kind = field.kind.clone();
        let locale_owned = locale.to_owned();
        let on_set = callbacks.on_set_plugin_setting.clone();
        let text_input = props
            .plugin_text_inputs
            .get(&(plugin_id.clone(), key.clone()))
            .cloned();
        let textarea_input = props
            .plugin_textarea_inputs
            .get(&(plugin_id.clone(), key.clone()))
            .cloned();

        let mut keywords = section.title.all_texts();
        keywords.extend(field.label.all_texts());
        if let Some(desc) = &field.description {
            keywords.extend(desc.all_texts());
        }
        if let SettingFieldKind::Select { options, .. } = &field.kind {
            for opt in options {
                keywords.extend(opt.label.all_texts());
            }
        }
        keywords.push(plugin_id.clone());
        keywords.push(key.clone());

        let is_stacked_field = matches!(
            field.kind,
            SettingFieldKind::TextArea { .. } | SettingFieldKind::Directory { .. }
        );

        group = group.item(
            SettingItem::render(move |_, _, cx| {
                let colors = cx.theme();
                let control: gpui_kit::AnyElement = match &kind {
                    SettingFieldKind::Bool { default } => {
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
                                cb(pid.clone(), k.clone(), serde_json::Value::Bool(*next), cx);
                            }
                        })
                        .into_any_element()
                    }
                    SettingFieldKind::Select { default, options } => {
                        let selected = current_val
                            .as_ref()
                            .and_then(|v| {
                                v.as_str()
                                    .map(str::to_owned)
                                    .or_else(|| v.as_u64().map(|n| n.to_string()))
                            })
                            .unwrap_or_else(|| default.clone());
                        let mut row = h_flex().gap_1().flex_wrap();
                        for opt in options {
                            let is_active = opt.value == selected;
                            let on_set = on_set.clone();
                            let pid = plugin_id.clone();
                            let k = key.clone();
                            let val = opt.value.clone();
                            let mut btn = Button::new(ElementId::Name(
                                format!("plugin-setting-select-{pid}-{k}-{}", opt.value).into(),
                            ))
                            .small()
                            .label(opt.label.resolve(&locale_owned).to_owned());
                            btn = if is_active {
                                btn.secondary()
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
                    SettingFieldKind::Number { default, min, max } => {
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
                                    format!("plugin-setting-num-dec-{plugin_id}-{key}").into(),
                                ))
                                .xsmall()
                                .ghost()
                                .label("-")
                                .accessibility_label(format!("Decrease {key}"))
                                .disabled(!can_dec)
                                .on_click(move |_, _, cx| {
                                    if let Some(cb) = &on_set_dec
                                        && let Some(num) = serde_json::Number::from_f64(dec_val)
                                    {
                                        cb(
                                            pid_dec.clone(),
                                            k_dec.clone(),
                                            serde_json::Value::Number(num),
                                            cx,
                                        );
                                    }
                                }),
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
                                    format!("plugin-setting-num-inc-{plugin_id}-{key}").into(),
                                ))
                                .xsmall()
                                .ghost()
                                .label("+")
                                .accessibility_label(format!("Increase {key}"))
                                .disabled(!can_inc)
                                .on_click(move |_, _, cx| {
                                    if let Some(cb) = &on_set_inc
                                        && let Some(num) = serde_json::Number::from_f64(inc_val)
                                    {
                                        cb(
                                            pid_inc.clone(),
                                            k_inc.clone(),
                                            serde_json::Value::Number(num),
                                            cx,
                                        );
                                    }
                                }),
                            )
                            .into_any_element()
                    }
                    SettingFieldKind::String { default, .. } => {
                        if let Some(input_state) = &text_input {
                            Input::new(input_state)
                                .id(ElementId::Name(
                                    format!("plugin-setting-str-{plugin_id}-{key}").into(),
                                ))
                                .aria_label(label.clone())
                                .w(px(260.0))
                                .into_any_element()
                        } else {
                            let text = current_val
                                .as_ref()
                                .and_then(|v| v.as_str())
                                .unwrap_or(default.as_str())
                                .to_owned();
                            Tag::secondary().child(text).into_any_element()
                        }
                    }
                    SettingFieldKind::TextArea { default, rows, .. } => {
                        if let Some(ta_state) = &textarea_input {
                            let height = px((*rows).clamp(2, 16) as f32 * 20.0 + 16.0);
                            div()
                                .id(ElementId::Name(
                                    format!("plugin-setting-textarea-{plugin_id}-{key}").into(),
                                ))
                                .w_full()
                                .child(
                                    Textarea::new(ta_state)
                                        .w_full()
                                        .h(height)
                                        .font_family(colors.mono_font_family.clone())
                                        .text_xs(),
                                )
                                .into_any_element()
                        } else {
                            let text = current_val
                                .as_ref()
                                .and_then(|v| v.as_str())
                                .unwrap_or(default.as_str())
                                .to_owned();
                            div()
                                .w_full()
                                .p_2()
                                .rounded_md()
                                .bg(colors.secondary)
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(text)
                                .into_any_element()
                        }
                    }
                    SettingFieldKind::Secret { .. } => {
                        Tag::secondary().child("••••••").into_any_element()
                    }
                    SettingFieldKind::Directory { default, .. } => {
                        let current_str = current_val
                            .as_ref()
                            .and_then(|v| v.as_str())
                            .unwrap_or(default.as_str())
                            .to_owned();
                        let on_set_browse = on_set.clone();
                        let pid_browse = plugin_id.clone();
                        let k_browse = key.clone();
                        let input_for_browse = text_input.clone();
                        let on_set_clear = on_set.clone();
                        let pid_clear = plugin_id.clone();
                        let k_clear = key.clone();
                        let input_for_clear = text_input.clone();
                        let field_control: gpui_kit::AnyElement =
                            if let Some(input_state) = &text_input {
                                Input::new(input_state)
                                    .id(ElementId::Name(
                                        format!("plugin-setting-dir-{plugin_id}-{key}").into(),
                                    ))
                                    .aria_label(label.clone())
                                    .w_full()
                                    .into_any_element()
                            } else {
                                Tag::secondary()
                                    .child(if current_str.is_empty() {
                                        "Default".to_owned()
                                    } else {
                                        current_str.clone()
                                    })
                                    .into_any_element()
                            };
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(field_control))
                            .child(
                                Button::new(ElementId::Name(
                                    format!("plugin-setting-dir-browse-{plugin_id}-{key}").into(),
                                ))
                                .secondary()
                                .label(crate::t!("repo_dialog.browse").to_string())
                                .on_click(move |_, window, cx| {
                                    let paths = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                                        files: false,
                                        directories: true,
                                        multiple: false,
                                        prompt: None,
                                    });
                                    let on_set_cb = on_set_browse.clone();
                                    let pid = pid_browse.clone();
                                    let key = k_browse.clone();
                                    let input = input_for_browse.clone();
                                    let window_handle = window.window_handle();
                                    cx.spawn(async move |cx| {
                                        let Ok(Ok(Some(selected))) = paths.await else {
                                            return;
                                        };
                                        let Some(path) = selected.into_iter().next() else {
                                            return;
                                        };
                                        let path_str = path.to_string_lossy().to_string();
                                        let _ = window_handle.update(cx, |_, window, cx| {
                                            if let Some(input) = input.as_ref() {
                                                input.update(cx, |state, cx| {
                                                    state.set_value(path_str.clone(), window, cx);
                                                });
                                            }
                                            if let Some(cb) = &on_set_cb {
                                                cb(
                                                    pid.clone(),
                                                    key.clone(),
                                                    serde_json::Value::String(path_str.clone()),
                                                    cx,
                                                );
                                            }
                                        });
                                    })
                                    .detach();
                                }),
                            )
                            .when(!current_str.is_empty(), |row| {
                                row.child(
                                    Button::new(ElementId::Name(
                                        format!("plugin-setting-dir-clear-{plugin_id}-{key}")
                                            .into(),
                                    ))
                                    .ghost()
                                    .icon(Icon::new(AssetIconName::Close))
                                    .on_click(
                                        move |_, window, cx| {
                                            if let Some(input) = input_for_clear.as_ref() {
                                                input.update(cx, |state, cx| {
                                                    state.set_value("", window, cx);
                                                });
                                            }
                                            if let Some(cb) = &on_set_clear {
                                                cb(
                                                    pid_clear.clone(),
                                                    k_clear.clone(),
                                                    serde_json::Value::String(String::new()),
                                                    cx,
                                                );
                                            }
                                        },
                                    ),
                                )
                            })
                            .into_any_element()
                    }
                };

                if is_stacked_field {
                    v_flex()
                        .w_full()
                        .gap_2()
                        .child(
                            v_flex()
                                .w_full()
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
                        .into_any_element()
                } else {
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
                        .child(div().flex_shrink_0().child(control))
                        .into_any_element()
                }
            })
            .keywords(keywords),
        );
    }
    group
}
