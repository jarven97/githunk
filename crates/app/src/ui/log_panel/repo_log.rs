use super::log_viewer::{
    LogViewerCallbacks, LogViewerFilterTab, LogViewerProps, render_log_viewer,
};
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_repo_log_view(
    tab: Option<&Entity<RepoTab>>,
    directories: Vec<PathBuf>,
    errors_only: bool,
    expanded_entry_id: Option<u64>,
    scroll: &ScrollHandle,
    last_revision: &mut u64,
    colors: ThemeColor,
    on_set_errors_only: ToggleLogFilterCallback,
    on_toggle_entry: ToggleExpandEntryCallback,
    on_clear: ClearRepoLogCallback,
) -> AnyElement {
    let raw_entries = entries_for_directories(&directories);
    let has_any_entries = !raw_entries.is_empty();
    let show_dir_label = directories.len() > 1;
    let filtered: Vec<OpLogEntry> = raw_entries
        .into_iter()
        .filter(|entry| {
            !errors_only
                || matches!(
                    entry.kind,
                    OpLogKind::Command {
                        running: false,
                        succeeded: false,
                        ..
                    }
                )
        })
        .collect();

    let current_revision = revision();
    if current_revision != *last_revision {
        *last_revision = current_revision;
        if let Some(last_index) = filtered.len().checked_sub(1) {
            scroll.scroll_to_item(last_index);
        }
    }

    let copy_all_text = filtered
        .iter()
        .map(format_entry)
        .collect::<Vec<_>>()
        .join("\n");
    let clear_directories = directories;
    let has_repo = tab.is_some();

    let rows: Vec<AnyElement> = if !has_repo {
        Vec::new()
    } else {
        filtered
            .iter()
            .map(|entry| {
                let entry_id = entry.id;
                let is_expanded = expanded_entry_id == Some(entry_id);
                let (
                    badge_label,
                    badge_color,
                    summary,
                    extra,
                    is_running,
                    is_failed,
                    inline_preview,
                    inline_preview_is_error,
                    detail_stdout,
                    detail_stderr,
                    detail_meta,
                ) = match &entry.kind {
                    OpLogKind::Action { name, detail } => (
                        crate::t!("log_panel.status_action").to_string(),
                        colors.info,
                        format!("{name} {detail}"),
                        None,
                        false,
                        false,
                        None,
                        false,
                        String::new(),
                        String::new(),
                        None,
                    ),
                    OpLogKind::Command {
                        program,
                        arguments,
                        duration_ms,
                        exit_code,
                        running,
                        succeeded,
                        stdout_len,
                        stdout,
                        stderr,
                    } => {
                        let (label, color) = if *running {
                            ("running".to_string(), colors.warning)
                        } else if *succeeded {
                            (crate::t!("log_panel.status_ok").to_string(), colors.success)
                        } else if let Some(code) = exit_code {
                            (
                                crate::t!("log_panel.status_exit", code = code).to_string(),
                                colors.danger,
                            )
                        } else {
                            (
                                crate::t!("log_panel.status_failed").to_string(),
                                colors.danger,
                            )
                        };
                        let detail = if *running {
                            Some("…".to_string())
                        } else {
                            Some(format!("{duration_ms}ms"))
                        };
                        let preview = if *running {
                            let live = if !stderr.is_empty() {
                                stderr.as_str()
                            } else {
                                stdout.as_str()
                            };
                            (!live.trim().is_empty()).then(|| {
                                let lines: Vec<&str> = live.lines().collect();
                                let start = lines.len().saturating_sub(3);
                                lines[start..].join("\n")
                            })
                        } else {
                            None
                        };
                        let meta = Some(format!(
                            "{} · {}ms · stdout {}B",
                            entry
                                .directory
                                .as_deref()
                                .map(|d| d.display().to_string())
                                .unwrap_or_default(),
                            duration_ms,
                            stdout_len
                        ));
                        (
                            label,
                            color,
                            format!("{program} {arguments}"),
                            detail,
                            *running,
                            !*running && !*succeeded,
                            preview,
                            false,
                            stdout.clone(),
                            stderr.clone(),
                            meta,
                        )
                    }
                };
                let formatted_detail = format_entry_detail(entry);
                let on_toggle = on_toggle_entry.clone();
                let dir_tag = show_dir_label.then(|| directory_label(entry)).flatten();
                let full_summary = summary.clone();
                div()
                    .flex()
                    .flex_col()
                    .rounded_sm()
                    .when(is_expanded, |d| {
                        d.bg(colors.sidebar.opacity(0.65))
                            .border_1()
                            .border_color(colors.border)
                    })
                    .child(
                        div()
                            .id(("log-panel-entry", entry_id))
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .hover(|style| style.bg(colors.list_hover.opacity(0.45)))
                            .on_click(move |_, _, cx| {
                                on_toggle(entry_id, cx);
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
                                    .child(badge_label),
                            )
                            .when_some(dir_tag, |row, dir_tag| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(colors.muted_foreground)
                                        .child(format!("[{dir_tag}]")),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(colors.foreground)
                                    .child(summary),
                            )
                            .when_some(extra, |row, extra| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .max_w_64()
                                        .truncate()
                                        .text_color(colors.muted_foreground)
                                        .child(extra),
                                )
                            })
                            .when(is_running, |row| {
                                row.child(
                                    Button::new(("log-entry-cancel", entry_id))
                                        .icon(Icon::new(AssetIconName::X).size_3())
                                        .small()
                                        .ghost()
                                        .text_color(colors.danger)
                                        .tooltip(crate::t!("common.cancel").to_string())
                                        .on_click(move |_, _, cx| {
                                            cancel_command(entry_id);
                                            cx.stop_propagation();
                                        }),
                                )
                            }),
                    )
                    .when_some(
                        (!is_expanded).then_some(inline_preview).flatten(),
                        |col, preview| {
                            col.child(
                                div()
                                    .px_3()
                                    .pb_1()
                                    .text_xs()
                                    .text_color(if inline_preview_is_error {
                                        colors.danger
                                    } else {
                                        colors.muted_foreground
                                    })
                                    .font_family(
                                        "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace",
                                    )
                                    .child(preview),
                            )
                        },
                    )
                    .when(is_expanded, |col| {
                        let has_detail_output =
                            !detail_stdout.is_empty() || !detail_stderr.is_empty();
                        col.child(
                            div()
                                .px_3()
                                .pb_2()
                                .pt_1()
                                .border_t_1()
                                .border_color(colors.border.opacity(0.6))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_xs()
                                                .text_color(colors.muted_foreground)
                                                .child(detail_meta.unwrap_or_default()),
                                        )
                                        .child(
                                            Button::new(("log-entry-copy", entry_id))
                                                .icon(Icon::new(AssetIconName::Copy).size_3())
                                                .small()
                                                .ghost()
                                                .on_click(move |_, _, cx| {
                                                    copy_text(formatted_detail.clone(), cx);
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(
                                            "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace",
                                        )
                                        .text_color(colors.foreground)
                                        .child(format!("$ {full_summary}")),
                                )
                                .when(!detail_stdout.is_empty(), |box_div| {
                                    box_div.child(
                                        div()
                                            .id(("log-entry-stdout", entry_id))
                                            .max_h_64()
                                            .overflow_y_scroll()
                                            .p_1p5()
                                            .rounded_xs()
                                            .bg(colors.background)
                                            .border_1()
                                            .border_color(colors.border.opacity(0.6))
                                            .text_xs()
                                            .font_family(
                                                "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace",
                                            )
                                            .text_color(colors.foreground)
                                            .child(detail_stdout),
                                    )
                                })
                                .when(!detail_stderr.is_empty(), |box_div| {
                                    box_div.child(
                                        div()
                                            .id(("log-entry-stderr", entry_id))
                                            .max_h_64()
                                            .overflow_y_scroll()
                                            .p_1p5()
                                            .rounded_xs()
                                            .bg(if is_failed {
                                                colors.danger.opacity(0.08)
                                            } else {
                                                colors.background
                                            })
                                            .border_1()
                                            .border_color(if is_failed {
                                                colors.danger.opacity(0.25)
                                            } else {
                                                colors.border.opacity(0.6)
                                            })
                                            .text_xs()
                                            .font_family(
                                                "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace",
                                            )
                                            .text_color(if is_failed {
                                                colors.danger
                                            } else {
                                                colors.foreground
                                            })
                                            .child(detail_stderr),
                                    )
                                })
                                .when(is_failed && !has_detail_output, |box_div| {
                                        let fallback = match &entry.kind {
                                            OpLogKind::Command {
                                                exit_code: Some(-1),
                                                ..
                                            } => crate::t!("log_panel.exit_terminated_by_signal")
                                                .to_string(),
                                            OpLogKind::Command {
                                                exit_code: Some(code),
                                                ..
                                            } => crate::t!(
                                                "log_panel.exit_no_output",
                                                code = code
                                            )
                                            .to_string(),
                                            _ => crate::t!("log_panel.exit_failed_no_output")
                                                .to_string(),
                                        };
                                        box_div.child(
                                            div()
                                                .id(("log-entry-fallback-reason", entry_id))
                                                .p_1p5()
                                                .rounded_xs()
                                                .bg(colors.danger.opacity(0.08))
                                                .border_1()
                                                .border_color(colors.danger.opacity(0.25))
                                                .text_xs()
                                                .text_color(colors.danger)
                                                .child(fallback),
                                        )
                                    },
                                ),
                        )
                    })
                    .into_any_element()
            })
            .collect()
    };

    let empty_message = if !has_repo {
        crate::t!("log_panel.no_repo").to_string()
    } else if errors_only {
        crate::t!("log_panel.empty_errors").to_string()
    } else {
        crate::t!("log_panel.empty").to_string()
    };

    render_log_viewer(
        LogViewerProps {
            id_prefix: "repo-log",
            list_id: "log-panel-list",
            filter_tabs: vec![
                LogViewerFilterTab {
                    selector: "log-panel-filter-all",
                    label: crate::t!("log_panel.filter_all").to_string(),
                },
                LogViewerFilterTab {
                    selector: "log-panel-filter-errors",
                    label: crate::t!("log_panel.filter_errors").to_string(),
                },
            ],
            selected_filter: usize::from(errors_only),
            copy_selector: "log-panel-copy-all",
            clear_selector: "log-panel-clear",
            open_dir_selector: "log-panel-open-dir",
            copy_enabled: !filtered.is_empty(),
            clear_enabled: has_any_entries,
            disk_log_dir: log_directory(),
            empty_message,
            rows,
            scroll,
            colors,
        },
        LogViewerCallbacks {
            on_select_filter: Rc::new(move |ix, cx| on_set_errors_only(ix == 1, cx)),
            on_copy_all: Rc::new(move |cx| {
                copy_text(copy_all_text.clone(), cx);
            }),
            on_clear: Rc::new(move |cx| {
                clear_for_directories(&clear_directories);
                on_clear(clear_directories.clone(), cx);
            }),
            on_open_dir: Rc::new(|dir| open_log_directory(dir)),
        },
    )
}

pub(super) fn open_log_directory(dir: &std::path::Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open")
        .arg("--")
        .arg(dir)
        .spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(dir).spawn();
}
