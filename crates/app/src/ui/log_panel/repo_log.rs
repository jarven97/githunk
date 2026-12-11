use super::*;

pub(super) fn render_repo_log_sections(
    tab: Option<&Entity<RepoTab>>,
    directories: Vec<PathBuf>,
    errors_only: bool,
    scroll: &ScrollHandle,
    last_revision: &mut u64,
    colors: ThemeColor,
    cx: &mut Context<GitHunk>,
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

    let actions = vec![
        div()
            .debug_selector(|| "log-panel-filter-all".into())
            .child(
                Button::new("log-panel-filter-all")
                    .label(crate::t!("log_panel.filter_all").to_string())
                    .xsmall()
                    .when(!errors_only, |button| button.secondary())
                    .when(errors_only, |button| button.ghost())
                    .selected(!errors_only)
                    .toggled(!errors_only)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.bottom_panel.log_panel_errors_only = false;
                        cx.notify();
                    })),
            )
            .into_any_element(),
        div()
            .debug_selector(|| "log-panel-filter-errors".into())
            .child(
                Button::new("log-panel-filter-errors")
                    .label(crate::t!("log_panel.filter_errors").to_string())
                    .xsmall()
                    .when(errors_only, |button| button.secondary())
                    .when(!errors_only, |button| button.ghost())
                    .selected(errors_only)
                    .toggled(errors_only)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.bottom_panel.log_panel_errors_only = true;
                        cx.notify();
                    })),
            )
            .into_any_element(),
        div()
            .debug_selector(|| "log-panel-copy-all".into())
            .child(
                Button::new("log-panel-copy-all")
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
            .debug_selector(|| "log-panel-clear".into())
            .child(
                Button::new("log-panel-clear")
                    .icon(Icon::new(AssetIconName::Ban).size_3p5())
                    .label(crate::t!("log_panel.clear").to_string())
                    .xsmall()
                    .ghost()
                    .disabled(!has_any_entries)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        clear_for_directories(&clear_directories);
                        cx.notify();
                    })),
            )
            .into_any_element(),
    ];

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
                        let (badge_label, badge_color, summary, extra) = match &entry.kind {
                            OpLogKind::Action { name, detail } => (
                                crate::t!("log_panel.status_action").to_string(),
                                colors.info,
                                format!("{name} {detail}"),
                                None,
                            ),
                            OpLogKind::Command {
                                program,
                                arguments,
                                duration_ms,
                                exit_code,
                                succeeded,
                                stderr,
                                ..
                            } => {
                                let (label, color) = if *succeeded {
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
                                let detail = if stderr.is_empty() {
                                    Some(format!("{duration_ms}ms"))
                                } else {
                                    Some(format!("{duration_ms}ms · {stderr}"))
                                };
                                (label, color, format!("{program} {arguments}"), detail)
                            }
                        };
                        let formatted = format_entry(entry);
                        let entry_tab = tab_for_entry_copy.clone();
                        let dir_tag = show_dir_label.then(|| directory_label(entry)).flatten();
                        div()
                            .id(("log-panel-entry", entry.id))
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
