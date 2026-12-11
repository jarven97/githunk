use super::*;

pub(super) fn render_app_log_sections(
    tab: Option<&Entity<RepoTab>>,
    alerts_only: bool,
    scroll: &ScrollHandle,
    last_revision: &mut u64,
    colors: ThemeColor,
    cx: &mut Context<GitHunk>,
) -> (Option<String>, Vec<AnyElement>, AnyElement) {
    let raw_entries = app_log::entries();
    let has_any_entries = !raw_entries.is_empty();
    let filtered: Vec<AppLogEntry> = raw_entries
        .into_iter()
        .filter(|entry| !alerts_only || entry.level.is_alert())
        .collect();

    let current_revision = app_log::revision();
    if current_revision != *last_revision {
        *last_revision = current_revision;
        if let Some(last_index) = filtered.len().checked_sub(1) {
            scroll.scroll_to_item(last_index);
        }
    }

    let tab_for_copy_all = tab.cloned();
    let copy_all_text = filtered
        .iter()
        .map(app_log::format_entry)
        .collect::<Vec<_>>()
        .join("\n");

    let actions = vec![
        div()
            .debug_selector(|| "app-log-filter-all".into())
            .child(
                Button::new("app-log-filter-all")
                    .label(crate::t!("log_panel.filter_all").to_string())
                    .xsmall()
                    .when(!alerts_only, |button| button.secondary())
                    .when(alerts_only, |button| button.ghost())
                    .selected(!alerts_only)
                    .toggled(!alerts_only)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.bottom_panel.app_log_errors_only = false;
                        cx.notify();
                    })),
            )
            .into_any_element(),
        div()
            .debug_selector(|| "app-log-filter-errors".into())
            .child(
                Button::new("app-log-filter-errors")
                    .label(crate::t!("log_panel.app_filter_alerts").to_string())
                    .xsmall()
                    .when(alerts_only, |button| button.secondary())
                    .when(!alerts_only, |button| button.ghost())
                    .selected(alerts_only)
                    .toggled(alerts_only)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.bottom_panel.app_log_errors_only = true;
                        cx.notify();
                    })),
            )
            .into_any_element(),
        div()
            .debug_selector(|| "app-log-copy-all".into())
            .child(
                Button::new("app-log-copy-all")
                    .icon(Icon::new(AssetIconName::Copy).size_3p5())
                    .label(crate::t!("log_panel.copy_all").to_string())
                    .xsmall()
                    .ghost()
                    .disabled(filtered.is_empty())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        copy_text_with_notice(
                            tab_for_copy_all.as_ref(),
                            copy_all_text.clone(),
                            crate::t!("log_panel.copied").to_string(),
                            cx,
                        );
                    })),
            )
            .into_any_element(),
        div()
            .debug_selector(|| "app-log-clear".into())
            .child(
                Button::new("app-log-clear")
                    .icon(Icon::new(AssetIconName::Ban).size_3p5())
                    .label(crate::t!("log_panel.clear").to_string())
                    .xsmall()
                    .ghost()
                    .disabled(!has_any_entries)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app_log::clear();
                        app.bottom_panel.app_log_last_revision = app_log::revision();
                        cx.notify();
                    })),
            )
            .into_any_element(),
    ];

    let tab_for_entry_copy = tab.cloned();
    let body = if filtered.is_empty() {
        empty_state_view(
            colors,
            if alerts_only {
                crate::t!("log_panel.app_empty_alerts").to_string()
            } else {
                crate::t!("log_panel.app_empty").to_string()
            },
        )
    } else {
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .id("app-log-list")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .px_3()
                    .py_1()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(filtered.iter().map(|entry| {
                        let badge_color = match entry.level {
                            AppLogLevel::Info => colors.info,
                            AppLogLevel::Warn => colors.warning,
                            AppLogLevel::Error => colors.danger,
                        };
                        let summary = if entry.detail.is_empty() {
                            entry.action.clone()
                        } else {
                            format!("{} · {}", entry.action, entry.detail)
                        };
                        let duration_chip = entry.duration_ms.map(|ms| {
                            let color = if ms >= 500 {
                                colors.warning
                            } else {
                                colors.muted_foreground
                            };
                            (format!("{ms}ms"), color)
                        });
                        let formatted = app_log::format_entry(entry);
                        let entry_tab = tab_for_entry_copy.clone();
                        div()
                            .id(("app-log-entry", entry.id))
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .hover(|style| style.bg(colors.list_hover.opacity(0.45)))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                copy_text_with_notice(
                                    entry_tab.as_ref(),
                                    formatted.clone(),
                                    crate::t!("log_panel.entry_copied").to_string(),
                                    cx,
                                );
                            }))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(colors.muted_foreground)
                                    .child(entry.timestamp.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px_1()
                                    .rounded_sm()
                                    .bg(badge_color.opacity(0.14))
                                    .text_color(badge_color)
                                    .child(entry.level.as_str()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(colors.muted_foreground)
                                    .child(format!("[{}]", entry.category)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(colors.foreground)
                                    .child(summary),
                            )
                            .when_some(duration_chip, |row, (label, color)| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1()
                                        .rounded_sm()
                                        .bg(colors.muted.opacity(0.55))
                                        .text_color(color)
                                        .child(label),
                                )
                            })
                    })),
            )
            .vertical_scrollbar(scroll)
            .into_any_element()
    };

    (Some(format!("({})", filtered.len())), actions, body)
}
