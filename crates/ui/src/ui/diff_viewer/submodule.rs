use std::path::Path;

use githunk_core::SubmoduleDiff;
use gpui_kit::base::SelectableText;
use gpui_kit::component::ThemeColor;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::tag::Tag;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, ElementId, SharedString, div};

use super::types::DiffSubmoduleCallback;

pub(super) fn render_submodule_diff(
    path: Option<&Path>,
    sub: &SubmoduleDiff,
    submodule_exists: bool,
    is_conflict: bool,
    on_enter_submodule: DiffSubmoduleCallback,
    colors: ThemeColor,
    mono_font_family: SharedString,
) -> AnyElement {
    let before_label = if is_conflict {
        crate::t!("conflict.pane_current").to_string()
    } else {
        crate::t!("diff.submodule_before").to_string()
    };
    let after_label = if is_conflict {
        crate::t!("conflict.pane_incoming").to_string()
    } else {
        crate::t!("diff.submodule_after").to_string()
    };
    let path_buf = path.map(Path::to_path_buf);
    let side_card = |selector: &'static str,
                     label: String,
                     oid: Option<&str>,
                     accent: gpui_kit::Hsla,
                     dirty: bool| {
        div()
            .debug_selector(move || selector.into())
            .flex_grow(1.0)
            .flex_shrink(1.0)
            .min_w_0()
            .max_w_full()
            .p_4()
            .rounded_md()
            .border_1()
            .border_color(accent.opacity(0.45))
            .bg(colors.sidebar)
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(accent)
                            .child(label),
                    )
                    .when(dirty, |row| {
                        row.child(
                            Tag::new()
                                .text_color(colors.warning)
                                .child(crate::t!("diff.submodule_dirty").to_string()),
                        )
                    }),
            )
            .child(match oid {
                Some(oid) if !oid.is_empty() => {
                    let copy_label = crate::t!("commit_menu.copy_sha").to_string();
                    let oid_selector = format!("{selector}-oid");
                    let copy_selector = format!("{selector}-copy");
                    div()
                        .p_2()
                        .rounded_sm()
                        .bg(colors.background)
                        .border_1()
                        .border_color(colors.border)
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("{selector}-oid-scroll-{oid}").into(),
                                ))
                                .debug_selector(move || oid_selector.clone())
                                .flex_1()
                                .min_w_0()
                                .overflow_x_scroll()
                                .whitespace_nowrap()
                                .cursor_text()
                                .text_xs()
                                .font_family(mono_font_family.clone())
                                .text_color(accent)
                                .child(SelectableText::new(
                                    ElementId::Name(format!("{selector}-oid-{oid}").into()),
                                    oid.to_owned(),
                                )),
                        )
                        .child(
                            div()
                                .debug_selector(move || copy_selector.clone())
                                .flex_shrink_0()
                                .child(
                                    Clipboard::new(ElementId::Name(
                                        format!("{selector}-copy-{oid}").into(),
                                    ))
                                    .value(oid.to_owned())
                                    .tooltip(copy_label.clone())
                                    .accessibility_label(copy_label),
                                ),
                        )
                        .into_any_element()
                }
                _ => div()
                    .p_2()
                    .rounded_sm()
                    .bg(colors.background)
                    .border_1()
                    .border_color(colors.border)
                    .text_color(colors.muted_foreground)
                    .child(crate::t!("diff.not_present").to_string())
                    .into_any_element(),
            })
    };

    div()
        .id("diff-submodule-view")
        .debug_selector(|| "diff-submodule-view".into())
        .flex_1()
        .min_w_0()
        .min_h_0()
        .overflow_y_scroll()
        .p_5()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(crate::t!("diff.submodule_title").to_string()),
                )
                .when(submodule_exists, |row| {
                    if let Some(path_buf) = path_buf {
                        row.child(
                            Button::new("diff-open-submodule")
                                .debug_selector(|| "diff-open-submodule".into())
                                .label(crate::t!("diff.submodule_open").to_string())
                                .secondary()
                                .on_click(move |_, window, cx| {
                                    on_enter_submodule(path_buf.clone(), window, cx);
                                }),
                        )
                    } else {
                        row
                    }
                }),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_4()
                .child(side_card(
                    "diff-submodule-before",
                    before_label,
                    sub.before_oid.as_deref(),
                    colors.danger,
                    false,
                ))
                .child(side_card(
                    "diff-submodule-after",
                    after_label,
                    sub.after_oid.as_deref(),
                    colors.success,
                    sub.dirty,
                )),
        )
        .into_any_element()
}
