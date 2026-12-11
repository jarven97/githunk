use super::log_viewer::{
    LogViewerCallbacks, LogViewerFilterTab, LogViewerProps, render_log_viewer,
};
use super::*;

pub(super) fn render_app_log_view(
    filter: AppLogFilter,
    scroll: &ScrollHandle,
    last_revision: &mut u64,
    colors: ThemeColor,
    on_set_filter: SelectAppLogFilterCallback,
    on_clear: ClearAppLogCallback,
) -> AnyElement {
    let raw_entries = app_log::entries();
    let has_any_entries = !raw_entries.is_empty();
    let filtered: Vec<AppLogEntry> = raw_entries
        .into_iter()
        .filter(|entry| match filter {
            AppLogFilter::All => true,
            AppLogFilter::Warnings => entry.level == AppLogLevel::Warn,
            AppLogFilter::Errors => entry.level == AppLogLevel::Error,
        })
        .collect();

    let current_revision = app_log::revision();
    if current_revision != *last_revision {
        *last_revision = current_revision;
        if let Some(last_index) = filtered.len().checked_sub(1) {
            scroll.scroll_to_item(last_index);
        }
    }

    let copy_all_text = filtered
        .iter()
        .map(app_log::format_entry)
        .collect::<Vec<_>>()
        .join("\n");

    let rows: Vec<AnyElement> = filtered
        .iter()
        .map(|entry| {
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
            div()
                .id(("app-log-entry", entry.id))
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .hover(|style| style.bg(colors.list_hover.opacity(0.45)))
                .on_click(move |_, _, cx| {
                    copy_text(formatted.clone(), cx);
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(colors.muted_foreground)
                        .child(crate::ui::format_commit_date(&entry.timestamp)),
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
                .into_any_element()
        })
        .collect();

    let empty_message = match filter {
        AppLogFilter::All => crate::t!("log_panel.app_empty").to_string(),
        AppLogFilter::Warnings => crate::t!("log_panel.app_empty_warnings").to_string(),
        AppLogFilter::Errors => crate::t!("log_panel.app_empty_errors").to_string(),
    };

    render_log_viewer(
        LogViewerProps {
            id_prefix: "app-log",
            list_id: "app-log-list",
            filter_tabs: vec![
                LogViewerFilterTab {
                    selector: "app-log-filter-all",
                    label: crate::t!("log_panel.filter_all").to_string(),
                },
                LogViewerFilterTab {
                    selector: "app-log-filter-warnings",
                    label: crate::t!("log_panel.filter_warnings").to_string(),
                },
                LogViewerFilterTab {
                    selector: "app-log-filter-errors",
                    label: crate::t!("log_panel.filter_errors").to_string(),
                },
            ],
            selected_filter: match filter {
                AppLogFilter::All => 0,
                AppLogFilter::Warnings => 1,
                AppLogFilter::Errors => 2,
            },
            copy_selector: "app-log-copy-all",
            clear_selector: "app-log-clear",
            open_dir_selector: "app-log-open-dir",
            copy_enabled: !filtered.is_empty(),
            clear_enabled: has_any_entries,
            disk_log_dir: log_directory(),
            empty_message,
            rows,
            scroll,
            colors,
        },
        LogViewerCallbacks {
            on_select_filter: Rc::new(move |ix, cx| {
                let next = match ix {
                    1 => AppLogFilter::Warnings,
                    2 => AppLogFilter::Errors,
                    _ => AppLogFilter::All,
                };
                on_set_filter(next, cx);
            }),
            on_copy_all: Rc::new(move |cx| {
                copy_text(copy_all_text.clone(), cx);
            }),
            on_clear: Rc::new(move |cx| on_clear(cx)),
            on_open_dir: Rc::new(|dir| open_log_directory(dir)),
        },
    )
}
