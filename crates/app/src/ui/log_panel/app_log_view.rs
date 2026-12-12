use std::sync::Arc;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{ScrollStrategy, UniformListScrollHandle};

use super::log_viewer::{
    LogViewerCallbacks, LogViewerFilterTab, LogViewerProps, log_panel_skeleton, render_log_viewer,
};
use super::*;

#[derive(Clone)]
pub(crate) struct AppLogCache {
    pub(crate) revision: u64,
    pub(crate) filter: AppLogFilter,
    pub(crate) has_any_entries: bool,
    pub(crate) filtered: Arc<Vec<AppLogEntry>>,
}

pub(crate) fn build_app_log_cache(revision: u64, filter: AppLogFilter) -> AppLogCache {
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
    AppLogCache {
        revision,
        filter,
        has_any_entries,
        filtered: Arc::new(filtered),
    }
}

pub(super) fn render_app_log_view(
    filter: AppLogFilter,
    scroll: &UniformListScrollHandle,
    last_revision: &mut u64,
    cache: &mut Option<AppLogCache>,
    colors: ThemeColor,
    on_set_filter: SelectAppLogFilterCallback,
    on_clear: ClearAppLogCallback,
) -> AnyElement {
    let is_loading = cache.is_none();
    let (has_any_entries, filtered) = if let Some(cached) = cache.as_ref() {
        if cached.revision != *last_revision {
            *last_revision = cached.revision;
            if let Some(last_index) = cached.filtered.len().checked_sub(1) {
                scroll.scroll_to_item(last_index, ScrollStrategy::Bottom);
            }
        }
        (cached.has_any_entries, Arc::clone(&cached.filtered))
    } else {
        (false, Arc::new(Vec::new()))
    };
    let count = filtered.len();

    let entries_for_list = Arc::clone(&filtered);
    let body = if is_loading {
        log_panel_skeleton("app-log-loading")
    } else {
        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .relative()
            .overflow_hidden()
            .child(
                gpui_kit::uniform_list("app-log-list", count, move |range, _, _| {
                    range
                        .map(|ix| {
                            let entry = &entries_for_list[ix];
                            let badge_color = match entry.level {
                                AppLogLevel::Info => colors.info,
                                AppLogLevel::Warn => colors.warning,
                                AppLogLevel::Error => colors.danger,
                            };
                            let summary = if entry.detail.is_empty() {
                                flatten_single_line(&entry.action)
                            } else {
                                flatten_single_line(&format!("{} · {}", entry.action, entry.detail))
                            };
                            let duration_chip = entry.duration_ms.map(|ms| {
                                let color = if ms >= 500 {
                                    colors.warning
                                } else {
                                    colors.muted_foreground
                                };
                                (format!("{ms}ms"), color)
                            });
                            let entry_for_copy = entry.clone();
                            div()
                                .id(("app-log-entry", entry.id))
                                .h(gpui_kit::rems(1.5))
                                .w_full()
                                .px_3()
                                .overflow_hidden()
                                .rounded_sm()
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_2()
                                .hover(|style| style.bg(colors.list_hover.opacity(0.45)))
                                .on_click(move |_, _, cx| {
                                    copy_text(app_log::format_entry(&entry_for_copy), cx);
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
                        .collect()
                })
                .size_full()
                .track_scroll(scroll),
            )
            .vertical_scrollbar(scroll)
            .into_any_element()
    };

    let empty_message = match filter {
        AppLogFilter::All => crate::t!("log_panel.app_empty").to_string(),
        AppLogFilter::Warnings => crate::t!("log_panel.app_empty_warnings").to_string(),
        AppLogFilter::Errors => crate::t!("log_panel.app_empty_errors").to_string(),
    };

    let entries_for_copy = filtered;
    render_log_viewer(
        LogViewerProps {
            id_prefix: "app-log",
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
            copy_enabled: count > 0,
            clear_enabled: has_any_entries,
            disk_log_dir: log_directory(),
            empty_message,
            is_empty: !is_loading && count == 0,
            body,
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
                let text = entries_for_copy
                    .iter()
                    .map(app_log::format_entry)
                    .collect::<Vec<_>>()
                    .join("\n");
                copy_text(text, cx);
            }),
            on_clear: Rc::new(move |cx| on_clear(cx)),
            on_open_dir: Rc::new(|dir| open_log_directory(dir)),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::flatten_single_line;

    #[test]
    fn flatten_single_line_keeps_single_line_intact() {
        assert_eq!(
            flatten_single_line("refresh-snapshot · /repo (branch=main, changes=0)"),
            "refresh-snapshot · /repo (branch=main, changes=0)"
        );
    }

    #[test]
    fn flatten_single_line_collapses_multiline_git_errors() {
        let raw = "git-op · push: git push exited with 128: fatal: The upstream branch\n\
                   the name of your current branch.\r\n\r\n\
                       git push origin HEAD:feat\n";
        assert_eq!(
            flatten_single_line(raw),
            "git-op · push: git push exited with 128: fatal: The upstream branch the name of your current branch. git push origin HEAD:feat"
        );
    }
}
