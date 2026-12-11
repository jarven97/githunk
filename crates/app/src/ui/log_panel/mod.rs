mod app_log_view;
mod repo_log;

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
    let active_tab = app.bottom_panel.bottom_panel_tab;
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
                let errors_only = app.bottom_panel.log_panel_errors_only;
                let scroll = app.bottom_panel.log_panel_scroll.clone();
                let mut last_revision = app.bottom_panel.log_panel_last_revision;
                let sections = render_repo_log_sections(
                    repo_tab.as_ref(),
                    directories,
                    errors_only,
                    &scroll,
                    &mut last_revision,
                    colors,
                    cx,
                );
                app.bottom_panel.log_panel_last_revision = last_revision;
                sections
            }
            BottomPanelTab::AppLog => {
                let errors_only = app.bottom_panel.app_log_errors_only;
                let scroll = app.bottom_panel.app_log_scroll.clone();
                let mut last_revision = app.bottom_panel.app_log_last_revision;
                let sections = render_app_log_sections(
                    repo_tab.as_ref(),
                    errors_only,
                    &scroll,
                    &mut last_revision,
                    colors,
                    cx,
                );
                app.bottom_panel.app_log_last_revision = last_revision;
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

use app_log_view::*;
use repo_log::*;
