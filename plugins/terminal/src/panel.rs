use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, DragMoveEvent, ElementId, Entity, KeyDownEvent, MouseButton, Pixels,
    Point, Render, ScrollHandle, Subscription, Task, Window, div, px,
};

use crate::TerminalView;
use crate::runtime::TerminalRuntimeController;
use crate::split_layout::{SplitAxis, SplitNode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalDragSide {
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TerminalTabItem {
    pub(crate) id: u64,
    pub(crate) title: String,
    pub(crate) has_unread_bell: bool,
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

pub(crate) struct TerminalPanelUiState {
    pub(crate) tabs_scroll: ScrollHandle,
    pub(crate) drag_indicator: Option<(u64, TerminalDragSide)>,
    pub(crate) drag_cursor_x: Option<f32>,
    pub(crate) drag_auto_scroll_task: Option<Task<()>>,
    pub(crate) renaming_tab: Option<(u64, Entity<InputState>, Subscription)>,
}

impl Default for TerminalPanelUiState {
    fn default() -> Self {
        Self {
            tabs_scroll: ScrollHandle::new(),
            drag_indicator: None,
            drag_cursor_x: None,
            drag_auto_scroll_task: None,
            renaming_tab: None,
        }
    }
}

impl TerminalPanelUiState {
    pub(crate) fn clear_drag(&mut self) {
        self.drag_indicator = None;
        self.drag_cursor_x = None;
        self.drag_auto_scroll_task = None;
    }
}

fn horizontal_drag_scroll_delta(
    cursor_x: f32,
    viewport_left: f32,
    viewport_width: f32,
    content_width: f32,
) -> f32 {
    if content_width <= viewport_width || viewport_width <= 0.0 {
        return 0.0;
    }
    let edge_zone = (viewport_width * 0.15).clamp(24.0, 44.0);
    let left_edge = viewport_left + edge_zone;
    let right_edge = viewport_left + viewport_width - edge_zone;
    if cursor_x < left_edge {
        let depth = (left_edge - cursor_x).max(0.0);
        let ratio = (depth / edge_zone).clamp(0.15, 2.5);
        14.0 * ratio
    } else if cursor_x > right_edge {
        let depth = (cursor_x - right_edge).max(0.0);
        let ratio = (depth / edge_zone).clamp(0.15, 2.5);
        -14.0 * ratio
    } else {
        0.0
    }
}

pub(crate) fn auto_scroll_horizontal_tab_bar(scroll: &ScrollHandle, cursor_x: Pixels) -> bool {
    let content = gpui_kit::base::ScrollbarHandle::content_size(scroll);
    let viewport = gpui_kit::base::ScrollbarHandle::viewport_bounds(scroll);
    let max_offset = (content.width - viewport.size.width).max(px(0.0));
    if max_offset <= px(0.0) || viewport.size.width <= px(0.0) {
        return false;
    }
    let delta = horizontal_drag_scroll_delta(
        f32::from(cursor_x),
        f32::from(viewport.left()),
        f32::from(viewport.size.width),
        f32::from(content.width),
    );
    if delta == 0.0 {
        return false;
    }
    let current = scroll.offset().x.clamp(-max_offset, px(0.0));
    let next = (current + px(delta)).clamp(-max_offset, px(0.0));
    if next != current {
        scroll.set_offset(gpui_kit::point(next, px(0.0)));
        true
    } else {
        false
    }
}

pub(crate) fn update_drag_auto_scroll(
    runtime: &Rc<TerminalRuntimeController>,
    cursor: Point<Pixels>,
    viewport_bounds: Bounds<Pixels>,
    cx: &mut App,
) {
    let within_y = cursor.y >= viewport_bounds.top() - px(24.0)
        && cursor.y <= viewport_bounds.bottom() + px(24.0);
    if !within_y {
        runtime.clear_drag_auto_scroll();
        return;
    }
    runtime.set_drag_cursor_x(Some(f32::from(cursor.x)));
    let scroll = runtime.tabs_scroll();
    if auto_scroll_horizontal_tab_bar(&scroll, cursor.x) {
        runtime.notify(cx);
        if !runtime.has_drag_auto_scroll_task() {
            let weak = Rc::downgrade(runtime);
            let task = cx.spawn(async move |cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                    let keep_going = cx.update(|cx| {
                        let Some(runtime) = weak.upgrade() else {
                            return false;
                        };
                        if !cx.has_active_drag() {
                            runtime.clear_drag_auto_scroll();
                            return false;
                        }
                        let Some(cursor_x) = runtime.drag_cursor_x() else {
                            runtime.clear_drag_auto_scroll();
                            return false;
                        };
                        let scroll = runtime.tabs_scroll();
                        if auto_scroll_horizontal_tab_bar(&scroll, px(cursor_x)) {
                            runtime.notify(cx);
                            true
                        } else {
                            runtime.clear_drag_auto_scroll_task();
                            false
                        }
                    });
                    if !keep_going {
                        break;
                    }
                }
            });
            runtime.set_drag_auto_scroll_task(Some(task));
        }
    } else {
        runtime.clear_drag_auto_scroll_task();
    }
}

fn render_split_node(
    node: &SplitNode,
    active_pane_id: u64,
    multi_pane: bool,
    views: &HashMap<u64, Entity<TerminalView>>,
    runtime: &Rc<TerminalRuntimeController>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    match node {
        SplitNode::Leaf { pane_id } => {
            let is_active = *pane_id == active_pane_id;
            let rt_focus = Rc::clone(runtime);
            let pid = *pane_id;
            let Some(view) = views.get(pane_id).cloned() else {
                return div()
                    .flex_1()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .into_any_element();
            };
            div()
                .id(("terminal-split-pane", pid))
                .flex_1()
                .size_full()
                .min_w_0()
                .min_h_0()
                .relative()
                .when(multi_pane, |d| {
                    d.border_1().border_color(if is_active {
                        colors.primary.opacity(0.65)
                    } else {
                        colors.border.opacity(0.45)
                    })
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    if multi_pane {
                        rt_focus.focus_pane_in_last_scope(pid, window, cx);
                    }
                })
                .child(view)
                .into_any_element()
        }
        SplitNode::Split {
            axis,
            first,
            second,
            ..
        } => {
            let left_or_top =
                render_split_node(first, active_pane_id, multi_pane, views, runtime, cx);
            let right_or_bottom =
                render_split_node(second, active_pane_id, multi_pane, views, runtime, cx);
            let container = match axis {
                SplitAxis::Horizontal => div().flex().flex_row().items_stretch().gap(px(2.0)),
                SplitAxis::Vertical => div().flex().flex_col().items_stretch().gap(px(2.0)),
            };
            container
                .flex_1()
                .min_w_0()
                .min_h_0()
                .size_full()
                .child(left_or_top)
                .child(right_or_bottom)
                .into_any_element()
        }
    }
}

pub(crate) fn render_terminal_panel(
    runtime: Rc<TerminalRuntimeController>,
    dir: PathBuf,
    cx: &mut App,
) -> AnyElement {
    if !cx.has_active_drag() {
        runtime.clear_drag_state();
    }
    let scope = runtime.last_scope();
    let (terminal_tabs, active_index, layout_root, active_pane_id, pane_views) =
        runtime.active_tabs_and_layout(scope, dir.clone(), cx);
    let multi_pane = pane_views.len() > 1;
    let maximized = runtime.is_panel_maximized(cx);
    let terminal_tabs_scroll = runtime.tabs_scroll();
    let drag_indicator = runtime.drag_indicator();
    let colors = cx.theme().colors;

    let total_tabs = terminal_tabs.len();
    let can_close = total_tabs > 1;
    let last_tab_id = terminal_tabs.last().map(|t| t.id);
    let tab_ids: Vec<u64> = terminal_tabs.iter().map(|t| t.id).collect();
    let scroll_for_wheel = terminal_tabs_scroll.clone();

    let runtime_for_auto_scroll = Rc::clone(&runtime);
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
                update_drag_auto_scroll(
                    &runtime_for_auto_scroll,
                    event.event.position,
                    event.bounds,
                    cx,
                );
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
            let rt_select = Rc::clone(&runtime);
            let rt_close = Rc::clone(&runtime);
            let rt_mid_close = Rc::clone(&runtime);
            let rt_indicator = Rc::clone(&runtime);
            let rt_drop = Rc::clone(&runtime);
            let rt_menu = Rc::clone(&runtime);
            let rt_cancel_rename = Rc::clone(&runtime);
            let dir_menu = dir.clone();
            let id = item.id;
            let is_last = ix + 1 == total_tabs;
            let drag_label = item.title.clone();
            let title_for_menu = item.title.clone();
            let tab_ids_for_move = tab_ids.clone();
            let renaming_input = runtime.renaming_tab_input(id);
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
                .when(selected, |d| {
                    d.bg(colors.accent).text_color(colors.accent_foreground)
                })
                .when(!selected, |d| {
                    d.text_color(colors.muted_foreground)
                        .hover(|s| s.bg(colors.list_hover.opacity(0.6)))
                })
                .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                    if can_close {
                        cx.stop_propagation();
                        rt_mid_close.request_close_session_in_last_scope(ix, window, cx);
                    }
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
                                && drag_indicator == Some((id, TerminalDragSide::After))
                                && pos.x >= event.bounds.right()
                                && pos.y >= event.bounds.top() - px(8.0)
                                && pos.y <= event.bounds.bottom() + px(8.0);
                            if !handing_to_trailing
                                && drag_indicator.is_some_and(|(target, _)| target == id)
                            {
                                rt_indicator.set_drag_indicator(None, cx);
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
                                TerminalDragSide::After
                            } else if dragged_index.is_some_and(|from| ix + 1 == from)
                                || pos.x < event.bounds.center().x
                            {
                                TerminalDragSide::Before
                            } else {
                                TerminalDragSide::After
                            };
                            Some((id, side))
                        };
                        if drag_indicator != next {
                            rt_indicator.set_drag_indicator(next, cx);
                        }
                    },
                )
                .on_drop::<DraggedTerminalTab>(move |dragged, _, cx| {
                    rt_drop.drop_session_in_last_scope(dragged.0, id, cx);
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
                        TerminalDragSide::Before => bar.left(px(-2.0)),
                        TerminalDragSide::After => bar.right(px(-2.0)),
                    };
                    tab.child(bar)
                })
                .on_click(move |_, window, cx| {
                    rt_select.select_session_in_last_scope(ix, window, cx);
                })
                .child(Icon::new(AssetIconName::Terminal).size_3().flex_shrink_0())
                .when(item.has_unread_bell && !selected, |d| {
                    d.child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(colors.primary),
                    )
                })
                .child(if let Some(input) = renaming_input {
                    div()
                        .w(px(96.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_key_down(move |event: &KeyDownEvent, _, cx| {
                            if event.keystroke.key == "escape" {
                                rt_cancel_rename.cancel_renaming_tab(cx);
                                cx.stop_propagation();
                            }
                        })
                        .child(Input::new(&input).xsmall())
                        .into_any_element()
                } else {
                    div()
                        .text_xs()
                        .min_w_0()
                        .truncate()
                        .child(item.title)
                        .into_any_element()
                })
                .when(can_close, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .debug_selector(move || format!("terminal-tab-close-{ix}"))
                            .child(
                                Button::new(ElementId::Name(
                                    format!("terminal-session-close-{id}").into(),
                                ))
                                .icon(Icon::new(AssetIconName::X).size_3())
                                .small()
                                .ghost()
                                .p_0()
                                .flex_shrink_0()
                                .tooltip(rust_i18n::t!("terminal.close").to_string())
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    rt_close.request_close_session_in_last_scope(ix, window, cx);
                                }),
                            ),
                    )
                })
                .context_menu(move |menu, _window, _cx| {
                    let rt_rename = Rc::clone(&rt_menu);
                    let rt_split_h = Rc::clone(&rt_menu);
                    let rt_split_v = Rc::clone(&rt_menu);
                    let rt_dup = Rc::clone(&rt_menu);
                    let rt_close_tab = Rc::clone(&rt_menu);
                    let rt_close_others = Rc::clone(&rt_menu);
                    let title_rename = title_for_menu.clone();
                    let dir_h = dir_menu.clone();
                    let dir_v = dir_menu.clone();
                    let dir_dup = dir_menu.clone();
                    menu.item(
                        PopupMenuItem::new(rust_i18n::t!("terminal.rename").to_string())
                            .icon(Icon::new(AssetIconName::Pencil))
                            .on_click(move |_, window, cx| {
                                rt_rename.start_renaming_tab(id, title_rename.clone(), window, cx);
                            }),
                    )
                    .item(
                        PopupMenuItem::new(rust_i18n::t!("terminal.duplicate").to_string())
                            .icon(Icon::new(AssetIconName::Copy))
                            .on_click(move |_, window, cx| {
                                rt_dup.add_session_in_last_scope(dir_dup.clone(), window, cx);
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(rust_i18n::t!("terminal.split_right").to_string())
                            .icon(Icon::new(AssetIconName::Columns2))
                            .on_click(move |_, window, cx| {
                                rt_split_h.select_session_in_last_scope(ix, window, cx);
                                rt_split_h.split_active_in_last_scope(
                                    SplitAxis::Horizontal,
                                    dir_h.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .item(
                        PopupMenuItem::new(rust_i18n::t!("terminal.split_down").to_string())
                            .icon(Icon::new(AssetIconName::Rows2))
                            .on_click(move |_, window, cx| {
                                rt_split_v.select_session_in_last_scope(ix, window, cx);
                                rt_split_v.split_active_in_last_scope(
                                    SplitAxis::Vertical,
                                    dir_v.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(rust_i18n::t!("terminal.close").to_string())
                            .icon(Icon::new(AssetIconName::X))
                            .disabled(!can_close)
                            .on_click(move |_, window, cx| {
                                rt_close_tab.request_close_session_in_last_scope(ix, window, cx);
                            }),
                    )
                    .item(
                        PopupMenuItem::new(rust_i18n::t!("terminal.close_others").to_string())
                            .disabled(!can_close)
                            .on_click(move |_, window, cx| {
                                rt_close_others.close_other_sessions_in_last_scope(id, window, cx);
                            }),
                    )
                })
        }));

    if let Some(last_id) = last_tab_id {
        let rt_indicator_trailing = Rc::clone(&runtime);
        let rt_drop_trailing = Rc::clone(&runtime);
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
                                (dragged != last_id).then_some((last_id, TerminalDragSide::After));
                            if drag_indicator != next {
                                rt_indicator_trailing.set_drag_indicator(next, cx);
                            }
                        } else if (!in_y || pos.x > event.bounds.right() + px(64.0))
                            && drag_indicator == Some((last_id, TerminalDragSide::After))
                        {
                            rt_indicator_trailing.set_drag_indicator(None, cx);
                        }
                    },
                )
                .on_drop::<DraggedTerminalTab>(move |dragged, _, cx| {
                    rt_drop_trailing.drop_session_at_indicator_in_last_scope(dragged.0, cx);
                }),
        );
    }

    let rt_new = Rc::clone(&runtime);
    let dir_new = dir.clone();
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
                        .tooltip(rust_i18n::t!("terminal.new").to_string())
                        .on_click(move |_, window, cx| {
                            rt_new.add_session_in_last_scope(dir_new.clone(), window, cx);
                        }),
                ),
        );

    let rt_drop_toolbar = Rc::clone(&runtime);
    let rt_split_h = Rc::clone(&runtime);
    let dir_split_h = dir.clone();
    let rt_split_v = Rc::clone(&runtime);
    let dir_split_v = dir.clone();
    let rt_close_pane = Rc::clone(&runtime);
    let rt_max = Rc::clone(&runtime);
    let rt_restart = Rc::clone(&runtime);
    let dir_restart = dir.clone();
    let rt_clear = Rc::clone(&runtime);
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
            rt_drop_toolbar.drop_session_at_indicator_in_last_scope(dragged.0, cx);
        })
        .child(session_tabs)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    Button::new("terminal-panel-split-right")
                        .icon(Icon::new(AssetIconName::Columns2).size_3p5())
                        .small()
                        .ghost()
                        .tooltip(rust_i18n::t!("terminal.split_right").to_string())
                        .on_click(move |_, window, cx| {
                            rt_split_h.split_active_in_last_scope(
                                SplitAxis::Horizontal,
                                dir_split_h.clone(),
                                window,
                                cx,
                            );
                        }),
                )
                .child(
                    Button::new("terminal-panel-split-down")
                        .icon(Icon::new(AssetIconName::Rows2).size_3p5())
                        .small()
                        .ghost()
                        .tooltip(rust_i18n::t!("terminal.split_down").to_string())
                        .on_click(move |_, window, cx| {
                            rt_split_v.split_active_in_last_scope(
                                SplitAxis::Vertical,
                                dir_split_v.clone(),
                                window,
                                cx,
                            );
                        }),
                )
                .when(multi_pane, |d| {
                    d.child(
                        Button::new("terminal-panel-close-pane")
                            .icon(Icon::new(AssetIconName::X).size_3p5())
                            .small()
                            .ghost()
                            .tooltip(rust_i18n::t!("terminal.close_pane").to_string())
                            .on_click(move |_, window, cx| {
                                rt_close_pane.close_active_pane_in_last_scope(window, cx);
                            }),
                    )
                })
                .child(
                    Button::new("terminal-panel-maximize")
                        .icon(
                            Icon::new(if maximized {
                                AssetIconName::Minimize2
                            } else {
                                AssetIconName::Maximize2
                            })
                            .size_3p5(),
                        )
                        .small()
                        .ghost()
                        .tooltip(
                            if maximized {
                                rust_i18n::t!("terminal.restore_panel")
                            } else {
                                rust_i18n::t!("terminal.maximize_panel")
                            }
                            .to_string(),
                        )
                        .on_click(move |_, _, cx| {
                            rt_max.toggle_panel_maximized(cx);
                        }),
                )
                .child(
                    div()
                        .debug_selector(|| "terminal-panel-restart".into())
                        .child(
                            Button::new("terminal-panel-restart")
                                .icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                                .label(rust_i18n::t!("terminal.restart").to_string())
                                .small()
                                .ghost()
                                .on_click(move |_, window, cx| {
                                    rt_restart.restart_active_in_last_scope(
                                        dir_restart.clone(),
                                        window,
                                        cx,
                                    );
                                }),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "terminal-panel-clear".into())
                        .child(
                            Button::new("terminal-panel-clear")
                                .icon(Icon::new(AssetIconName::Ban).size_3p5())
                                .label(rust_i18n::t!("terminal.clear").to_string())
                                .small()
                                .ghost()
                                .on_click(move |_, window, cx| {
                                    rt_clear.clear_active_in_last_scope(dir.clone(), window, cx);
                                }),
                        ),
                ),
        );

    let body = render_split_node(
        &layout_root,
        active_pane_id,
        multi_pane,
        &pane_views,
        &runtime,
        cx,
    );

    div()
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .child(toolbar)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .relative()
                .child(body),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_drag_scroll_delta_responds_near_edges() {
        assert_eq!(horizontal_drag_scroll_delta(100.0, 0.0, 200.0, 200.0), 0.0);
        assert_eq!(horizontal_drag_scroll_delta(100.0, 0.0, 200.0, 400.0), 0.0);
        assert!(horizontal_drag_scroll_delta(5.0, 0.0, 200.0, 400.0) > 0.0);
        assert!(horizontal_drag_scroll_delta(195.0, 0.0, 200.0, 400.0) < 0.0);
    }
}
