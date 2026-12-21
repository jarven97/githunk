mod app_log_view;
mod log_viewer;
mod repo_log;

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, ClipboardItem, DragMoveEvent, ElementId, Entity, Pixels, Point,
    Render, ScrollHandle, UniformListScrollHandle, Window, div, px,
};

use githunk_core::{ReflogEntry, oid_hex};
use githunk_logger::app_log::{self, AppLogEntry, AppLogLevel};
use githunk_logger::oplog::{
    OpLogEntry, OpLogKind, cancel_command, clear_for_directories, entries_for_directories,
    format_entry, format_entry_detail, log_directory,
};

use crate::state::RepoTab;
use crate::{BottomPanelTab, DragInsertSide};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppLogFilter {
    #[default]
    All,
    Warnings,
    Errors,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DraggedTerminalTab(pub u64);

struct DraggedTerminalTabLabel(String);

impl Render for DraggedTerminalTabLabel {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let colors = cx.theme().colors;
        div()
            .px_2p5()
            .py_1()
            .rounded_sm()
            .bg(colors.popover)
            .border_1()
            .border_color(colors.border)
            .text_xs()
            .text_color(colors.popover_foreground)
            .child(self.0.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReflogRecoveryAction {
    Checkout,
    CreateBranch(String),
    ResetMixed,
}

pub struct TerminalTabItem {
    pub id: u64,
    pub title: String,
}

pub type SelectBottomTabCallback = Rc<dyn Fn(BottomPanelTab, &mut Window, &mut App)>;
pub type LogWindowCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type ToggleLogFilterCallback = Rc<dyn Fn(bool, &mut App)>;
pub type SelectAppLogFilterCallback = Rc<dyn Fn(AppLogFilter, &mut App)>;
pub type ToggleExpandEntryCallback = Rc<dyn Fn(u64, &mut App)>;
pub type ClearRepoLogCallback = Rc<dyn Fn(Vec<PathBuf>, &mut App)>;
pub type ClearAppLogCallback = Rc<dyn Fn(&mut App)>;
pub type OpenDirCallback = Rc<dyn Fn(&PathBuf)>;
pub type TerminalIndexCallback = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub type TerminalDragIndicatorCallback = Rc<dyn Fn(Option<(u64, DragInsertSide)>, &mut App)>;
pub type TerminalDragAutoScrollCallback = Rc<dyn Fn(Point<Pixels>, Bounds<Pixels>, &mut App)>;
pub type TerminalDropCallback = Rc<dyn Fn(u64, u64, &mut App)>;
pub type TerminalDropIndicatorCallback = Rc<dyn Fn(u64, &mut App)>;
pub type ReflogActionCallback = Rc<dyn Fn([u8; 20], ReflogRecoveryAction, &mut App)>;
pub type ReflogRefreshCallback = Rc<dyn Fn(&mut App)>;

pub struct LogPanelProps<'a> {
    pub active_tab: BottomPanelTab,
    pub minimized: bool,
    pub repo_tab: Option<Entity<RepoTab>>,
    pub terminal: Option<AnyElement>,
    pub terminal_tabs: Vec<TerminalTabItem>,
    pub active_terminal_index: usize,
    pub terminal_tabs_scroll: ScrollHandle,
    pub terminal_tab_drag_indicator: Option<(u64, DragInsertSide)>,
    pub repo_log_directories: Vec<PathBuf>,
    pub repo_log_errors_only: bool,
    pub repo_log_expanded_entry: Option<u64>,
    pub repo_log_scroll: UniformListScrollHandle,
    pub repo_log_last_revision: &'a mut u64,
    pub repo_log_cache: &'a mut Option<RepoLogCache>,
    pub reflog_entries: &'a [ReflogEntry],
    pub reflog_loading: bool,
    pub reflog_error: Option<&'a str>,
    pub reflog_scroll: ScrollHandle,
    pub app_log_filter: AppLogFilter,
    pub app_log_scroll: UniformListScrollHandle,
    pub app_log_last_revision: &'a mut u64,
    pub app_log_cache: &'a mut Option<AppLogCache>,
    pub cached_list_body: Option<AnyElement>,
}

pub struct LogPanelCallbacks {
    pub on_select_tab: SelectBottomTabCallback,
    pub on_toggle_minimize: LogWindowCallback,
    pub on_close: LogWindowCallback,
    pub on_new_terminal: LogWindowCallback,
    pub on_select_terminal: TerminalIndexCallback,
    pub on_close_terminal: TerminalIndexCallback,
    pub on_restart_terminal: LogWindowCallback,
    pub on_clear_terminal: LogWindowCallback,
    pub on_terminal_drag_indicator: TerminalDragIndicatorCallback,
    pub on_terminal_drag_auto_scroll: TerminalDragAutoScrollCallback,
    pub on_terminal_drop: TerminalDropCallback,
    pub on_terminal_drop_indicator: TerminalDropIndicatorCallback,
    pub on_set_repo_log_errors_only: ToggleLogFilterCallback,
    pub on_toggle_repo_log_entry: ToggleExpandEntryCallback,
    pub on_clear_repo_log: ClearRepoLogCallback,
    pub on_refresh_reflog: ReflogRefreshCallback,
    pub on_reflog_action: ReflogActionCallback,
    pub on_set_app_log_filter: SelectAppLogFilterCallback,
    pub on_clear_app_log: ClearAppLogCallback,
    pub on_open_dir: OpenDirCallback,
}

fn directory_label(entry: &OpLogEntry) -> Option<String> {
    entry
        .directory
        .as_deref()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
}

fn copy_text(text: String, cx: &mut App) {
    if text.is_empty() {
        return;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

pub(super) fn flatten_single_line(text: &str) -> String {
    if !text.contains(['\n', '\r']) {
        return text.to_owned();
    }
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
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

#[allow(clippy::too_many_arguments)]
fn render_terminal_tab(
    terminal: Option<AnyElement>,
    terminal_tabs: Vec<TerminalTabItem>,
    active_index: usize,
    terminal_tabs_scroll: ScrollHandle,
    drag_indicator: Option<(u64, DragInsertSide)>,
    on_new_terminal: LogWindowCallback,
    on_select_terminal: TerminalIndexCallback,
    on_close_terminal: TerminalIndexCallback,
    on_restart_terminal: LogWindowCallback,
    on_clear_terminal: LogWindowCallback,
    on_drag_indicator: TerminalDragIndicatorCallback,
    on_drag_auto_scroll: TerminalDragAutoScrollCallback,
    on_drop: TerminalDropCallback,
    on_drop_indicator: TerminalDropIndicatorCallback,
    colors: ThemeColor,
) -> AnyElement {
    let Some(terminal) = terminal else {
        return div().size_full().into_any_element();
    };
    let total_tabs = terminal_tabs.len();
    let can_close = total_tabs > 1;
    let last_tab_id = terminal_tabs.last().map(|t| t.id);
    let tab_ids: Vec<u64> = terminal_tabs.iter().map(|t| t.id).collect();
    let scroll_for_wheel = terminal_tabs_scroll.clone();
    let on_auto_scroll_viewport = on_drag_auto_scroll.clone();
    let on_drop_toolbar = on_drop_indicator.clone();

    let mut scrollable_tabs = div()
        .id("terminal-session-tabs-scroll")
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .overflow_x_scroll()
        .lock_scroll_axis()
        .track_scroll(&terminal_tabs_scroll)
        .on_drag_move::<DraggedTerminalTab>(
            move |event: &DragMoveEvent<DraggedTerminalTab>, _, cx| {
                on_auto_scroll_viewport(event.event.position, event.bounds, cx);
            },
        )
        .on_scroll(move |event, window, cx| {
            let gpui_kit::ScrollDelta::Lines(lines) = event.delta else {
                return;
            };
            if lines.x != 0.0 || lines.y == 0.0 {
                return;
            }
            let delta = px(lines.y * f32::from(window.line_height()));
            let content = gpui_kit::base::ScrollbarHandle::content_size(&scroll_for_wheel);
            let viewport = gpui_kit::base::ScrollbarHandle::viewport_bounds(&scroll_for_wheel);
            let max_offset = (content.width - viewport.size.width).max(px(0.0));
            let current = scroll_for_wheel.offset().x.clamp(-max_offset, px(0.0));
            let next = (current + delta).clamp(-max_offset, px(0.0));
            if next != current {
                scroll_for_wheel.set_offset(gpui_kit::point(next, px(0.0)));
                window.prevent_default();
                cx.stop_propagation();
            }
        })
        .children(terminal_tabs.into_iter().enumerate().map(|(ix, item)| {
            let selected = ix == active_index;
            let on_select = on_select_terminal.clone();
            let on_close = on_close_terminal.clone();
            let on_indicator = on_drag_indicator.clone();
            let on_drop_item = on_drop.clone();
            let id = item.id;
            let is_last = ix + 1 == total_tabs;
            let drag_label = item.title.clone();
            let tab_ids_for_move = tab_ids.clone();
            let indicator_side = drag_indicator
                .filter(|&(target, _)| target == id)
                .map(|(_, side)| side);
            div()
                .id(("terminal-session-tab", id))
                .relative()
                .flex_shrink_0()
                .max_w(gpui_kit::rems(10.0))
                .flex()
                .items_center()
                .gap_1()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .when(selected, |d| {
                    d.bg(colors.accent).text_color(colors.accent_foreground)
                })
                .when(!selected, |d| {
                    d.text_color(colors.muted_foreground)
                        .hover(|s| s.bg(colors.list_hover.opacity(0.6)))
                })
                .on_drag(DraggedTerminalTab(id), move |_, _, _, cx| {
                    cx.new(|_| DraggedTerminalTabLabel(drag_label.clone()))
                })
                .on_drag_move::<DraggedTerminalTab>(
                    move |event: &DragMoveEvent<DraggedTerminalTab>, _, cx| {
                        let pos = event.event.position;
                        let hit = pos.y >= event.bounds.top() - px(4.0)
                            && pos.y <= event.bounds.bottom() + px(4.0)
                            && pos.x >= event.bounds.left() - px(2.0)
                            && pos.x <= event.bounds.right() + px(2.0);
                        if !hit {
                            let handing_to_trailing = is_last
                                && drag_indicator == Some((id, DragInsertSide::After))
                                && pos.x >= event.bounds.right()
                                && pos.y >= event.bounds.top() - px(8.0)
                                && pos.y <= event.bounds.bottom() + px(8.0);
                            if !handing_to_trailing
                                && drag_indicator.is_some_and(|(target, _)| target == id)
                            {
                                on_indicator(None, cx);
                            }
                            return;
                        }
                        let dragged = event.drag(cx).0;
                        let next = if dragged == id {
                            None
                        } else {
                            let dragged_index =
                                tab_ids_for_move.iter().position(|&tid| tid == dragged);
                            let side = if dragged_index.is_some_and(|from| from + 1 == ix) {
                                DragInsertSide::After
                            } else if dragged_index.is_some_and(|from| ix + 1 == from)
                                || pos.x < event.bounds.center().x
                            {
                                DragInsertSide::Before
                            } else {
                                DragInsertSide::After
                            };
                            Some((id, side))
                        };
                        if drag_indicator != next {
                            on_indicator(next, cx);
                        }
                    },
                )
                .on_drop::<DraggedTerminalTab>(move |dragged, _, cx| {
                    on_drop_item(dragged.0, id, cx);
                })
                .when_some(indicator_side, |tab, side| {
                    let bar = div()
                        .absolute()
                        .top_0p5()
                        .bottom_0p5()
                        .w(px(2.0))
                        .rounded_full()
                        .bg(colors.primary);
                    let bar = match side {
                        DragInsertSide::Before => bar.left(px(-2.0)),
                        DragInsertSide::After => bar.right(px(-2.0)),
                    };
                    tab.child(bar)
                })
                .on_click(move |_, window, cx| on_select(ix, window, cx))
                .child(Icon::new(AssetIconName::Terminal).size_3().flex_shrink_0())
                .child(div().text_xs().min_w_0().truncate().child(item.title))
                .when(can_close, |d| {
                    d.child(
                        Button::new(ElementId::Name(
                            format!("terminal-session-close-{id}").into(),
                        ))
                        .icon(Icon::new(AssetIconName::X).size_3())
                        .small()
                        .ghost()
                        .p_0()
                        .flex_shrink_0()
                        .tooltip(crate::t!("terminal.close").to_string())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_close(ix, window, cx);
                        }),
                    )
                })
        }));

    if let Some(last_id) = last_tab_id {
        let on_indicator_trailing = on_drag_indicator.clone();
        let on_drop_trailing = on_drop_indicator.clone();
        scrollable_tabs = scrollable_tabs.child(
            div()
                .id("terminal-tabs-trailing-drop")
                .flex_1()
                .min_w(px(24.0))
                .h_full()
                .on_drag_move::<DraggedTerminalTab>(
                    move |event: &DragMoveEvent<DraggedTerminalTab>, _, cx| {
                        let pos = event.event.position;
                        let in_y = pos.y >= event.bounds.top() - px(8.0)
                            && pos.y <= event.bounds.bottom() + px(8.0);
                        let in_trailing = in_y
                            && pos.x >= event.bounds.left() - px(4.0)
                            && pos.x <= event.bounds.right() + px(64.0);
                        if in_trailing {
                            let dragged = event.drag(cx).0;
                            let next =
                                (dragged != last_id).then_some((last_id, DragInsertSide::After));
                            if drag_indicator != next {
                                on_indicator_trailing(next, cx);
                            }
                        } else if (!in_y || pos.x > event.bounds.right() + px(64.0))
                            && drag_indicator == Some((last_id, DragInsertSide::After))
                        {
                            on_indicator_trailing(None, cx);
                        }
                    },
                )
                .on_drop::<DraggedTerminalTab>(move |dragged, _, cx| {
                    on_drop_trailing(dragged.0, cx);
                }),
        );
    }

    let session_tabs = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .gap_1()
        .child(scrollable_tabs)
        .child(
            div()
                .flex_shrink_0()
                .debug_selector(|| "terminal-panel-new".into())
                .child(
                    Button::new("terminal-panel-new")
                        .icon(Icon::new(AssetIconName::Plus).size_3p5())
                        .small()
                        .ghost()
                        .tooltip(crate::t!("terminal.new").to_string())
                        .on_click(move |_, window, cx| on_new_terminal(window, cx)),
                ),
        );

    let toolbar = div()
        .id("terminal-subtoolbar")
        .h_8()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .border_b_1()
        .border_color(colors.border.opacity(0.6))
        .bg(colors.sidebar.opacity(0.45))
        .on_drop::<DraggedTerminalTab>(move |dragged, _, cx| {
            on_drop_toolbar(dragged.0, cx);
        })
        .child(session_tabs)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .debug_selector(|| "terminal-panel-restart".into())
                        .child(
                            Button::new("terminal-panel-restart")
                                .icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                                .label(crate::t!("terminal.restart").to_string())
                                .small()
                                .ghost()
                                .on_click(move |_, window, cx| {
                                    on_restart_terminal(window, cx);
                                }),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "terminal-panel-clear".into())
                        .child(
                            Button::new("terminal-panel-clear")
                                .icon(Icon::new(AssetIconName::Ban).size_3p5())
                                .label(crate::t!("terminal.clear").to_string())
                                .small()
                                .ghost()
                                .on_click(move |_, window, cx| {
                                    on_clear_terminal(window, cx);
                                }),
                        ),
                ),
        );

    div()
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .child(toolbar)
        .child(div().flex_1().min_h_0().relative().child(terminal))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_reflog_view(
    has_repo: bool,
    entries: &[ReflogEntry],
    loading: bool,
    error: Option<&str>,
    scroll: ScrollHandle,
    on_refresh: ReflogRefreshCallback,
    on_action: ReflogActionCallback,
    colors: ThemeColor,
) -> AnyElement {
    if !has_repo {
        return div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(crate::t!("log_panel.no_repo").to_string())
            .into_any_element();
    }

    let toolbar = div()
        .h_8()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .border_b_1()
        .border_color(colors.border.opacity(0.6))
        .bg(colors.sidebar.opacity(0.45))
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .truncate()
                .child(crate::t!("reflog.description", count = entries.len()).to_string()),
        )
        .child(
            Button::new("reflog-panel-refresh")
                .when(!loading, |b| {
                    b.icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                })
                .when(loading, |b| {
                    b.loading(true)
                        .loading_icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                })
                .label(crate::t!("common.refresh").to_string())
                .small()
                .ghost()
                .disabled(loading)
                .on_click(move |_, _, cx| on_refresh(cx)),
        );

    let body: AnyElement = if loading && entries.is_empty() {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(crate::t!("reflog.loading").to_string())
            .into_any_element()
    } else if let Some(err) = error {
        div()
            .flex_1()
            .p_3()
            .text_xs()
            .text_color(colors.danger)
            .child(err.to_owned())
            .into_any_element()
    } else if entries.is_empty() {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(crate::t!("reflog.empty").to_string())
            .into_any_element()
    } else {
        let mut list = div()
            .id("reflog-panel-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .flex()
            .flex_col();

        for entry in entries {
            let oid = entry.oid;
            let short = entry.short_oid.clone();
            let recover_branch = format!("recover-{short}");
            let cb_checkout = on_action.clone();
            let cb_branch = on_action.clone();
            let cb_reset = on_action.clone();
            let row_key = format!("{}-{}", entry.selector, oid_hex(&oid));
            let row_id = gpui_kit::SharedString::from(format!("reflog-panel-row-{row_key}"));
            let checkout_id =
                gpui_kit::SharedString::from(format!("reflog-panel-checkout-{row_key}"));
            let branch_id = gpui_kit::SharedString::from(format!("reflog-panel-branch-{row_key}"));
            let reset_id = gpui_kit::SharedString::from(format!("reflog-panel-reset-{row_key}"));

            list = list.child(
                div()
                    .id(row_id)
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .border_b_1()
                    .border_color(colors.border.opacity(0.35))
                    .hover(|s| s.bg(colors.list_hover.opacity(0.4)))
                    .child(
                        div()
                            .w(gpui_kit::rems(5.5))
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .font_family(crate::ui::MONO_FONT_FAMILY)
                            .text_xs()
                            .text_color(colors.primary)
                            .child(entry.selector.clone()),
                    )
                    .child(
                        div()
                            .w(gpui_kit::rems(6.0))
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .font_family(crate::ui::MONO_FONT_FAMILY)
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(short),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(colors.foreground)
                                    .child(entry.action.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(entry.subject.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new(checkout_id)
                                    .label(crate::t!("reflog.checkout").to_string())
                                    .ghost()
                                    .compact()
                                    .on_click(move |_, _, cx| {
                                        cb_checkout(oid, ReflogRecoveryAction::Checkout, cx);
                                    }),
                            )
                            .child(
                                Button::new(branch_id)
                                    .label(crate::t!("reflog.create_branch").to_string())
                                    .ghost()
                                    .compact()
                                    .on_click(move |_, _, cx| {
                                        cb_branch(
                                            oid,
                                            ReflogRecoveryAction::CreateBranch(
                                                recover_branch.clone(),
                                            ),
                                            cx,
                                        );
                                    }),
                            )
                            .child(
                                Button::new(reset_id)
                                    .label(crate::t!("reflog.reset_mixed").to_string())
                                    .ghost()
                                    .compact()
                                    .on_click(move |_, _, cx| {
                                        cb_reset(oid, ReflogRecoveryAction::ResetMixed, cx);
                                    }),
                            ),
                    ),
            );
        }
        list.into_any_element()
    };

    div()
        .debug_selector(|| "reflog-panel".into())
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .child(toolbar)
        .child(body)
        .into_any_element()
}

pub fn render(
    props: LogPanelProps<'_>,
    callbacks: LogPanelCallbacks,
    cx: &App,
) -> impl IntoElement + use<> {
    let colors = cx.theme().colors;
    let has_repo = props.repo_tab.is_some();
    let visible_tabs: Vec<BottomPanelTab> = if has_repo {
        vec![
            BottomPanelTab::Terminal,
            BottomPanelTab::RepoLog,
            BottomPanelTab::Reflog,
            BottomPanelTab::AppLog,
        ]
    } else {
        vec![BottomPanelTab::Terminal, BottomPanelTab::AppLog]
    };
    let active_tab = if visible_tabs.contains(&props.active_tab) {
        props.active_tab
    } else {
        BottomPanelTab::AppLog
    };
    let selected_index = visible_tabs
        .iter()
        .position(|&tab| tab == active_tab)
        .unwrap_or(0);
    let minimized = props.minimized;
    let on_select_tab = callbacks.on_select_tab.clone();
    let on_toggle_minimize = callbacks.on_toggle_minimize.clone();
    let on_close = callbacks.on_close.clone();

    let visible_tabs_for_click = visible_tabs.clone();
    let tab_bar = TabBar::new("bottom-panel-tabs")
        .segmented()
        .selected_index(selected_index)
        .on_click(move |ix, window, cx| {
            let next = visible_tabs_for_click
                .get(*ix)
                .copied()
                .unwrap_or(BottomPanelTab::AppLog);
            on_select_tab(next, window, cx);
        })
        .children(visible_tabs.into_iter().map(|tab| match tab {
            BottomPanelTab::Terminal => bottom_tab_item(
                "bottom-panel-tab-terminal",
                AssetIconName::Terminal,
                crate::t!("log_panel.tab_terminal").to_string(),
            ),
            BottomPanelTab::RepoLog => bottom_tab_item(
                "bottom-panel-tab-repo",
                AssetIconName::FolderGit2,
                crate::t!("log_panel.tab_repo").to_string(),
            ),
            BottomPanelTab::Reflog => bottom_tab_item(
                "bottom-panel-tab-reflog",
                AssetIconName::Clock,
                crate::t!("reflog.button").to_string(),
            ),
            BottomPanelTab::AppLog => bottom_tab_item(
                "bottom-panel-tab-app",
                AssetIconName::List,
                crate::t!("log_panel.tab_app").to_string(),
            ),
        }));

    let minimize_icon = if minimized {
        AssetIconName::ChevronUp
    } else {
        AssetIconName::ChevronDown
    };
    let minimize_tooltip = if minimized {
        crate::t!("log_panel.restore").to_string()
    } else {
        crate::t!("log_panel.minimize").to_string()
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
        .when(!minimized, |d| d.border_b_1().border_color(colors.border))
        .bg(colors.sidebar)
        .child(tab_bar)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div().debug_selector(|| "log-panel-minimize".into()).child(
                        Button::new("log-panel-minimize")
                            .icon(Icon::new(minimize_icon).size_3p5())
                            .tooltip(minimize_tooltip)
                            .ghost()
                            .on_click(move |_, window, cx| {
                                on_toggle_minimize(window, cx);
                            }),
                    ),
                )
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

    let panel_body = (!minimized).then(|| {
        let body: AnyElement = match active_tab {
            BottomPanelTab::Terminal => render_terminal_tab(
                props.terminal,
                props.terminal_tabs,
                props.active_terminal_index,
                props.terminal_tabs_scroll,
                props.terminal_tab_drag_indicator,
                callbacks.on_new_terminal,
                callbacks.on_select_terminal,
                callbacks.on_close_terminal,
                callbacks.on_restart_terminal,
                callbacks.on_clear_terminal,
                callbacks.on_terminal_drag_indicator,
                callbacks.on_terminal_drag_auto_scroll,
                callbacks.on_terminal_drop,
                callbacks.on_terminal_drop_indicator,
                colors,
            ),
            _ => match props.cached_list_body {
                Some(cached) => cached,
                None => render_list_body(props, callbacks, cx),
            },
        };
        div()
            .id("log-panel-body")
            .debug_selector(|| "log-panel-body".into())
            .test_support()
            .flex_1()
            .min_h_0()
            .relative()
            .bg(colors.background)
            .child(body)
    });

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
        .children(panel_body)
}

pub fn render_list_body(
    props: LogPanelProps<'_>,
    callbacks: LogPanelCallbacks,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let has_repo = props.repo_tab.is_some();
    match props.active_tab {
        BottomPanelTab::RepoLog => render_repo_log_view(
            props.repo_tab.as_ref(),
            props.repo_log_directories,
            props.repo_log_errors_only,
            props.repo_log_expanded_entry,
            &props.repo_log_scroll,
            props.repo_log_last_revision,
            props.repo_log_cache,
            colors,
            callbacks.on_set_repo_log_errors_only,
            callbacks.on_toggle_repo_log_entry,
            callbacks.on_clear_repo_log,
            callbacks.on_open_dir,
        ),
        BottomPanelTab::Reflog => render_reflog_view(
            has_repo,
            props.reflog_entries,
            props.reflog_loading,
            props.reflog_error,
            props.reflog_scroll,
            callbacks.on_refresh_reflog,
            callbacks.on_reflog_action,
            colors,
        ),
        BottomPanelTab::AppLog => render_app_log_view(
            props.app_log_filter,
            &props.app_log_scroll,
            props.app_log_last_revision,
            props.app_log_cache,
            colors,
            callbacks.on_set_app_log_filter,
            callbacks.on_clear_app_log,
            callbacks.on_open_dir,
        ),
        BottomPanelTab::Terminal => div().size_full().into_any_element(),
    }
}

use app_log_view::*;
pub use app_log_view::{AppLogCache, build_app_log_cache};
use repo_log::*;
pub use repo_log::{RepoLogCache, build_repo_log_cache};
