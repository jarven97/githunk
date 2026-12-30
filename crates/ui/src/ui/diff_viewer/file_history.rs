use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, SharedString, div};

use super::blame::format_blame_date;
use super::types::FileHistoryViewLayer;

/// Renders the collapsible right-hand File History / Selection History panel.
pub fn render_file_history_panel(
    history: &FileHistoryViewLayer,
    colors: ThemeColor,
    mono_font_family: SharedString,
) -> AnyElement {
    let title = match history.line_range {
        Some((lo, hi)) => crate::t!("history.selection_title", start = lo, end = hi).to_string(),
        None => crate::t!("history.title").to_string(),
    };
    let on_close = history.on_close.clone();
    let on_clear_range = history.on_clear_range.clone();
    let in_selection_mode = history.line_range.is_some();

    let body: AnyElement = if history.loading {
        div()
            .flex_1()
            .p_4()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(crate::t!("history.loading").to_string())
            .into_any_element()
    } else if let Some(err) = history.error.as_deref() {
        div()
            .flex_1()
            .p_4()
            .text_xs()
            .text_color(colors.danger)
            .child(crate::t!("history.failed", error = err).to_string())
            .into_any_element()
    } else if let Some(entries) = history.entries.as_ref() {
        if entries.is_empty() {
            div()
                .flex_1()
                .p_4()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(crate::t!("history.empty").to_string())
                .into_any_element()
        } else {
            let current_path = history.current_path.as_deref();
            let selected_oid = history.selected_oid;
            let expanded_oid = history.expanded_oid;
            let on_open_commit = history.on_open_commit.clone();
            let on_toggle_patch = history.on_toggle_patch.clone();
            let on_select_revision = history.on_select_revision.clone();
            let on_compare_with_worktree = history.on_compare_with_worktree.clone();
            let on_restore_version = history.on_restore_version.clone();
            div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .children(entries.iter().map(|entry| {
                    let oid = entry.oid;
                    let oid_hex_str = githunk_core::oid_hex(&oid);
                    let entry_path = entry.path.clone();
                    let on_open = on_open_commit.clone();
                    let on_patch = on_toggle_patch.clone();
                    let on_select = on_select_revision.clone();
                    let select_path = entry_path.clone();
                    let on_compare = on_compare_with_worktree.clone();
                    let compare_path = entry_path.clone();
                    let on_restore = on_restore_version.clone();
                    let restore_path = entry_path.clone();
                    let date = format_blame_date(entry.author_time);
                    let renamed = current_path.is_some_and(|p| p != entry.path.as_path());
                    let has_patch = entry.patch.is_some();
                    let is_selected = selected_oid == Some(oid);
                    let is_expanded = expanded_oid == Some(oid);
                    let row_id = SharedString::from(format!("file-history-row-{oid_hex_str}"));
                    let oid_btn_id = SharedString::from(format!("file-history-oid-{oid_hex_str}"));
                    let compare_btn_id =
                        SharedString::from(format!("file-history-compare-wt-{oid_hex_str}"));
                    let restore_btn_id =
                        SharedString::from(format!("file-history-restore-{oid_hex_str}"));
                    let patch_btn_id =
                        SharedString::from(format!("file-history-patch-toggle-{oid_hex_str}"));
                    div()
                        .id(row_id)
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(colors.border.opacity(0.6))
                        .when(is_selected, |row| row.bg(colors.list_active.opacity(0.65)))
                        .when(!is_selected, |row| {
                            row.hover(|row| row.bg(colors.sidebar.opacity(0.55)))
                        })
                        .on_click(move |_, window, cx| {
                            on_select(oid, select_path.clone(), window, cx);
                        })
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Button::new(oid_btn_id)
                                        .label(entry.short_oid.clone())
                                        .secondary()
                                        .compact()
                                        .tooltip(crate::t!("blame.open_commit").to_string())
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            on_open(oid, window, cx);
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(entry.author.clone()),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(date),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.foreground)
                                .truncate()
                                .child(entry.summary.clone()),
                        )
                        .when(renamed, |row| {
                            row.child(
                                div().text_xs().text_color(colors.info).truncate().child(
                                    crate::t!(
                                        "history.renamed_from",
                                        path = entry.path.display().to_string()
                                    )
                                    .to_string(),
                                ),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new(compare_btn_id)
                                        .label(crate::t!("history.compare_worktree").to_string())
                                        .ghost()
                                        .compact()
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            on_compare(oid, compare_path.clone(), window, cx);
                                        }),
                                )
                                .child(
                                    Button::new(restore_btn_id)
                                        .label(crate::t!("history.restore_version").to_string())
                                        .ghost()
                                        .compact()
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            on_restore(oid, restore_path.clone(), window, cx);
                                        }),
                                ),
                        )
                        .when(has_patch, |row| {
                            row.child(
                                div().flex().items_center().child(
                                    Button::new(patch_btn_id)
                                        .label(if is_expanded {
                                            crate::t!("history.hide_patch").to_string()
                                        } else {
                                            crate::t!("history.show_patch").to_string()
                                        })
                                        .ghost()
                                        .compact()
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            on_patch(oid, window, cx);
                                        }),
                                ),
                            )
                            .when_some(
                                is_expanded.then(|| entry.patch.clone()).flatten(),
                                |row, patch| {
                                    row.child(
                                        div()
                                            .mt_1()
                                            .p_2()
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(colors.border)
                                            .bg(colors.background)
                                            .font_family(mono_font_family.clone())
                                            .text_xs()
                                            .text_color(colors.foreground)
                                            .overflow_hidden()
                                            .child(patch),
                                    )
                                },
                            )
                        })
                }))
                .into_any_element()
        }
    } else {
        div()
            .flex_1()
            .p_4()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(crate::t!("history.loading").to_string())
            .into_any_element()
    };

    div()
        .debug_selector(|| "file-history-panel".into())
        .w(gpui_kit::rems(20.0))
        .flex_shrink_0()
        .h_full()
        .min_h_0()
        .border_l_1()
        .border_color(colors.border)
        .bg(colors.sidebar.opacity(0.45))
        .flex()
        .flex_col()
        .child(
            div()
                .h_9()
                .flex_shrink_0()
                .px_3()
                .border_b_1()
                .border_color(colors.border)
                .bg(colors.sidebar)
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(title),
                )
                .when(in_selection_mode, |hdr| {
                    hdr.child(
                        Button::new("file-history-full-file")
                            .label(crate::t!("history.full_file").to_string())
                            .ghost()
                            .compact()
                            .on_click(move |_, window, cx| on_clear_range(window, cx)),
                    )
                })
                .child(
                    Button::new("file-history-close")
                        .icon(Icon::new(AssetIconName::X).size_3())
                        .ghost()
                        .compact()
                        .on_click(move |_, window, cx| on_close(window, cx)),
                ),
        )
        .child(body)
        .into_any_element()
}
