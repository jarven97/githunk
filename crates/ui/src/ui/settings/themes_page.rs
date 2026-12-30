use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::combobox::Combobox;
use gpui_kit::component::input::NumberInput;
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ElementId, FontWeight, SharedString, Window, div, px};

use crate::settings::ThemePreference;
use crate::themes::{
    DiscoveredExternalTheme, ExternalThemeKind, ThemeService, theme_swatch_colors,
};

use super::theme_editor::{ThemeEditorCallbacks, ThemeEditorViewProps, build_theme_editor_page};
use super::{
    SetThemeCallback, SettingsCallbacks, SettingsProps, WindowActionCallback, setting_row,
};

pub type SetIconThemeCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type EditUserThemeCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type DeleteUserThemeCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type DeleteUserIconThemeCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type ImportDiscoveredThemeCallback = Rc<dyn Fn(DiscoveredExternalTheme, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct ThemeStudioProps {
    pub current_theme: ThemePreference,
    pub current_icon_theme_id: String,
    pub editor: ThemeEditorViewProps,
    pub discovered_themes: Vec<DiscoveredExternalTheme>,
    pub can_scan_local: bool,
    pub scanning_local: bool,
    pub external_error: Option<String>,
}

#[derive(Clone)]
pub struct ThemeStudioCallbacks {
    pub on_set_theme: SetThemeCallback,
    pub on_set_icon_theme: SetIconThemeCallback,
    pub on_duplicate_and_edit: WindowActionCallback,
    pub on_edit_user_theme: EditUserThemeCallback,
    pub on_delete_user_theme: DeleteUserThemeCallback,
    pub on_delete_user_icon_theme: DeleteUserIconThemeCallback,
    pub on_scan_local_editors: WindowActionCallback,
    pub on_import_discovered: ImportDiscoveredThemeCallback,
    pub editor: ThemeEditorCallbacks,
}

#[allow(clippy::too_many_arguments)]
fn render_user_chip(
    chip_id: String,
    edit_id: Option<String>,
    del_id: String,
    group_name: SharedString,
    is_active: bool,
    active_primary: bool,
    leading: Option<gpui_kit::AnyElement>,
    label: String,
    on_select: WindowActionCallback,
    on_edit: Option<WindowActionCallback>,
    on_delete: WindowActionCallback,
    cx: &App,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let (bg, border, text_color, hover_bg) = if is_active && active_primary {
        (
            colors.primary,
            colors.primary,
            colors.primary_foreground,
            colors.primary.opacity(0.92),
        )
    } else if is_active {
        (
            colors.secondary,
            colors.primary.opacity(0.55),
            colors.foreground,
            colors.secondary_hover,
        )
    } else {
        (
            colors.background,
            colors.border,
            colors.foreground,
            colors.secondary,
        )
    };

    let resting_action_opacity = if is_active { 0.55 } else { 0.0 };
    let edit_action = edit_id.zip(on_edit);

    h_flex()
        .id(ElementId::Name(chip_id.into()))
        .group(group_name.clone())
        .items_center()
        .gap_1p5()
        .h_8()
        .pl_2p5()
        .pr_1p5()
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_sm()
        .text_color(text_color)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_, window, cx| on_select(window, cx))
        .when_some(leading, |el, lead| el.child(lead))
        .child(div().child(label))
        .when_some(edit_action, |el, (id, cb)| {
            let group_for_edit = group_name.clone();
            el.child(
                div()
                    .id(ElementId::Name(id.into()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_4()
                    .h_4()
                    .rounded_sm()
                    .opacity(resting_action_opacity)
                    .group_hover(group_for_edit, |s| s.opacity(1.0))
                    .hover(move |s| s.bg(colors.foreground.opacity(0.14)))
                    .text_color(text_color)
                    .cursor_pointer()
                    .tooltip(|window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(
                            crate::t!("settings.theme_editor.edit_tooltip").to_string(),
                        )
                        .build(window, cx)
                    })
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        cb(window, cx);
                    })
                    .child(Icon::new(AssetIconName::Pencil).size_3()),
            )
        })
        .child(
            div()
                .id(ElementId::Name(del_id.into()))
                .flex()
                .items_center()
                .justify_center()
                .w_4()
                .h_4()
                .rounded_sm()
                .opacity(resting_action_opacity)
                .group_hover(group_name, |s| s.opacity(1.0))
                .hover(move |s| s.bg(colors.foreground.opacity(0.14)))
                .text_color(text_color)
                .cursor_pointer()
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(
                        crate::t!("settings.themes.delete_tooltip").to_string(),
                    )
                    .build(window, cx)
                })
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_delete(window, cx);
                })
                .child(Icon::new(AssetIconName::X).size_3()),
        )
        .into_any_element()
}

