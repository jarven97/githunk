use std::path::PathBuf;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Entity, Focusable as _, ScrollHandle, Window, div,
};

use git_core::oplog::{
    OpLogEntry, OpLogKind, clear_for_directories, entries_for_directories, format_entry, revision,
};

use crate::app_log::{self, AppLogEntry, AppLogLevel};
use crate::{BottomPanelTab, GitHunk, state::RepoTab};

fn directory_label(entry: &OpLogEntry) -> Option<String> {
    entry
        .directory
        .as_deref()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
}

fn copy_text_with_notice(
    tab: Option<&Entity<RepoTab>>,
    text: String,
    notice: String,
    cx: &mut Context<GitHunk>,
) {
    if text.is_empty() {
        return;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    if let Some(tab) = tab {
        tab.update(cx, |tab, cx| {
            tab.notice = Some(notice);
            cx.notify();
        });
    }
}

fn bottom_tab_item(selector: &'static str, icon: AssetIconName, label: String) -> Tab {
    Tab::new().aria_label(label.clone()).child(
        div()
            .debug_selector(move || selector.into())
            .flex()
            .items_center()
            .gap_1p5()
            .child(Icon::new(icon).size_3p5())
            .child(label),
    )
}

fn empty_state_view(colors: ThemeColor, message: String) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .px_4()
        .text_xs()
        .text_color(colors.muted_foreground)
        .child(message)
        .into_any_element()
}

pub(crate) fn render(
    app: &mut GitHunk,
    _window: &mut Window,
    cx: &mut Context<GitHunk>,
) -> impl IntoElement + use<> {
    let colors = cx.theme().colors;
    let active_tab = app.bottom_panel_tab;
    let repo_tab = app.active_tab();
    let app_entity = cx.entity();

    let tab_bar = TabBar::new("bottom-panel-tabs")
        .xsmall()
        .segmented()
        .selected_index(match active_tab {
            BottomPanelTab::Terminal => 0,
            BottomPanelTab::RepoLog => 1,
            BottomPanelTab::AppLog => 2,
        })
        .on_click(move |ix, window, cx| {
            let next = match *ix {
                0 => BottomPanelTab::Terminal,
                1 => BottomPanelTab::RepoLog,
                _ => BottomPanelTab::AppLog,
            };
            app_entity.update(cx, |app, cx| {
                app.set_bottom_panel_tab(next, window, cx);
            });
        })
        .children([
            bottom_tab_item(
                "bottom-panel-tab-terminal",
                AssetIconName::Terminal,
                crate::t!("log_panel.tab_terminal").to_string(),
            ),
            bottom_tab_item(
                "bottom-panel-tab-repo",
                AssetIconName::FolderGit2,
                crate::t!("log_panel.tab_repo").to_string(),
            ),
            bottom_tab_item(
                "bottom-panel-tab-app",
                AssetIconName::List,
                crate::t!("log_panel.tab_app").to_string(),
            ),
        ]);

    let (context_label, action_controls, body): (Option<String>, Vec<AnyElement>, AnyElement) =
        match active_tab {
            BottomPanelTab::Terminal => {
                let terminal = app.active_terminal_view(cx);
                let dir_label = terminal
                    .read(cx)
                    .working_dir()
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned());
                let restart_term = terminal.clone();
                let clear_term = terminal.clone();
                let actions = vec![
                    div()
                        .debug_selector(|| "terminal-panel-restart".into())
                        .child(
                            Button::new("terminal-panel-restart")
                                .icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                                .label(crate::t!("terminal.restart").to_string())
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    restart_term.update(cx, |view, cx| view.restart(cx));
                                    window.focus(&restart_term.read(cx).focus_handle(cx), cx);
                                })),
                        )
                        .into_any_element(),
                    div()
                        .debug_selector(|| "terminal-panel-clear".into())
                        .child(
                            Button::new("terminal-panel-clear")
                                .icon(Icon::new(AssetIconName::Ban).size_3p5())
                                .label(crate::t!("terminal.clear").to_string())
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    clear_term.update(cx, |view, cx| view.clear(cx));
                                    window.focus(&clear_term.read(cx).focus_handle(cx), cx);
                                })),
                        )
                        .into_any_element(),
                ];
                (dir_label, actions, terminal.into_any_element())
            }
            BottomPanelTab::RepoLog => {
                let directories = app.active_tab_log_directories(cx);
                let errors_only = app.log_panel_errors_only;
                let scroll = app.log_panel_scroll.clone();
                let mut last_revision = app.log_panel_last_revision;
                let sections = render_repo_log_sections(
                    repo_tab.as_ref(),
                    directories,
                    errors_only,
                    &scroll,
                    &mut last_revision,
                    colors,
                    cx,
                );
                app.log_panel_last_revision = last_revision;
                sections
            }
            BottomPanelTab::AppLog => {
                let errors_only = app.app_log_errors_only;
                let scroll = app.app_log_scroll.clone();
                let mut last_revision = app.app_log_last_revision;
                let sections = render_app_log_sections(
                    repo_tab.as_ref(),
                    errors_only,
                    &scroll,
                    &mut last_revision,
                    colors,
                    cx,
                );
                app.app_log_last_revision = last_revision;
                sections
            }
        };

    let header = div()
        .id("log-panel-header")
        .debug_selector(|| "log-panel-header".into())
        .test_support()
        .h_8()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .border_b_1()
        .border_color(colors.border)
        .bg(colors.sidebar)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(tab_bar)
                .when_some(context_label, |left, label| {
                    left.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(label),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .children(action_controls)
                .child(
                    div().debug_selector(|| "log-panel-close".into()).child(
                        Button::new("log-panel-close")
                            .icon(Icon::new(AssetIconName::X).size_3p5())
                            .tooltip(crate::t!("log_panel.close").to_string())
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.set_log_panel_open(false, window, cx);
                            })),
                    ),
                ),
        );

    let panel_body = div()
        .id("log-panel-body")
        .debug_selector(|| "log-panel-body".into())
        .test_support()
        .flex_1()
        .min_h_0()
        .relative()
        .bg(colors.background)
        .child(body);

    div()
        .id("log-panel")
        .debug_selector(|| "log-panel".into())
        .test_support()
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .border_t_1()
        .border_color(colors.border)
        .bg(colors.background)
        .child(header)
        .child(panel_body)
}

fn render_repo_log_sections(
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
                        app.log_panel_errors_only = false;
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
                        app.log_panel_errors_only = true;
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

fn render_app_log_sections(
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
                        app.app_log_errors_only = false;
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
                        app.app_log_errors_only = true;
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
                        app.app_log_last_revision = app_log::revision();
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
