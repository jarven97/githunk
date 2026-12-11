mod app_log_view;
mod repo_log;

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClipboardItem, Entity, Focusable as _, ScrollHandle, Window, div};

use githunk_git_core::oplog::{
    OpLogEntry, OpLogKind, cancel_command, clear_for_directories, entries_for_directories,
    format_entry, format_entry_detail, log_directory, revision,
};

use crate::BottomPanelTab;
use crate::app_log::{self, AppLogEntry, AppLogLevel};
use crate::state::RepoTab;
use crate::ui::TerminalView;

pub(crate) type SelectBottomTabCallback = Rc<dyn Fn(BottomPanelTab, &mut Window, &mut App)>;
pub(crate) type LogWindowCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type ToggleLogFilterCallback = Rc<dyn Fn(bool, &mut App)>;
pub(crate) type ToggleExpandEntryCallback = Rc<dyn Fn(u64, &mut App)>;
pub(crate) type ClearRepoLogCallback = Rc<dyn Fn(Vec<PathBuf>, &mut App)>;
pub(crate) type ClearAppLogCallback = Rc<dyn Fn(&mut App)>;

pub(crate) struct LogPanelProps<'a> {
    pub(crate) active_tab: BottomPanelTab,
    pub(crate) repo_tab: Option<Entity<RepoTab>>,
    pub(crate) terminal: Option<Entity<TerminalView>>,
    pub(crate) repo_log_directories: Vec<PathBuf>,
    pub(crate) repo_log_errors_only: bool,
    pub(crate) repo_log_expanded_entry: Option<u64>,
    pub(crate) repo_log_scroll: ScrollHandle,
    pub(crate) repo_log_last_revision: &'a mut u64,
    pub(crate) app_log_errors_only: bool,
    pub(crate) app_log_scroll: ScrollHandle,
    pub(crate) app_log_last_revision: &'a mut u64,
}

pub(crate) struct LogPanelCallbacks {
    pub(crate) on_select_tab: SelectBottomTabCallback,
    pub(crate) on_close: LogWindowCallback,
    pub(crate) on_set_repo_log_errors_only: ToggleLogFilterCallback,
    pub(crate) on_toggle_repo_log_entry: ToggleExpandEntryCallback,
    pub(crate) on_clear_repo_log: ClearRepoLogCallback,
    pub(crate) on_set_app_log_errors_only: ToggleLogFilterCallback,
    pub(crate) on_clear_app_log: ClearAppLogCallback,
}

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
    cx: &mut App,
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
        .text_color(colors.muted_foreground)
        .child(message)
        .into_any_element()
}

pub(crate) fn render(
    props: LogPanelProps<'_>,
    callbacks: LogPanelCallbacks,
    cx: &App,
) -> impl IntoElement + use<> {
    let colors = cx.theme().colors;
    let active_tab = props.active_tab;
    let repo_tab = props.repo_tab;
    let on_select_tab = callbacks.on_select_tab;
    let on_close = callbacks.on_close;

    let tab_bar = TabBar::new("bottom-panel-tabs")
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
            on_select_tab(next, window, cx);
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
                if let Some(terminal) = props.terminal {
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
                                    .ghost()
                                    .on_click(move |_, window, cx| {
                                        restart_term.update(cx, |view, cx| view.restart(cx));
                                        window.focus(&restart_term.read(cx).focus_handle(cx), cx);
                                    }),
                            )
                            .into_any_element(),
                        div()
                            .debug_selector(|| "terminal-panel-clear".into())
                            .child(
                                Button::new("terminal-panel-clear")
                                    .icon(Icon::new(AssetIconName::Ban).size_3p5())
                                    .label(crate::t!("terminal.clear").to_string())
                                    .ghost()
                                    .on_click(move |_, window, cx| {
                                        clear_term.update(cx, |view, cx| view.clear(cx));
                                        window.focus(&clear_term.read(cx).focus_handle(cx), cx);
                                    }),
                            )
                            .into_any_element(),
                    ];
                    (dir_label, actions, terminal.into_any_element())
                } else {
                    (None, Vec::new(), div().into_any_element())
                }
            }
            BottomPanelTab::RepoLog => render_repo_log_sections(
                repo_tab.as_ref(),
                props.repo_log_directories,
                props.repo_log_errors_only,
                props.repo_log_expanded_entry,
                &props.repo_log_scroll,
                props.repo_log_last_revision,
                colors,
                callbacks.on_set_repo_log_errors_only,
                callbacks.on_toggle_repo_log_entry,
                callbacks.on_clear_repo_log,
                cx,
            ),
            BottomPanelTab::AppLog => render_app_log_sections(
                repo_tab.as_ref(),
                props.app_log_errors_only,
                &props.app_log_scroll,
                props.app_log_last_revision,
                colors,
                callbacks.on_set_app_log_errors_only,
                callbacks.on_clear_app_log,
            ),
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
                            .ghost()
                            .on_click(move |_, window, cx| {
                                on_close(window, cx);
                            }),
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