pub(super) fn build_themes_page(
    props: &SettingsProps<'_>,
    callbacks: &SettingsCallbacks,
) -> SettingPage {
    let studio = props.theme_studio.clone();
    let studio_cbs = callbacks.theme_studio.clone();

    if studio.editor.open {
        return build_theme_editor_page(studio.editor, studio_cbs.editor);
    }

    let code_font_size = crate::settings::sanitize_code_diff_font_size(props.code_diff_font_size);

    let mut page = SettingPage::new(crate::t!("settings.appearance").to_string())
        .icon(Icon::new(AssetIconName::Palette))
        .description(crate::t!("settings.themes.description").to_string())
        .default_open(true)
        .resettable(false);

    // 1. Color Themes (Mode + User Custom + Built-in)
    let studio_for_colors = studio.clone();
    let cbs_for_colors = studio_cbs.clone();
    page = page.group(
        SettingGroup::new()
            .title(crate::t!("settings.themes.color_themes_group").to_string())
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = cx.theme().colors;
                    let current = studio_for_colors.current_theme.clone();
                    let on_set = cbs_for_colors.on_set_theme.clone();
                    let on_edit = cbs_for_colors.on_edit_user_theme.clone();
                    let on_delete = cbs_for_colors.on_delete_user_theme.clone();

                    let mode_btn = |id: &'static str, label: String, pref: ThemePreference| {
                        let active = current == pref;
                        let on_set = on_set.clone();
                        Button::new(id)
                            .when(active, |b| b.secondary())
                            .when(!active, |b| b.ghost())
                            .selected(active)
                            .toggled(active)
                            .label(label)
                            .on_click(move |_, window, cx| on_set(pref.clone(), window, cx))
                    };

                    let all_themes = ThemeService::all_color_themes(cx);
                    let mut user_chips = h_flex().w_full().flex_wrap().gap_2();
                    let mut has_user_themes = false;
                    let mut builtin_chips = h_flex()
                        .id("settings-theme-presets")
                        .w_full()
                        .flex_wrap()
                        .gap_2();

                    for cfg in all_themes {
                        let name = cfg.name.to_string();
                        let pref = ThemePreference::named(name.as_str());
                        let is_active = current == pref;
                        let is_user = ThemeService::is_user_color_theme(&name, cx);
                        let (bg, primary) =
                            theme_swatch_colors(&cfg, colors.background, colors.primary);
                        let on_set = on_set.clone();

                        let swatch = h_flex()
                            .w(px(14.0))
                            .h(px(14.0))
                            .rounded(px(3.0))
                            .border_1()
                            .border_color(colors.border)
                            .overflow_hidden()
                            .child(div().flex_1().h_full().bg(bg))
                            .child(div().w(px(5.0)).h_full().bg(primary));

                        if is_user {
                            has_user_themes = true;
                            let edit_name = name.clone();
                            let del_name = name.clone();
                            let on_edit = on_edit.clone();
                            let on_delete = on_delete.clone();
                            let chip = render_user_chip(
                                format!("settings-theme-chip-{name}"),
                                Some(format!("settings-theme-edit-{name}")),
                                format!("settings-theme-del-{name}"),
                                SharedString::from(format!("settings-theme-group-{name}")),
                                is_active,
                                false,
                                Some(swatch.into_any_element()),
                                name,
                                Rc::new(move |window, cx| on_set(pref.clone(), window, cx)),
                                Some(Rc::new(move |window, cx| {
                                    on_edit(edit_name.clone(), window, cx)
                                })),
                                Rc::new(move |window, cx| on_delete(del_name.clone(), window, cx)),
                                cx,
                            );
                            user_chips = user_chips.child(chip);
                        } else {
                            let chip = Button::new(ElementId::Name(
                                format!("settings-theme-chip-{name}").into(),
                            ))
                            .when(is_active, |b| b.secondary().selected(true))
                            .when(!is_active, |b| b.outline())
                            .selected(is_active)
                            .toggled(is_active)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(swatch)
                                    .child(div().text_color(colors.foreground).child(name)),
                            )
                            .on_click(move |_, window, cx| on_set(pref.clone(), window, cx));
                            builtin_chips = builtin_chips.child(chip);
                        }
                    }

                    v_flex()
                        .id("settings-appearance")
                        .w_full()
                        .gap_2p5()
                        .child(
                            h_flex()
                                .id("settings-theme-options")
                                .gap_2()
                                .child(mode_btn(
                                    "settings-theme-system",
                                    crate::t!("settings.theme.system").to_string(),
                                    ThemePreference::System,
                                ))
                                .child(mode_btn(
                                    "settings-theme-light",
                                    crate::t!("settings.theme.light").to_string(),
                                    ThemePreference::Light,
                                ))
                                .child(mode_btn(
                                    "settings-theme-dark",
                                    crate::t!("settings.theme.dark").to_string(),
                                    ThemePreference::Dark,
                                )),
                        )
                        .when(has_user_themes, |col| {
                            col.child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(colors.muted_foreground)
                                            .child(
                                                crate::t!("settings.themes.custom_themes_label")
                                                    .to_string(),
                                            ),
                                    )
                                    .child(user_chips),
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
                                            crate::t!("settings.themes.builtin_themes_label")
                                                .to_string(),
                                        ),
                                )
                                .child(builtin_chips),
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
            ),
    );

    // 2. File Icon Themes
    let studio_for_icons = studio.clone();
    let cbs_for_icons = studio_cbs.clone();
    page = page.group(
        SettingGroup::new()
            .title(crate::t!("settings.themes.icon_themes_group").to_string())
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = cx.theme().colors;
                    let active_id = studio_for_icons.current_icon_theme_id.clone();
                    let on_set_icon = cbs_for_icons.on_set_icon_theme.clone();
                    let on_delete_icon = cbs_for_icons.on_delete_user_icon_theme.clone();
                    let themes = ThemeService::icon_themes(cx);

                    let mut chips = h_flex().w_full().flex_wrap().gap_2();
                    for (id, name) in themes {
                        let is_active = id == active_id;
                        let is_user = ThemeService::is_user_icon_theme(&id, cx);
                        let on_set_icon = on_set_icon.clone();
                        let click_id = id.clone();

                        if is_user {
                            let on_delete_icon = on_delete_icon.clone();
                            let del_id_val = id.clone();
                            let chip = render_user_chip(
                                format!("settings-icon-theme-{id}"),
                                None,
                                format!("settings-icon-theme-del-{id}"),
                                SharedString::from(format!("settings-icon-theme-group-{id}")),
                                is_active,
                                true,
                                None,
                                name,
                                Rc::new(move |window, cx| {
                                    on_set_icon(click_id.clone(), window, cx)
                                }),
                                None,
                                Rc::new(move |window, cx| {
                                    on_delete_icon(del_id_val.clone(), window, cx)
                                }),
                                cx,
                            );
                            chips = chips.child(chip);
                        } else {
                            chips = chips.child(
                                Button::new(ElementId::Name(
                                    format!("settings-icon-theme-{id}").into(),
                                ))
                                .when(is_active, |b| b.primary())
                                .when(!is_active, |b| b.outline())
                                .label(name)
                                .on_click(move |_, window, cx| {
                                    on_set_icon(click_id.clone(), window, cx)
                                }),
                            );
                        }
                    }

                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(crate::t!("settings.themes.icon_themes_hint").to_string()),
                        )
                        .child(chips)
                })
                .keywords([
                    crate::t!("settings.themes.icon_themes_group").to_string(),
                    "icon".to_owned(),
                    "icons".to_owned(),
                    "vscode".to_owned(),
                    "zed".to_owned(),
                    "图标".to_owned(),
                ]),
            ),
    );

    // 3. Code & View Display (Code font family, Font size, Commit Chain Highlight, Inline Blame, Graph Avatars)
    let display_group = SettingGroup::new()
        .title(crate::t!("settings.themes.display_group").to_string())
        .item({
            let current_family =
                crate::settings::sanitize_code_font_family(&props.code_font_family);
            let font_combobox = props.code_font_family_combobox.clone();
            let on_set_family = callbacks.on_set_code_font_family.clone();
            SettingItem::render(move |_, _, cx| {
                let colors = &cx.theme().colors;
                let is_default = crate::settings::is_default_code_font_family(&current_family);
                let on_reset = on_set_family.clone();
                let control = if let Some(combo_state) = &font_combobox {
                    div()
                        .id("settings-code-font-family-combobox")
                        .w(px(220.0))
                        .child(
                            Combobox::new(combo_state)
                                .placeholder(current_family.clone())
                                .search_placeholder(
                                    crate::t!("settings.code_font_family.search_placeholder")
                                        .to_string(),
                                )
                                .menu_width(px(260.0))
                                .menu_max_h(px(300.0)),
                        )
                        .into_any_element()
                } else {
                    div()
                        .text_sm()
                        .font_family(current_family.clone())
                        .text_color(colors.foreground)
                        .child(current_family.clone())
                        .into_any_element()
                };
                setting_row(
                    "settings-code-font-family-row",
                    crate::t!("settings.code_font_family.label").to_string(),
                    Some(crate::t!("settings.code_font_family.description").to_string()),
                    h_flex().items_center().gap_2().child(control).child(
                        Button::new("settings-code-font-family-reset")
                            .ghost()
                            .label(crate::t!("settings.code_diff_font_size.reset").to_string())
                            .disabled(is_default)
                            .on_click(move |_, window, cx| {
                                on_reset(
                                    crate::fonts::DEFAULT_CODE_FONT_FAMILY.to_owned(),
                                    window,
                                    cx,
                                );
                            }),
                    ),
                    colors,
                )
            })
            .keywords([
                crate::t!("settings.code_font_family.label").to_string(),
                "font".to_owned(),
                "mono".to_owned(),
                "jetbrains".to_owned(),
                "cascadia".to_owned(),
                "code".to_owned(),
                "字体".to_owned(),
                "等宽".to_owned(),
                "代码".to_owned(),
            ])
        })
        .item({
            let current_size = code_font_size;
            let font_size_input = props.code_diff_font_size_input.clone();
            let on_set_size = callbacks.on_set_code_diff_font_size.clone();
            SettingItem::render(move |_, _, cx| {
                let colors = &cx.theme().colors;
                let is_default = crate::settings::is_default_code_diff_font_size(&current_size);
                let on_reset = on_set_size.clone();
                let input_control = if let Some(input_state) = &font_size_input {
                    div()
                        .id("settings-code-font-size-input")
                        .debug_selector(|| "settings-code-font-size-input".into())
                        .w(px(140.0))
                        .child(
                            NumberInput::new(input_state)
                                .accessibility_label(
                                    crate::t!("settings.code_diff_font_size.label").to_string(),
                                )
                                .suffix(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child("px"),
                                ),
                        )
                        .into_any_element()
                } else {
                    div()
                        .id("settings-code-font-size-value")
                        .min_w(px(44.0))
                        .text_center()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(format!("{}px", current_size.round() as u32))
                        .into_any_element()
                };
                setting_row(
                    "settings-code-font-size-row",
                    crate::t!("settings.code_diff_font_size.label").to_string(),
                    Some(crate::t!("settings.code_diff_font_size.description").to_string()),
                    h_flex().items_center().gap_2().child(input_control).child(
                        Button::new("settings-code-font-size-reset")
                            .debug_selector(|| "settings-code-font-size-reset".into())
                            .ghost()
                            .label(crate::t!("settings.code_diff_font_size.reset").to_string())
                            .disabled(is_default)
                            .on_click(move |_, window, cx| {
                                on_reset(crate::settings::CODE_DIFF_FONT_SIZE_DEFAULT, window, cx);
                            }),
                    ),
                    colors,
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
        .item({
            let inline_blame_enabled = props.inline_blame_enabled;
            let on_set_inline_blame = callbacks.on_set_inline_blame_enabled.clone();
            SettingItem::render(move |_, _, cx| {
                let colors = &cx.theme().colors;
                let on_set = on_set_inline_blame.clone();
                setting_row(
                    "settings-inline-blame-row",
                    crate::t!("settings.inline_blame.label").to_string(),
                    Some(crate::t!("settings.inline_blame.description").to_string()),
                    Switch::new("settings-inline-blame")
                        .checked(inline_blame_enabled)
                        .on_click(move |checked, _, cx| on_set(*checked, cx)),
                    colors,
                )
            })
            .keywords([
                crate::t!("settings.inline_blame.label").to_string(),
                "blame".to_owned(),
                "gitlens".to_owned(),
                "inline".to_owned(),
                "author".to_owned(),
                "commit".to_owned(),
                "行内".to_owned(),
                "作者".to_owned(),
                "追溯".to_owned(),
            ])
        })
        .item({
            let show_avatars = props.graph_show_author_avatars;
            let on_set_avatars = callbacks.on_set_graph_show_author_avatars.clone();
            SettingItem::render(move |_, _, cx| {
                let colors = &cx.theme().colors;
                let on_set = on_set_avatars.clone();
                setting_row(
                    "settings-graph-show-author-avatars-row",
                    crate::t!("settings.graph_show_author_avatars.label").to_string(),
                    Some(crate::t!("settings.graph_show_author_avatars.description").to_string()),
                    Switch::new("settings-graph-show-author-avatars")
                        .checked(show_avatars)
                        .on_click(move |checked, _, cx| on_set(*checked, cx)),
                    colors,
                )
            })
            .keywords([
                crate::t!("settings.graph_show_author_avatars.label").to_string(),
                "avatar".to_owned(),
                "graph".to_owned(),
                "commit".to_owned(),
                "author".to_owned(),
                "头像".to_owned(),
                "图谱".to_owned(),
                "作者".to_owned(),
            ])
        });
    page = page.group(display_group);

    // 4. Import from Local Editors (Desktop)
    if studio.can_scan_local {
        let studio_for_scan = studio.clone();
        let cbs_for_scan = studio_cbs.clone();
        page = page.group(
            SettingGroup::new()
                .title(crate::t!("settings.themes.import_group").to_string())
                .item(SettingItem::render(move |_, _, cx| {
                    let colors = cx.theme().colors;
                    let on_scan = cbs_for_scan.on_scan_local_editors.clone();
                    let on_import = cbs_for_scan.on_import_discovered.clone();
                    let discovered = studio_for_scan.discovered_themes.clone();
                    let scanning_local = studio_for_scan.scanning_local;
                    let external_error = studio_for_scan.external_error.clone();

                    let mut list = v_flex()
                        .id("settings-discovered-themes-list")
                        .w_full()
                        .max_h(px(360.0))
                        .overflow_y_scroll()
                        .gap_1p5();
                    for (ix, item) in discovered.iter().enumerate() {
                        let editor_tag = item.app_label.as_str();
                        let kind_tag = match item.kind {
                            ExternalThemeKind::ColorTheme => {
                                crate::t!("settings.themes.kind_color").to_string()
                            }
                            ExternalThemeKind::IconTheme => {
                                crate::t!("settings.themes.kind_icons").to_string()
                            }
                        };
                        let item_clone = item.clone();
                        let on_import = on_import.clone();
                        list = list.child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .px_2p5()
                                .py_1p5()
                                .rounded_md()
                                .border_1()
                                .border_color(colors.border)
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(px(4.0))
                                                .bg(colors.secondary)
                                                .text_xs()
                                                .text_color(colors.muted_foreground)
                                                .child(format!("{editor_tag} · {kind_tag}")),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(colors.foreground)
                                                .truncate()
                                                .child(item.display_name.clone()),
                                        ),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("settings-import-ext-{ix}").into(),
                                    ))
                                    .outline()
                                    .label(crate::t!("settings.themes.import_btn").to_string())
                                    .on_click(
                                        move |_, window, cx| {
                                            on_import(item_clone.clone(), window, cx)
                                        },
                                    ),
                                ),
                        );
                    }

                    v_flex()
                        .w_full()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(crate::t!("settings.themes.scan_hint").to_string()),
                                )
                                .child(
                                    Button::new("settings-scan-local-editors")
                                        .outline()
                                        .disabled(scanning_local)
                                        .label(if scanning_local {
                                            crate::t!("settings.themes.scanning_btn").to_string()
                                        } else {
                                            crate::t!("settings.themes.scan_btn").to_string()
                                        })
                                        .on_click(move |_, window, cx| on_scan(window, cx)),
                                ),
                        )
                        .when_some(external_error, |col, err| {
                            col.child(
                                div()
                                    .id("settings-external-theme-error")
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(colors.danger.opacity(0.4))
                                    .bg(colors.danger.opacity(0.08))
                                    .text_xs()
                                    .text_color(colors.danger)
                                    .child(err),
                            )
                        })
                        .when(!discovered.is_empty(), |col| col.child(list))
                })),
        );
    }

    // 5. Theme Studio Editor Entry (opens Plan B single-column Visual + JSON editor)
    let cbs_for_editor = studio_cbs;
    page = page.group(
        SettingGroup::new()
            .title(crate::t!("settings.themes.editor_group").to_string())
            .pb_12()
            .item(SettingItem::render(move |_, _, cx| {
                let colors = cx.theme().colors;
                let on_dup = cbs_for_editor.on_duplicate_and_edit.clone();

                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(crate::t!("settings.themes.editor_hint").to_string()),
                    )
                    .child(
                        Button::new("settings-theme-clone-edit")
                            .outline()
                            .icon(Icon::new(AssetIconName::Pencil).size_3p5())
                            .label(crate::t!("settings.themes.clone_edit_btn").to_string())
                            .on_click(move |_, window, cx| on_dup(window, cx)),
                    )
            })),
    );

    page
}
