use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_repo_log_sections(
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
    cx: &App,
) -> (Option<String>, Vec<AnyElement>, AnyElement) {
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

    let tab_for_copy_all = tab.cloned();
    let copy_all_text = filtered
        .iter()
        .map(format_entry)
        .collect::<Vec<_>>()
        .join("\n");
    let clear_directories = directories;
    let has_repo = tab.is_some();
    let on_filter_all = on_set_errors_only.clone();
    let disk_log_dir = log_directory();

    let mut actions = vec![
        div()
            .debug_selector(|| "log-panel-filter-all".into())
            .child(
                Button::new("log-panel-filter-all")
                    .label(crate::t!("log_panel.filter_all").to_string())
                    .when(!errors_only, |button| button.secondary())
                    .when(errors_only, |button| button.ghost())
                    .selected(!errors_only)
                    .toggled(!errors_only)
                    .on_click(move |_, _, cx| on_filter_all(false, cx)),
            )
            .into_any_element(),
        div()
            .debug_selector(|| "log-panel-filter-errors".into())
            .child(
                Button::new("log-panel-filter-errors")
                    .label(crate::t!("log_panel.filter_errors").to_string())
                    .when(errors_only, |button| button.secondary())
                    .when(!errors_only, |button| button.ghost())
                    .selected(errors_only)
                    .toggled(errors_only)
                    .on_click(move |_, _, cx| on_set_errors_only(true, cx)),
            )
            .into_any_element(),
        div()
            .debug_selector(|| "log-panel-copy-all".into())
            .child(
                Button::new("log-panel-copy-all")
                    .icon(Icon::new(AssetIconName::Copy).size_3p5())
                    .label(crate::t!("log_panel.copy_all").to_string())
                    .ghost()
                    .disabled(filtered.is_empty())
                    .on_click(move |_, _, cx| {
                        copy_text_with_notice(
                            tab_for_copy_all.as_ref(),
                            copy_all_text.clone(),
                            crate::t!("log_panel.copied").to_string(),
                            cx,
                        );
                    }),
            )
            .into_any_element(),
        div()
            .debug_selector(|| "log-panel-clear".into())
            .child(
                Button::new("log-panel-clear")
                    .icon(Icon::new(AssetIconName::Ban).size_3p5())
                    .label(crate::t!("log_panel.clear").to_string())
                    .ghost()
                    .disabled(!has_any_entries)
                    .on_click(move |_, _, cx| {
                        clear_for_directories(&clear_directories);
                        on_clear(clear_directories.clone(), cx);
                    }),
            )
            .into_any_element(),
    ];
    if let Some(dir) = disk_log_dir {
        actions.push(
            div()
                .debug_selector(|| "log-panel-open-dir".into())
                .child(
                    Button::new("log-panel-open-dir")
                        .icon(Icon::new(AssetIconName::FolderOpen).size_3p5())
                        .ghost()
                        .tooltip(dir.display().to_string())
                        .on_click(move |_, _, _| {
                            open_log_directory(&dir);
                        }),
                )
                .into_any_element(),
        );
    }

    let tab_for_entry_copy = tab.cloned();
    let body = if !has_repo {
        empty_state_view(colors, crate::t!("log_panel.no_repo").to_string())
    } else if filtered.is_empty() {
        empty_state_view(
            colors,
            if errors_only {
                crate::t!("log_panel.empty_errors").to_string()
            } else {
                crate::t!("log_panel.empty").to_string()
            },
        )
    } else {
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .id("log-panel-list")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .px_3()
                    .py_1()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(filtered.iter().map(|entry| {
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
                                let (preview, preview_is_err) = if *running {
                                    let live = if !stderr.is_empty() {
                                        stderr.as_str()
                                    } else {
                                        stdout.as_str()
                                    };
                                    let tail = (!live.trim().is_empty()).then(|| {
                                        let lines: Vec<&str> = live.lines().collect();
                                        let start = lines.len().saturating_sub(3);
                                        lines[start..].join("\n")
                                    });
                                    (tail, false)
                                } else if !*succeeded && !stderr.is_empty() {
                                    let head = stderr
                                        .lines()
                                        .take(3)
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    (Some(head), true)
                                } else {
                                    (None, false)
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
                                    preview_is_err,
                                    stdout.clone(),
                                    stderr.clone(),
                                    meta,
                                )
                            }
                        };
                        let formatted_detail = format_entry_detail(entry);
                        let entry_tab = tab_for_entry_copy.clone();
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
                                            .child(entry.timestamp.clone()),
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
                                                        .icon(
                                                            Icon::new(AssetIconName::Copy)
                                                                .size_3(),
                                                        )
                                                        .small()
                                                        .ghost()
                                                        .on_click(move |_, _, cx| {
                                                            copy_text_with_notice(
                                                                entry_tab.as_ref(),
                                                                formatted_detail.clone(),
                                                                crate::t!(
                                                                    "log_panel.entry_copied"
                                                                )
                                                                .to_string(),
                                                                cx,
                                                            );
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
                                        }),
                                )
                            })
                    })),
            )
            .vertical_scrollbar(scroll)
            .into_any_element()
    };

    let repo_label = tab
        .and_then(|t| t.read(cx).active_worktree.file_name())
        .map(|name| format!("{} ({})", name.to_string_lossy(), filtered.len()))
        .unwrap_or_else(|| format!("({})", filtered.len()));
    (Some(repo_label), actions, body)
}

fn open_log_directory(dir: &std::path::Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(dir).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(dir).spawn();
}
