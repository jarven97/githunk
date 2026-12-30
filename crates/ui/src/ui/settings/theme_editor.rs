use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::color_picker::{ColorPickerState, ColorSelect};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ElementId, Entity, FontWeight, Window, div, px};

use super::WindowActionCallback;
use super::theme_editor_fields::{
    THEME_COLOR_FIELDS, ThemeEditorMode, ThemeFieldGroup, count_explicit_colors_in_group,
};

pub type SetThemeEditorModeCallback = Rc<dyn Fn(ThemeEditorMode, &mut Window, &mut App)>;
pub type SetThemeEditorDarkCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type ClearThemeColorFieldCallback = Rc<dyn Fn(&'static str, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct ThemeEditorViewProps {
    pub open: bool,
    pub editing_original_name: Option<String>,
    pub mode: ThemeEditorMode,
    pub is_dark: bool,
    pub dirty: bool,
    pub name_input: Option<Entity<InputState>>,
    pub json_input: Option<Entity<TextareaState>>,
    pub color_pickers: HashMap<&'static str, Entity<ColorPickerState>>,
    pub draft_colors: gpui_kit::component::ThemeConfigColors,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct ThemeEditorCallbacks {
    pub on_close: WindowActionCallback,
    pub on_set_mode: SetThemeEditorModeCallback,
    pub on_set_is_dark: SetThemeEditorDarkCallback,
    pub on_clear_field: ClearThemeColorFieldCallback,
    pub on_reset: WindowActionCallback,
    pub on_save: WindowActionCallback,
}

pub(super) fn build_theme_editor_page(
    props: ThemeEditorViewProps,
    callbacks: ThemeEditorCallbacks,
) -> SettingPage {
    let subtitle = match &props.editing_original_name {
        Some(name) => crate::t!("settings.theme_editor.editing_subtitle", name = name).to_string(),
        None => crate::t!("settings.theme_editor.new_subtitle").to_string(),
    };

    let mut page = SettingPage::new(crate::t!("settings.appearance").to_string())
        .icon(Icon::new(AssetIconName::Palette))
        .description(subtitle)
        .default_open(true)
        .resettable(false);

    // Header + Metadata + Mode Switcher
    let props_header = props.clone();
    let cbs_header = callbacks.clone();
    page = page.group(
        SettingGroup::new().item(SettingItem::render(move |_, _, cx| {
            let colors = cx.theme().colors;
            let on_close = cbs_header.on_close.clone();
            let on_reset = cbs_header.on_reset.clone();
            let on_save = cbs_header.on_save.clone();
            let on_set_dark_light = cbs_header.on_set_is_dark.clone();
            let on_set_dark_dark = cbs_header.on_set_is_dark.clone();
            let on_mode_visual = cbs_header.on_set_mode.clone();
            let on_mode_json = cbs_header.on_set_mode.clone();
            let is_dark = props_header.is_dark;
            let mode = props_header.mode;
            let dirty = props_header.dirty;

            v_flex()
                .id("theme-editor-header")
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            Button::new("theme-editor-back")
                                .ghost()
                                .icon(Icon::new(AssetIconName::ArrowLeft).size_3p5())
                                .label(crate::t!("settings.theme_editor.back").to_string())
                                .on_click(move |_, window, cx| on_close(window, cx)),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Button::new("theme-editor-reset")
                                        .ghost()
                                        .label(crate::t!("settings.theme_editor.reset").to_string())
                                        .disabled(!dirty)
                                        .on_click(move |_, window, cx| on_reset(window, cx)),
                                )
                                .child(
                                    Button::new("theme-editor-save")
                                        .primary()
                                        .label(
                                            crate::t!("settings.theme_editor.save_apply")
                                                .to_string(),
                                        )
                                        .on_click(move |_, window, cx| on_save(window, cx)),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .when_some(props_header.name_input.as_ref(), |row, input| {
                            row.child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(200.0))
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(colors.muted_foreground)
                                            .child(
                                                crate::t!("settings.theme_editor.name_label")
                                                    .to_string(),
                                            ),
                                    )
                                    .child(
                                        Input::new(input)
                                            .id("theme-editor-name-input")
                                            .aria_label(
                                                crate::t!("settings.theme_editor.name_label")
                                                    .to_string(),
                                            )
                                            .w_full(),
                                    ),
                            )
                        })
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.muted_foreground)
                                        .child(
                                            crate::t!("settings.theme_editor.base_mode_label")
                                                .to_string(),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .child(
                                            Button::new("theme-editor-mode-light")
                                                .when(!is_dark, |b| b.secondary().selected(true))
                                                .when(is_dark, |b| b.outline())
                                                .icon(Icon::new(AssetIconName::Sun).size_3p5())
                                                .label(
                                                    crate::t!("settings.theme.light").to_string(),
                                                )
                                                .on_click(move |_, window, cx| {
                                                    on_set_dark_light(false, window, cx)
                                                }),
                                        )
                                        .child(
                                            Button::new("theme-editor-mode-dark")
                                                .when(is_dark, |b| b.secondary().selected(true))
                                                .when(!is_dark, |b| b.outline())
                                                .icon(Icon::new(AssetIconName::Moon).size_3p5())
                                                .label(crate::t!("settings.theme.dark").to_string())
                                                .on_click(move |_, window, cx| {
                                                    on_set_dark_dark(true, window, cx)
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.muted_foreground)
                                        .child(
                                            crate::t!("settings.theme_editor.view_mode_label")
                                                .to_string(),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .child(
                                            Button::new("theme-editor-tab-visual")
                                                .when(mode == ThemeEditorMode::Visual, |b| {
                                                    b.primary()
                                                })
                                                .when(mode != ThemeEditorMode::Visual, |b| {
                                                    b.outline()
                                                })
                                                .label(
                                                    crate::t!("settings.theme_editor.tab_visual")
                                                        .to_string(),
                                                )
                                                .on_click(move |_, window, cx| {
                                                    on_mode_visual(
                                                        ThemeEditorMode::Visual,
                                                        window,
                                                        cx,
                                                    )
                                                }),
                                        )
                                        .child(
                                            Button::new("theme-editor-tab-json")
                                                .when(mode == ThemeEditorMode::Json, |b| {
                                                    b.primary()
                                                })
                                                .when(mode != ThemeEditorMode::Json, |b| {
                                                    b.outline()
                                                })
                                                .label(
                                                    crate::t!("settings.theme_editor.tab_json")
                                                        .to_string(),
                                                )
                                                .on_click(move |_, window, cx| {
                                                    on_mode_json(ThemeEditorMode::Json, window, cx)
                                                }),
                                        ),
                                ),
                        ),
                )
                .when_some(props_header.error.clone(), |col, err| {
                    col.child(
                        div()
                            .id("theme-editor-error")
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .border_1()
                            .border_color(colors.danger.opacity(0.45))
                            .bg(colors.danger.opacity(0.1))
                            .text_xs()
                            .text_color(colors.danger)
                            .child(err),
                    )
                })
        })),
    );

    match props.mode {
        ThemeEditorMode::Visual => {
            for (group_ix, &group) in ThemeFieldGroup::ALL.iter().enumerate() {
                let (explicit, total) = count_explicit_colors_in_group(&props.draft_colors, group);
                let group_title =
                    format!("{} ({explicit}/{total})", rust_i18n::t!(group.title_key()));
                let is_last = group_ix + 1 == ThemeFieldGroup::ALL.len();
                let mut sg = SettingGroup::new().title(group_title);
                if is_last {
                    sg = sg.pb_12();
                }

                for spec in THEME_COLOR_FIELDS.iter().filter(|s| s.group == group) {
                    let key = spec.key;
                    let label_key = spec.label_key;
                    let desc_key = spec.desc_key;
                    let explicit_hex = (spec.get)(&props.draft_colors)
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| s.to_string());
                    let picker_state = props.color_pickers.get(key).cloned();
                    let on_clear = callbacks.on_clear_field.clone();

                    sg = sg.item(SettingItem::render(move |_, _, cx| {
                        let theme = cx.theme();
                        let colors = theme.colors;
                        let mono_font = theme.mono_font_family.clone();
                        let is_explicit = explicit_hex.is_some();
                        let on_clear = on_clear.clone();
                        let label = rust_i18n::t!(label_key).to_string();
                        let desc = rust_i18n::t!(desc_key).to_string();

                        h_flex()
                            .id(ElementId::Name(format!("theme-editor-field-{key}").into()))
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
                                                    .child(label.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded(px(4.0))
                                                    .bg(colors.secondary)
                                                    .font_family(mono_font.clone())
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .child(key),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .child(desc),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_1p5()
                                    .when(!is_explicit, |row| {
                                        row.child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(px(4.0))
                                                .bg(colors.muted)
                                                .text_xs()
                                                .text_color(colors.muted_foreground)
                                                .child(
                                                    crate::t!("settings.theme_editor.auto_badge")
                                                        .to_string(),
                                                ),
                                        )
                                    })
                                    .when_some(picker_state.as_ref(), |row, state| {
                                        row.child(
                                            div().w(px(144.0)).child(
                                                ColorSelect::new(state)
                                                    .placeholder(
                                                        crate::t!(
                                                            "settings.theme_editor.auto_badge"
                                                        )
                                                        .to_string(),
                                                    )
                                                    .accessibility_label(label.clone())
                                                    .w_full(),
                                            ),
                                        )
                                    })
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("theme-editor-clear-{key}").into(),
                                        ))
                                        .ghost()
                                        .icon(Icon::new(AssetIconName::X).size_3p5())
                                        .tooltip(
                                            crate::t!("settings.theme_editor.clear_tooltip")
                                                .to_string(),
                                        )
                                        .disabled(!is_explicit)
                                        .on_click(move |_, window, cx| on_clear(key, window, cx)),
                                    ),
                            )
                    }));
                }

                page = page.group(sg);
            }
        }
        ThemeEditorMode::Json => {
            let json_input = props.json_input.clone();
            page =
                page.group(
                    SettingGroup::new()
                        .title(crate::t!("settings.theme_editor.json_group").to_string())
                        .pb_12()
                        .item(SettingItem::render(move |_, _, cx| {
                            let theme = cx.theme();
                            let colors = theme.colors;
                            let mono_font = theme.mono_font_family.clone();
                            v_flex()
                                .w_full()
                                .gap_2()
                                .child(div().text_xs().text_color(colors.muted_foreground).child(
                                    crate::t!("settings.theme_editor.json_hint").to_string(),
                                ))
                                .when_some(json_input.as_ref(), |col, input| {
                                    col.child(
                                        div()
                                            .w_full()
                                            .h(px(460.0))
                                            .font_family(mono_font)
                                            .child(Textarea::new(input).h_full()),
                                    )
                                })
                        })),
                );
        }
    }

    page
}
