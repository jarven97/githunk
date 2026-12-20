use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, ClipboardItem, Context, DragMoveEvent, FontWeight,
    MouseButton, Pixels, Point, ScrollHandle, SharedString, Window, div, px, rems,
};

use crate::host::WindowChromeOptions;
use crate::t;
use crate::types::{AppTabId, DragInsertSide, WorkspaceColor, WorkspaceColorExt as _};

pub type TitleBarActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type TitleBarTabIndexCallback = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub type TitleBarTabIdCallback = Rc<dyn Fn(AppTabId, &mut Window, &mut App)>;
pub type TitleBarTabDropCallback = Rc<dyn Fn(AppTabId, AppTabId, &mut Window, &mut App)>;
pub type TitleBarDragIndicatorCallback = Rc<dyn Fn(Option<(AppTabId, DragInsertSide)>, &mut App)>;
pub type TitleBarDragAutoScrollCallback = Rc<dyn Fn(Point<Pixels>, Bounds<Pixels>, &mut App)>;
pub type TitleBarTabIndexLookup = Rc<dyn Fn(AppTabId, &App) -> Option<usize>>;
pub type TitleBarDragIndicatorLookup = Rc<dyn Fn(&App) -> Option<(AppTabId, DragInsertSide)>>;
pub type TitleBarRepoPathCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub type TitleBarOpenWithMenuCallback =
    Rc<dyn Fn(PopupMenu, PathBuf, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;
pub type TitleBarAssignWorkspaceCallback = Rc<dyn Fn(PathBuf, Option<String>, &mut App)>;
pub type TitleBarWorkspaceIdCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type TitleBarWorkspaceColorCallback = Rc<dyn Fn(String, WorkspaceColor, &mut App)>;
pub type TitleBarWorkspaceCollapsedCallback = Rc<dyn Fn(String, bool, Option<AppTabId>, &mut App)>;

pub struct DraggedAppTabLabel(pub String);

impl Render for DraggedAppTabLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_sm()
            .bg(cx.theme().colors.accent)
            .text_color(cx.theme().colors.accent_foreground)
            .child(self.0.clone())
    }
}

#[derive(Clone)]
pub struct TitleBarWorkspaceGroup {
    pub id: String,
    pub name: String,
    pub color: WorkspaceColor,
    pub collapsed: bool,
}

#[derive(Clone)]
pub struct TitleBarTabItem {
    pub index: usize,
    pub id: AppTabId,
    pub name: String,
    pub path: Option<PathBuf>,
    pub display_path: Option<String>,
    pub can_open_external: bool,
    pub is_url_path: bool,
    pub current_workspace_id: Option<String>,
    pub remote_badge: Option<String>,
    pub remote_icon_path: Option<SharedString>,
    pub remote_icon_tooltip: Option<String>,
}

#[derive(Clone)]
pub struct TitleBarTabGroup {
    pub workspace: Option<TitleBarWorkspaceGroup>,
    pub tabs: Vec<TitleBarTabItem>,
}

pub struct TitleBarProps {
    pub active: Option<AppTabId>,
    pub groups: Vec<TitleBarTabGroup>,
    pub total_tabs: usize,
    pub last_tab_id: Option<AppTabId>,
    pub workspaces: Rc<[(String, String)]>,
    pub tab_bar_scroll: ScrollHandle,
    pub tab_drag_indicator: Option<(AppTabId, DragInsertSide)>,
    pub pending_scroll_target: Option<AppTabId>,
    pub show_tab_mode_toggle: bool,
    pub tab_mode_grouped: bool,
    pub titlebar_leading_inset: Option<Pixels>,
    pub window_chrome: WindowChromeOptions,
}

pub struct TitleBarCallbacks {
    pub on_open_hub: TitleBarActionCallback,
    pub on_open_command_palette: TitleBarActionCallback,
    pub on_open_settings: TitleBarActionCallback,
    pub on_toggle_tab_mode: Option<TitleBarActionCallback>,
    pub on_scroll_notify: Rc<dyn Fn(&mut App)>,
    pub on_activate_tab: TitleBarTabIndexCallback,
    pub on_close_tab: TitleBarTabIndexCallback,
    pub on_close_other_tabs: TitleBarTabIdCallback,
    pub on_close_tabs_to_right: TitleBarTabIdCallback,
    pub on_close_tabs_to_left: TitleBarTabIdCallback,
    pub on_close_all_tabs: TitleBarActionCallback,
    pub app_tab_index: TitleBarTabIndexLookup,
    pub current_drag_indicator: TitleBarDragIndicatorLookup,
    pub on_set_drag_indicator: TitleBarDragIndicatorCallback,
    pub on_drag_auto_scroll: TitleBarDragAutoScrollCallback,
    pub on_drop_tab: TitleBarTabDropCallback,
    pub on_drop_tab_at_indicator: TitleBarTabIdCallback,
    pub on_rename_repo: Option<TitleBarRepoPathCallback>,
    pub on_append_open_with_menu: Option<TitleBarOpenWithMenuCallback>,
    pub on_assign_repo_workspace: Option<TitleBarAssignWorkspaceCallback>,
    pub on_toggle_workspace_collapsed: Option<TitleBarWorkspaceIdCallback>,
    pub on_set_workspace_collapsed: Option<TitleBarWorkspaceCollapsedCallback>,
    pub on_edit_workspace: Option<TitleBarWorkspaceIdCallback>,
    pub on_set_workspace_color: Option<TitleBarWorkspaceColorCallback>,
    pub on_export_workspace_reviews: Option<TitleBarWorkspaceIdCallback>,
    pub on_close_workspace_tabs: Option<TitleBarWorkspaceIdCallback>,
    pub on_delete_workspace: Option<TitleBarWorkspaceIdCallback>,
}

pub fn render(
    props: TitleBarProps,
    callbacks: TitleBarCallbacks,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let is_dark = cx.theme().is_dark();
    let hover_background = if cx.theme().mode.is_dark() {
        colors.accent.opacity(0.5)
    } else {
        colors.accent
    };
    let tab_button_variant = ButtonCustomVariant::new(cx)
        .hover(cx.theme().transparent)
        .active(cx.theme().transparent);
    let hub_selected = props.active == Some(AppTabId::Hub);
    let tab_min_w = rems(8.).to_pixels(window.rem_size());
    let tab_max_w = rems(16.).to_pixels(window.rem_size());

    let on_open_hub = Rc::clone(&callbacks.on_open_hub);
    let stop_control_mouse_down = props.window_chrome.stop_titlebar_control_mouse_down;
    let pinned_hub_tab = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .h_full()
        .pr_1()
        .when(stop_control_mouse_down, |el| {
            el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
        .child(
            Button::new("titlebar-add-repository")
                .icon(Icon::new(AssetIconName::LayoutDashboard).size_4())
                .custom(tab_button_variant)
                .self_end()
                .h_9()
                .w_9()
                .rounded_t_md()
                .when(hub_selected, |btn| {
                    btn.bg(colors.accent).text_color(colors.accent_foreground)
                })
                .when(!hub_selected, |btn| btn.text_color(colors.muted_foreground))
                .tooltip(t!("hub.tab").to_string())
                .accessibility_label(t!("hub.tab").to_string())
                .on_click(move |_: &ClickEvent, window, cx| on_open_hub(window, cx)),
        )
        .child(div().h_4().w_px().ml_1().flex_shrink_0().bg(colors.border));

    let ws_group_count = props
        .groups
        .iter()
        .filter(|group| group.workspace.is_some())
        .count();
    let measured_pill_bounds: Rc<RefCell<Vec<Option<Bounds<Pixels>>>>> =
        Rc::new(RefCell::new(vec![None; ws_group_count]));
    let measured_group_bounds: Rc<RefCell<Vec<Option<Bounds<Pixels>>>>> =
        Rc::new(RefCell::new(vec![None; ws_group_count]));
    let measured_pill_edges: Rc<RefCell<Vec<StickyEdge>>> =
        Rc::new(RefCell::new(vec![StickyEdge::Natural; ws_group_count]));
    let mut sticky_pills: Vec<StickyWorkspacePillItem> = Vec::with_capacity(ws_group_count);

    let tab_bar_scroll_for_reveal = props.tab_bar_scroll.clone();
    let measured_for_reveal = Rc::clone(&measured_pill_bounds);
    let make_reveal_probe = move |group_index: Option<usize>, is_collapsed_group: bool| {
        let scroll = tab_bar_scroll_for_reveal.clone();
        let measured = Rc::clone(&measured_for_reveal);
        gpui_kit::canvas(
            |_, _, _| (),
            move |tab_bounds, _, window, _| {
                let viewport = gpui_kit::base::ScrollbarHandle::viewport_bounds(&scroll);
                if viewport.size.width <= px(0.0) || tab_bounds.size.width <= px(0.0) {
                    return;
                }
                let gap = f32::from(rems(0.25).to_pixels(window.rem_size()));
                let (left_clearance, right_clearance) = {
                    let slots = measured.borrow();
                    let left_count = match group_index {
                        Some(idx) if is_collapsed_group => idx,
                        Some(idx) => idx + 1,
                        None => slots.len(),
                    };
                    let right_start = match group_index {
                        Some(idx) => idx + 1,
                        None => slots.len(),
                    };
                    let left_sum: f32 = slots
                        .iter()
                        .take(left_count)
                        .flatten()
                        .map(|b| f32::from(b.size.width) + gap)
                        .sum();
                    let right_sum: f32 = slots
                        .iter()
                        .skip(right_start)
                        .flatten()
                        .map(|b| f32::from(b.size.width) + gap)
                        .sum();
                    (px(left_sum), px(right_sum))
                };
                let pad = px(8.0);
                let safe_left = viewport.left() + left_clearance;
                let safe_right = viewport.right() - right_clearance;
                let (target_left, target_right) = if safe_left < safe_right {
                    (safe_left, safe_right)
                } else {
                    (viewport.left(), viewport.right())
                };
                let delta = if tab_bounds.left() < target_left {
                    target_left - tab_bounds.left() + pad
                } else if tab_bounds.right() > target_right {
                    target_right - tab_bounds.right() - pad
                } else {
                    return;
                };
                let content = gpui_kit::base::ScrollbarHandle::content_size(&scroll);
                let max_offset = (content.width - viewport.size.width).max(px(0.0));
                let current_x = scroll.offset().x.clamp(-max_offset, px(0.0));
                let next_x = (current_x + delta).clamp(-max_offset, px(0.0));
                if (next_x - current_x).abs() > px(0.5) {
                    scroll.set_offset(gpui_kit::point(next_x, px(0.0)));
                    window.refresh();
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    };

    let mut rendered_elements: Vec<AnyElement> = Vec::new();
    let mut next_ws_group_idx = 0usize;
    let total_tabs = props.total_tabs;

    for group in props.groups {
        let group_accent = group.workspace.as_ref().map(|ws| ws.color.accent(is_dark));
        let mut group_elements: Vec<AnyElement> = Vec::new();
        let mut current_ws_group_idx: Option<usize> = None;

        if let Some(ws) = &group.workspace {
            let pill_idx = next_ws_group_idx;
            next_ws_group_idx += 1;
            current_ws_group_idx = Some(pill_idx);
            let ws_id = ws.id.clone();
            let ws_name = ws.name.clone();
            let ws_color = ws.color;
            let collapsed = ws.collapsed;
            let member_count = group.tabs.len();
            let accent = ws_color.accent(is_dark);
            let pill_fg = ws_color.pill_fg(is_dark);
            let toggle_id = ws_id.clone();
            let menu_ws_id = ws_id.clone();
            let pill_scroll = props.tab_bar_scroll.clone();
            let pill_click_scroll = props.tab_bar_scroll.clone();
            let pill_scroll_notify = Rc::clone(&callbacks.on_scroll_notify);
            let pill_bounds_for_click = Rc::clone(&measured_pill_bounds);
            let pill_edges_for_click = Rc::clone(&measured_pill_edges);
            let first_member_tab_id = group.tabs.first().map(|tab| tab.id);
            let pill_label = if collapsed {
                format!("{ws_name} ({member_count})")
            } else {
                ws_name.clone()
            };

            let on_toggle_ws = callbacks.on_toggle_workspace_collapsed.clone();
            let on_set_ws_collapsed = callbacks.on_set_workspace_collapsed.clone();
            let on_edit_ws = callbacks.on_edit_workspace.clone();
            let on_set_ws_color = callbacks.on_set_workspace_color.clone();
            let on_export_ws = callbacks.on_export_workspace_reviews.clone();
            let on_toggle_ws_menu = callbacks.on_toggle_workspace_collapsed.clone();
            let on_close_ws_tabs = callbacks.on_close_workspace_tabs.clone();
            let on_delete_ws = callbacks.on_delete_workspace.clone();

            let pill = div()
                .id(SharedString::from(format!("tabbar-ws-group:{ws_id}")))
                .debug_selector(|| "tabbar-ws-group-pill".into())
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .h_6()
                .px_2()
                .rounded_md()
                .bg(accent)
                .text_color(pill_fg)
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .child(pill_label.clone())
                .on_scroll(move |event, window, cx| {
                    let Some(delta) =
                        tab_bar_scroll_delta_x(event.delta, window.line_height(), false)
                    else {
                        return;
                    };
                    let content = gpui_kit::base::ScrollbarHandle::content_size(&pill_scroll);
                    let viewport = gpui_kit::base::ScrollbarHandle::viewport_bounds(&pill_scroll);
                    let max_offset = (content.width - viewport.size.width).max(px(0.0));
                    let current = pill_scroll.offset().x.clamp(-max_offset, px(0.0));
                    let next = (current + delta).clamp(-max_offset, px(0.0));
                    if next != current {
                        pill_scroll.set_offset(gpui_kit::point(next, px(0.0)));
                        pill_scroll_notify(cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    if stop_control_mouse_down {
                        cx.stop_propagation();
                    }
                    let edge = pill_edges_for_click
                        .borrow()
                        .get(pill_idx)
                        .copied()
                        .unwrap_or(StickyEdge::Natural);
                    if edge != StickyEdge::Natural {
                        let viewport =
                            gpui_kit::base::ScrollbarHandle::viewport_bounds(&pill_click_scroll);
                        let content =
                            gpui_kit::base::ScrollbarHandle::content_size(&pill_click_scroll);
                        let gap = f32::from(rems(0.25).to_pixels(window.rem_size()));
                        let natural_xs_and_widths: Vec<(f32, f32)> = pill_bounds_for_click
                            .borrow()
                            .iter()
                            .map(|slot| {
                                slot.map(|b| (f32::from(b.left()), f32::from(b.size.width)))
                                    .unwrap_or((0.0, 0.0))
                            })
                            .collect();
                        if let Some(next_x) = compute_workspace_pill_jump_scroll_x(
                            &natural_xs_and_widths,
                            pill_idx,
                            f32::from(viewport.left()),
                            f32::from(viewport.size.width),
                            f32::from(content.width),
                            f32::from(pill_click_scroll.offset().x),
                            gap,
                        ) {
                            pill_click_scroll.set_offset(gpui_kit::point(px(next_x), px(0.0)));
                        }
                        if collapsed && let Some(cb) = &on_set_ws_collapsed {
                            cb(toggle_id.clone(), false, first_member_tab_id, cx);
                        }
                        window.refresh();
                    } else if let Some(cb) = &on_toggle_ws {
                        cb(toggle_id.clone(), window, cx);
                    }
                })
                .context_menu(move |mut menu, _window, _cx| {
                    if let Some(cb) = on_edit_ws.clone() {
                        let id_edit = menu_ws_id.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t!("workspace.edit").to_string())
                                .icon(AssetIconName::Settings)
                                .on_click(move |_, window, cx| {
                                    cb(id_edit.clone(), window, cx);
                                }),
                        );
                    }
                    if let Some(cb_color) = on_set_ws_color.clone() {
                        menu = menu.separator();
                        for color in WorkspaceColor::ALL {
                            let cb = Rc::clone(&cb_color);
                            let id_color = menu_ws_id.clone();
                            menu = menu.item(
                                PopupMenuItem::new(color.label())
                                    .checked(color == ws_color)
                                    .on_click(move |_, _, cx| {
                                        cb(id_color.clone(), color, cx);
                                    }),
                            );
                        }
                    }
                    menu = menu.separator();
                    if let Some(cb) = on_export_ws.clone() {
                        let id_export = menu_ws_id.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t!("workspace.export_reviews").to_string())
                                .icon(AssetIconName::Download)
                                .on_click(move |_, window, cx| {
                                    cb(id_export.clone(), window, cx);
                                }),
                        );
                    }
                    if let Some(cb) = on_toggle_ws_menu.clone() {
                        let id_toggle = menu_ws_id.clone();
                        menu = menu.item(
                            PopupMenuItem::new(
                                if collapsed {
                                    t!("workspace.expand_group")
                                } else {
                                    t!("workspace.collapse_group")
                                }
                                .to_string(),
                            )
                            .on_click(move |_, window, cx| {
                                cb(id_toggle.clone(), window, cx);
                            }),
                        );
                    }
                    if let Some(cb) = on_close_ws_tabs.clone() {
                        let id_close = menu_ws_id.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t!("workspace.close_group_tabs").to_string())
                                .on_click(move |_, window, cx| {
                                    cb(id_close.clone(), window, cx);
                                }),
                        );
                    }
                    if let Some(cb) = on_delete_ws.clone() {
                        let id_delete = menu_ws_id.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t!("workspace.delete").to_string()).on_click(
                                move |_, window, cx| {
                                    cb(id_delete.clone(), window, cx);
                                },
                            ),
                        );
                    }
                    menu
                })
                .occlude(true);

            let debug_ws_id = ws_id.clone();
            let pill_wrapper = div()
                .size_full()
                .debug_selector(move || format!("tabbar-ws-group-pill:{debug_ws_id}"))
                .child(pill);
            sticky_pills.push(StickyWorkspacePillItem {
                element: pill_wrapper.into_any_element(),
                accent,
                show_underline: !collapsed,
            });

            let bounds_slot = Rc::clone(&measured_pill_bounds);
            let pill_placeholder = div()
                .relative()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .h_6()
                .px_2()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .opacity(0.0)
                .child(pill_label)
                .child(
                    gpui_kit::canvas(
                        move |bounds, _, _| {
                            let mut slots = bounds_slot.borrow_mut();
                            if let Some(slot) = slots.get_mut(pill_idx) {
                                *slot = Some(bounds);
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0()
                    .size_full(),
                );
            let group_has_pending_target = props
                .pending_scroll_target
                .is_some_and(|target| group.tabs.iter().any(|tab| tab.id == target));
            if collapsed {
                let pill_el = div()
                    .relative()
                    .flex()
                    .flex_shrink_0()
                    .h_9()
                    .items_center()
                    .child(pill_placeholder)
                    .when(group_has_pending_target, |el| {
                        el.child(make_reveal_probe(Some(pill_idx), true))
                    })
                    .into_any_element();
                rendered_elements.push(pill_el);
                continue;
            }
            group_elements.push(pill_placeholder.into_any_element());
        }

        for tab in group.tabs {
            let index = tab.index;
            let id = tab.id;
            let name = tab.name;
            let path = tab.path;
            let display_path = tab.display_path;
            let can_open_external = tab.can_open_external;
            let is_url_path = tab.is_url_path;
            let selected = props.active == Some(id);
            let key = id.key();
            let element_kind = match id {
                AppTabId::Repository(_) => "repo-tab",
                _ => "tool-tab",
            };
            let container_kind = match id {
                AppTabId::Repository(_) => "repo-tab-container",
                _ => "tool-tab-container",
            };
            let hover_group = SharedString::from(format!("app-tab-{key}"));
            let drag_label = name.clone();
            let indicator_side = props
                .tab_drag_indicator
                .filter(|&(target, _)| target == id)
                .map(|(_, side)| side);
            let menu_path = path.clone();
            let menu_display_path = display_path.clone();
            let menu_ws_list = Rc::clone(&props.workspaces);
            let current_repo_ws_id = tab.current_workspace_id;
            let remote_badge = tab.remote_badge;
            let remote_icon_path = tab.remote_icon_path;
            let remote_icon_tooltip = tab.remote_icon_tooltip;
            let only_hub_tab = total_tabs == 1 && id == AppTabId::Hub;

            let lookup_index = Rc::clone(&callbacks.app_tab_index);
            let lookup_indicator = Rc::clone(&callbacks.current_drag_indicator);
            let set_indicator = Rc::clone(&callbacks.on_set_drag_indicator);
            let on_drop_tab = Rc::clone(&callbacks.on_drop_tab);
            let on_activate = Rc::clone(&callbacks.on_activate_tab);
            let on_close = Rc::clone(&callbacks.on_close_tab);

            let menu_lookup_index = Rc::clone(&callbacks.app_tab_index);
            let menu_close = Rc::clone(&callbacks.on_close_tab);
            let menu_others = Rc::clone(&callbacks.on_close_other_tabs);
            let menu_right = Rc::clone(&callbacks.on_close_tabs_to_right);
            let menu_left = Rc::clone(&callbacks.on_close_tabs_to_left);
            let menu_all = Rc::clone(&callbacks.on_close_all_tabs);
            let menu_rename = callbacks.on_rename_repo.clone();
            let menu_open_with = callbacks.on_append_open_with_menu.clone();
            let menu_assign_ws = callbacks.on_assign_repo_workspace.clone();

            let tab_el = div()
                .id((container_kind, key))
                .group(hover_group.clone())
                .relative()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .h_9()
                .min_w(tab_min_w)
                .max_w(tab_max_w)
                .items_center()
                .rounded_t_md()
                .when(stop_control_mouse_down, |tab| {
                    tab.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                })
                .when(selected, |tab| tab.bg(colors.accent))
                .when(!selected, |tab| {
                    tab.group_hover(hover_group.clone(), |tab| tab.bg(hover_background))
                })
                .on_drag(id, move |_, _, _, cx| {
                    cx.new(|_| DraggedAppTabLabel(drag_label.clone()))
                })
                .on_drag_move::<AppTabId>(move |event: &DragMoveEvent<AppTabId>, _, cx| {
                    let pos = event.event.position;
                    let hit = pos.y >= event.bounds.top() - px(4.0)
                        && pos.y <= event.bounds.bottom() + px(4.0)
                        && pos.x >= event.bounds.left() - px(2.0)
                        && pos.x <= event.bounds.right() + px(2.0);
                    let current = lookup_indicator(cx);
                    if !hit {
                        let handing_to_trailing = index + 1 == total_tabs
                            && current == Some((id, DragInsertSide::After))
                            && pos.x >= event.bounds.right()
                            && pos.y >= event.bounds.top() - px(8.0)
                            && pos.y <= event.bounds.bottom() + px(8.0);
                        if !handing_to_trailing && current.is_some_and(|(target, _)| target == id) {
                            set_indicator(None, cx);
                        }
                        return;
                    }
                    let dragged = *event.drag(cx);
                    let next = if dragged == id {
                        None
                    } else {
                        let dragged_index = lookup_index(dragged, cx);
                        let side = if dragged_index.is_some_and(|from| from + 1 == index) {
                            DragInsertSide::After
                        } else if dragged_index.is_some_and(|from| index + 1 == from)
                            || pos.x < event.bounds.center().x
                        {
                            DragInsertSide::Before
                        } else {
                            DragInsertSide::After
                        };
                        Some((id, side))
                    };
                    if current != next {
                        set_indicator(next, cx);
                    }
                })
                .on_drop(move |dragged: &AppTabId, window, cx| {
                    on_drop_tab(*dragged, id, window, cx);
                })
                .when_some(indicator_side, |tab, side| {
                    let bar = div()
                        .absolute()
                        .top_1()
                        .bottom_1()
                        .w(px(2.0))
                        .rounded_full()
                        .bg(colors.primary);
                    let bar = match side {
                        DragInsertSide::Before => bar.left(px(-2.0)),
                        DragInsertSide::After => bar.right(px(-2.0)),
                    };
                    tab.child(bar)
                })
                .context_menu(move |mut menu, window, cx| {
                    let lookup = Rc::clone(&menu_lookup_index);
                    let cb_close = Rc::clone(&menu_close);
                    let cb_others = Rc::clone(&menu_others);
                    let cb_right = Rc::clone(&menu_right);
                    let cb_left = Rc::clone(&menu_left);
                    let cb_all = Rc::clone(&menu_all);

                    if !only_hub_tab {
                        menu =
                            menu.item(PopupMenuItem::new(t!("tabs.close").to_string()).on_click(
                                move |_, window, cx| {
                                    if let Some(i) = lookup(id, cx) {
                                        cb_close(i, window, cx);
                                    }
                                },
                            ));
                    }
                    menu = menu
                        .item(
                            PopupMenuItem::new(t!("tabs.close_others").to_string())
                                .disabled(total_tabs <= 1)
                                .on_click(move |_, window, cx| {
                                    cb_others(id, window, cx);
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t!("tabs.close_to_right").to_string())
                                .disabled(index + 1 >= total_tabs)
                                .on_click(move |_, window, cx| {
                                    cb_right(id, window, cx);
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t!("tabs.close_to_left").to_string())
                                .disabled(index == 0)
                                .on_click(move |_, window, cx| {
                                    cb_left(id, window, cx);
                                }),
                        );
                    if !only_hub_tab {
                        menu = menu.item(
                            PopupMenuItem::new(t!("tabs.close_all").to_string()).on_click(
                                move |_, window, cx| {
                                    cb_all(window, cx);
                                },
                            ),
                        );
                    }
                    if let Some(repo_path) = menu_path.clone() {
                        menu = menu.separator();
                        if let Some(cb_rename) = menu_rename.clone() {
                            let rename_path = repo_path.clone();
                            menu = menu.item(
                                PopupMenuItem::new(t!("hub.rename_repo").to_string())
                                    .icon(AssetIconName::Pencil)
                                    .on_click(move |_, window, cx| {
                                        cb_rename(rename_path.clone(), window, cx);
                                    }),
                            );
                        }
                        let copy_value = menu_display_path
                            .clone()
                            .unwrap_or_else(|| repo_path.display().to_string());
                        let copy_label = if is_url_path {
                            t!("hub.copy_repo_url")
                        } else {
                            t!("hub.copy_repo_path")
                        };
                        menu = menu.item(
                            PopupMenuItem::new(copy_label.to_string())
                                .icon(AssetIconName::Copy)
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_value.clone(),
                                    ));
                                }),
                        );
                        if can_open_external && let Some(cb_open_with) = &menu_open_with {
                            menu = cb_open_with(menu, repo_path.clone(), window, cx);
                        }
                        if !menu_ws_list.is_empty()
                            && let Some(cb_assign) = menu_assign_ws.clone()
                        {
                            menu = menu.separator();
                            for (ws_id, ws_name) in menu_ws_list.iter() {
                                let cb = Rc::clone(&cb_assign);
                                let assign_path = repo_path.clone();
                                let target_ws_id = ws_id.clone();
                                let is_member =
                                    current_repo_ws_id.as_deref() == Some(ws_id.as_str());
                                menu = menu.item(
                                    PopupMenuItem::new(format!(
                                        "{}: {}",
                                        t!("workspace.move_to"),
                                        ws_name
                                    ))
                                    .checked(is_member)
                                    .on_click(
                                        move |_, _, cx| {
                                            cb(assign_path.clone(), Some(target_ws_id.clone()), cx);
                                        },
                                    ),
                                );
                            }
                            if current_repo_ws_id.is_some() {
                                let cb = Rc::clone(&cb_assign);
                                let unassign_path = repo_path;
                                menu = menu.item(
                                    PopupMenuItem::new(
                                        t!("workspace.remove_from_group").to_string(),
                                    )
                                    .on_click(
                                        move |_, _, cx| {
                                            cb(unassign_path.clone(), None, cx);
                                        },
                                    ),
                                );
                            }
                        }
                    }
                    menu
                })
                .occlude(true)
                .child({
                    let on_activate_btn = Rc::clone(&on_activate);
                    let tooltip_path = display_path
                        .or_else(|| path.map(|p| p.display().to_string()));
                    Button::new((element_kind, key))
                        .label(name.clone())
                        .custom(tab_button_variant)
                        .large()
                        .h_full()
                        .when(only_hub_tab, |button| button.px_3())
                        .when(!only_hub_tab, |button| button.pl_3().pr_1())
                        .flex_1()
                        .min_w_0()
                        .when_some(tooltip_path, |button, tip| {
                            button
                                .tooltip(tip.clone())
                                .accessibility_label(format!("{name}: {tip}"))
                        })
                        .when(selected, |tab| tab.text_color(colors.accent_foreground))
                        .when(!selected, |tab| tab.text_color(colors.muted_foreground))
                        .on_click(move |_: &ClickEvent, window, cx| {
                            on_activate_btn(index, window, cx);
                        })
                })
                .when_some(remote_icon_path, |tab, icon_path| {
                    let icon_id = SharedString::from(format!("tab-origin-icon-{}", key));
                    let tooltip_text = remote_icon_tooltip.clone();
                    let on_activate_icon = Rc::clone(&on_activate);
                    let icon_color = if selected {
                        colors.accent_foreground
                    } else {
                        colors.muted_foreground
                    };
                    tab.child(
                        div()
                            .id(icon_id)
                            .mr_1()
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .text_color(icon_color)
                            .on_click(move |_, window, cx| {
                                on_activate_icon(index, window, cx);
                            })
                            .when_some(tooltip_text, |el, tip| {
                                el.tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                        .build(window, cx)
                                })
                            })
                            .child(Icon::empty().path(icon_path).size_3p5()),
                    )
                })
                .when_some(remote_badge, |tab, badge| {
                    let on_activate_badge = Rc::clone(&on_activate);
                    tab.child(
                        div()
                            .id(SharedString::from(format!("tab-origin-badge-{key}")))
                            .px_1p5()
                            .py(px(1.0))
                            .mr_1()
                            .rounded_sm()
                            .bg(colors.secondary)
                            .border_1()
                            .border_color(colors.border)
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .flex_shrink_0()
                            .cursor_pointer()
                            .on_click(move |_, window, cx| {
                                on_activate_badge(index, window, cx);
                            })
                            .child(badge),
                    )
                })
                .when(!only_hub_tab, |tab| {
                    tab.child(
                        div()
                            .flex_shrink_0()
                            .when(id == AppTabId::Hub, |close| {
                                close.debug_selector(|| "close-hub-tab".into())
                            })
                            .when(!selected, |close| {
                                close
                                    .opacity(0.)
                                    .group_hover(hover_group, |close| close.opacity(1.))
                            })
                            .child(
                                Button::new(("close-app-tab", key))
                                    .icon(Icon::new(AssetIconName::X))
                                    .custom(tab_button_variant)
                                    .small()
                                    .mr_1p5()
                                    .flex_shrink_0()
                                    .accessibility_label(
                                        t!("titlebar.close_tab", name = name).to_string(),
                                    )
                                    .when(selected, |tab| tab.text_color(colors.accent_foreground))
                                    .when(!selected, |tab| tab.text_color(colors.muted_foreground))
                                    .on_click(move |_: &ClickEvent, window, cx| {
                                        cx.stop_propagation();
                                        on_close(index, window, cx);
                                    }),
                            ),
                    )
                });

            let tab_el = if props.pending_scroll_target == Some(id) {
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(tab_el)
                    .child(make_reveal_probe(current_ws_group_idx, false))
                    .into_any_element()
            } else {
                tab_el.into_any_element()
            };
            if group.workspace.is_some() {
                group_elements.push(tab_el);
            } else {
                rendered_elements.push(tab_el);
            }
        }

        if let Some(accent) = group_accent {
            let group_bounds_slot = Rc::clone(&measured_group_bounds);
            let group_idx = current_ws_group_idx;
            rendered_elements.push(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .h_9()
                    .items_center()
                    .relative()
                    .gap_1()
                    .children(group_elements)
                    .when_some(group_idx, |group_div, idx| {
                        group_div.child(
                            gpui_kit::canvas(
                                move |bounds, _, _| {
                                    let mut slots = group_bounds_slot.borrow_mut();
                                    if let Some(slot) = slots.get_mut(idx) {
                                        *slot = Some(bounds);
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0()
                            .size_full(),
                        )
                    })
                    .child(
                        div()
                            .debug_selector(|| "tabbar-ws-group-underline".into())
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(px(2.0))
                            .bg(accent),
                    )
                    .into_any_element(),
            );
        }
    }

    let scroll_for_viewport = props.tab_bar_scroll.clone();
    let scroll_notify_viewport = Rc::clone(&callbacks.on_scroll_notify);
    let drag_auto_scroll = Rc::clone(&callbacks.on_drag_auto_scroll);
    let trailing_lookup_indicator = Rc::clone(&callbacks.current_drag_indicator);
    let trailing_set_indicator = Rc::clone(&callbacks.on_set_drag_indicator);
    let trailing_drop = Rc::clone(&callbacks.on_drop_tab_at_indicator);

    let tab_bar = div()
        .debug_selector(|| "app-tab-bar".into())
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .child(pinned_hub_tab)
        .child(
            div()
                .id("app-tabs-viewport-wrapper")
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .on_scroll(move |event, window, cx| {
                    let Some(delta) =
                        tab_bar_scroll_delta_x(event.delta, window.line_height(), true)
                    else {
                        return;
                    };
                    let content =
                        gpui_kit::base::ScrollbarHandle::content_size(&scroll_for_viewport);
                    let viewport =
                        gpui_kit::base::ScrollbarHandle::viewport_bounds(&scroll_for_viewport);
                    let max_offset = (content.width - viewport.size.width).max(px(0.0));
                    let current = scroll_for_viewport.offset().x.clamp(-max_offset, px(0.0));
                    let next = (current + delta).clamp(-max_offset, px(0.0));
                    if next != current {
                        scroll_for_viewport.set_offset(gpui_kit::point(next, px(0.0)));
                        scroll_notify_viewport(cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                })
                .child(
                    div()
                        .id("app-tabs-viewport")
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_row()
                        .items_end()
                        .gap_1()
                        .overflow_x_scroll()
                        .lock_scroll_axis()
                        .track_scroll(&props.tab_bar_scroll)
                        .on_drag_move::<AppTabId>(move |event: &DragMoveEvent<AppTabId>, _, cx| {
                            drag_auto_scroll(event.event.position, event.bounds, cx);
                        })
                        .children(rendered_elements)
                        .when_some(props.last_tab_id, |viewport, last_id| {
                            viewport.child(
                                div()
                                    .id("app-tabs-trailing-drop")
                                    .flex_1()
                                    .min_w(px(24.0))
                                    .h_full()
                                    .on_drag_move::<AppTabId>(
                                        move |event: &DragMoveEvent<AppTabId>, _, cx| {
                                            let pos = event.event.position;
                                            let in_y = pos.y >= event.bounds.top() - px(8.0)
                                                && pos.y <= event.bounds.bottom() + px(8.0);
                                            let in_trailing = in_y
                                                && pos.x >= event.bounds.left() - px(4.0)
                                                && pos.x <= event.bounds.right() + px(64.0);
                                            let current = trailing_lookup_indicator(cx);
                                            if in_trailing {
                                                let dragged = *event.drag(cx);
                                                let next = (dragged != last_id)
                                                    .then_some((last_id, DragInsertSide::After));
                                                if current != next {
                                                    trailing_set_indicator(next, cx);
                                                }
                                            } else if (!in_y
                                                || pos.x > event.bounds.right() + px(64.0))
                                                && current == Some((last_id, DragInsertSide::After))
                                            {
                                                trailing_set_indicator(None, cx);
                                            }
                                        },
                                    )
                                    .on_drop(move |dragged: &AppTabId, window, cx| {
                                        trailing_drop(*dragged, window, cx);
                                    }),
                            )
                        }),
                )
                .when(!sticky_pills.is_empty(), |wrapper| {
                    wrapper.child(StickyWorkspaceTagsOverlay {
                        measured_bounds: measured_pill_bounds,
                        measured_group_bounds,
                        measured_edges: measured_pill_edges,
                        pills: sticky_pills,
                        backdrop_color: colors.title_bar,
                        divider_color: colors.border.opacity(0.6),
                    })
                }),
        );

    let on_open_command_palette = Rc::clone(&callbacks.on_open_command_palette);
    let on_open_settings = Rc::clone(&callbacks.on_open_settings);
    let on_toggle_tab_mode = callbacks.on_toggle_tab_mode.clone();
    let tab_mode_grouped = props.tab_mode_grouped;

    let titlebar_actions = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .pl_2()
        .when(stop_control_mouse_down, |actions| {
            actions.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
        .when(!cfg!(target_os = "windows"), |actions| actions.pr_2())
        .when(cfg!(target_os = "windows"), |actions| {
            actions.pr(rems(10.5).to_pixels(window.rem_size()))
        })
        .when(
            props.show_tab_mode_toggle && on_toggle_tab_mode.is_some(),
            |actions| {
                let cb = on_toggle_tab_mode.expect("checked is_some");
                actions
                    .child(
                        Button::new("titlebar-tab-bar-mode")
                            .icon(Icon::new(if tab_mode_grouped {
                                AssetIconName::Layers
                            } else {
                                AssetIconName::PanelTop
                            }))
                            .ghost()
                            .p_0()
                            .tooltip(
                                if tab_mode_grouped {
                                    t!("workspace.tab_mode_grouped")
                                } else {
                                    t!("workspace.tab_mode_flat")
                                }
                                .to_string(),
                            )
                            .accessibility_label(
                                if tab_mode_grouped {
                                    t!("workspace.tab_mode_grouped")
                                } else {
                                    t!("workspace.tab_mode_flat")
                                }
                                .to_string(),
                            )
                            .on_click(move |_: &ClickEvent, window, cx| cb(window, cx)),
                    )
                    .child(div().h_3p5().w_px().flex_shrink_0().bg(colors.border))
            },
        )
        .child(
            Button::new("titlebar-command-palette")
                .icon(Icon::new(AssetIconName::Search))
                .ghost()
                .p_0()
                .tooltip(t!("command_palette.tooltip").to_string())
                .accessibility_label(t!("command_palette.title").to_string())
                .on_click(move |_: &ClickEvent, window, cx| {
                    on_open_command_palette(window, cx);
                }),
        )
        .child(div().h_3p5().w_px().flex_shrink_0().bg(colors.border))
        .child(
            Button::new("titlebar-settings")
                .ghost()
                .size_8()
                .p_0()
                .icon(Icon::new(AssetIconName::Settings))
                .tooltip(t!("settings.title").to_string())
                .accessibility_label(t!("settings.title").to_string())
                .on_click(move |_: &ClickEvent, window, cx| {
                    on_open_settings(window, cx);
                }),
        );

    let root_drop = Rc::clone(&callbacks.on_drop_tab_at_indicator);
    div()
        .debug_selector(|| "app-titlebar".into())
        .w_full()
        .h_10()
        .relative()
        .flex_shrink_0()
        .on_drop(move |dragged: &AppTabId, window, cx| {
            root_drop(*dragged, window, cx);
        })
        .child(
            TitleBar::new()
                .h_10()
                .when_some(
                    effective_titlebar_leading_inset(
                        props.titlebar_leading_inset,
                        props.window_chrome,
                        cfg!(target_os = "macos"),
                        window.is_fullscreen(),
                    ),
                    |bar, inset| bar.pl(inset),
                )
                .child(tab_bar)
                .child(titlebar_actions),
        )
        .into_any_element()
}

fn effective_titlebar_leading_inset(
    leading_inset: Option<Pixels>,
    window_chrome: WindowChromeOptions,
    is_macos: bool,
    is_fullscreen: bool,
) -> Option<Pixels> {
    if window_chrome.collapse_fullscreen_titlebar_inset && is_macos && is_fullscreen {
        Some(px(0.0))
    } else {
        leading_inset
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StickyEdge {
    Natural,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct StickyPillPlacement {
    x: f32,
    edge: StickyEdge,
}

fn compute_sticky_workspace_pill_xs(
    natural_xs_and_widths: &[(f32, f32)],
    viewport_left: f32,
    viewport_right: f32,
    gap: f32,
) -> Vec<StickyPillPlacement> {
    let count = natural_xs_and_widths.len();
    if count == 0 {
        return Vec::new();
    }
    let mut left_prefix = vec![0.0f32; count];
    let mut acc = 0.0f32;
    for (i, &(_, w)) in natural_xs_and_widths.iter().enumerate() {
        left_prefix[i] = acc;
        acc += w + gap;
    }
    let mut right_suffix = vec![0.0f32; count];
    let mut acc = 0.0f32;
    for i in (0..count).rev() {
        right_suffix[i] = acc;
        acc += natural_xs_and_widths[i].1 + gap;
    }
    natural_xs_and_widths
        .iter()
        .enumerate()
        .map(|(i, &(nat_x, width))| {
            let min_x = viewport_left + left_prefix[i];
            let max_x = viewport_right - width - right_suffix[i];
            let x = if min_x <= max_x {
                nat_x.clamp(min_x, max_x)
            } else {
                min_x
            };
            let edge = if x > nat_x + 0.5 {
                StickyEdge::Left
            } else if x < nat_x - 0.5 {
                StickyEdge::Right
            } else {
                StickyEdge::Natural
            };
            StickyPillPlacement { x, edge }
        })
        .collect()
}

fn compute_workspace_pill_jump_scroll_x(
    natural_xs_and_widths: &[(f32, f32)],
    target_idx: usize,
    viewport_left: f32,
    viewport_width: f32,
    content_width: f32,
    current_scroll_x: f32,
    gap: f32,
) -> Option<f32> {
    let &(nat_x, _) = natural_xs_and_widths.get(target_idx)?;
    if viewport_width <= 0.0 {
        return None;
    }
    let left_prefix: f32 = natural_xs_and_widths
        .iter()
        .take(target_idx)
        .map(|&(_, w)| w + gap)
        .sum();
    let target_left = viewport_left + left_prefix;
    let delta = target_left - nat_x;
    let max_offset = (content_width - viewport_width).max(0.0);
    let clamped_current = current_scroll_x.clamp(-max_offset, 0.0);
    Some((clamped_current + delta).clamp(-max_offset, 0.0))
}

fn tab_bar_scroll_delta_x(
    delta: gpui_kit::ScrollDelta,
    line_height: Pixels,
    only_vertical_fallback: bool,
) -> Option<Pixels> {
    match delta {
        gpui_kit::ScrollDelta::Pixels(pixels) => {
            if pixels.x != px(0.0) {
                (!only_vertical_fallback).then_some(pixels.x)
            } else if pixels.y != px(0.0) {
                Some(pixels.y)
            } else {
                None
            }
        }
        gpui_kit::ScrollDelta::Lines(lines) => {
            if lines.x != 0.0 {
                (!only_vertical_fallback).then(|| line_height * lines.x)
            } else if lines.y != 0.0 {
                Some(line_height * lines.y)
            } else {
                None
            }
        }
    }
}

fn compute_stuck_underline_span(
    edge: StickyEdge,
    pill_x: f32,
    pill_width: f32,
    group_x_range: Option<(f32, f32)>,
    left_rail_right: Option<f32>,
    right_rail_left: Option<f32>,
    is_innermost_on_edge: bool,
) -> (f32, f32) {
    let mut start = pill_x;
    let mut end = pill_x + pill_width;
    if !is_innermost_on_edge {
        return (start, end);
    }
    if let Some((group_left, group_right)) = group_x_range {
        match edge {
            StickyEdge::Left => {
                if let Some(rail_right) = left_rail_right
                    && group_right > end
                {
                    end = group_right.min(rail_right);
                }
            }
            StickyEdge::Right => {
                if let Some(rail_left) = right_rail_left
                    && group_left < start
                {
                    start = group_left.max(rail_left);
                }
            }
            StickyEdge::Natural => {}
        }
    }
    (start, end)
}

struct StickyWorkspacePillItem {
    element: AnyElement,
    accent: gpui_kit::Hsla,
    show_underline: bool,
}

struct StickyWorkspaceTagsOverlay {
    measured_bounds: Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>,
    measured_group_bounds: Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>,
    measured_edges: Rc<RefCell<Vec<StickyEdge>>>,
    pills: Vec<StickyWorkspacePillItem>,
    backdrop_color: gpui_kit::Hsla,
    divider_color: gpui_kit::Hsla,
}

struct StickyWorkspaceTagsPrepaint {
    viewport_bounds: Bounds<Pixels>,
    left_rail: Option<Bounds<Pixels>>,
    right_rail: Option<Bounds<Pixels>>,
    stuck_underlines: Vec<(Bounds<Pixels>, gpui_kit::Hsla)>,
    painted_indices: Vec<usize>,
}

impl gpui_kit::Element for StickyWorkspaceTagsOverlay {
    type RequestLayoutState = ();
    type PrepaintState = Option<StickyWorkspaceTagsPrepaint>;

    fn id(&self) -> Option<gpui_kit::ElementId> {
        Some(gpui_kit::ElementId::Name(
            "tabbar-sticky-workspace-tags-overlay".into(),
        ))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    #[allow(clippy::field_reassign_with_default)]
    fn request_layout(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui_kit::LayoutId, Self::RequestLayoutState) {
        let mut style = gpui_kit::Style::default();
        style.position = gpui_kit::Position::Absolute;
        style.inset.top = px(0.0).into();
        style.inset.left = px(0.0).into();
        style.size = gpui_kit::size(
            gpui_kit::relative(1.0).into(),
            gpui_kit::relative(1.0).into(),
        );
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if bounds.size.width <= px(0.0) || self.pills.is_empty() {
            return None;
        }
        let measured = self.measured_bounds.borrow();
        let mut active_indices = Vec::with_capacity(self.pills.len());
        let mut nat_bounds_list = Vec::with_capacity(self.pills.len());
        let mut nat_pairs = Vec::with_capacity(self.pills.len());
        for idx in 0..self.pills.len() {
            if let Some(nat) = measured.get(idx).and_then(|slot| *slot) {
                active_indices.push(idx);
                nat_bounds_list.push(nat);
                nat_pairs.push((f32::from(nat.origin.x), f32::from(nat.size.width)));
            }
        }
        drop(measured);
        if active_indices.is_empty() {
            return None;
        }

        let gap = f32::from(rems(0.25).to_pixels(window.rem_size()));
        let viewport_left = f32::from(bounds.left());
        let viewport_right = f32::from(bounds.right());
        let placements =
            compute_sticky_workspace_pill_xs(&nat_pairs, viewport_left, viewport_right, gap);

        let mut max_left_stuck_right: Option<f32> = None;
        let mut min_right_stuck_left: Option<f32> = None;
        for (&(_, width), placement) in nat_pairs.iter().zip(placements.iter()) {
            match placement.edge {
                StickyEdge::Left => {
                    let right = placement.x + width;
                    max_left_stuck_right = Some(match max_left_stuck_right {
                        Some(prev) => prev.max(right),
                        None => right,
                    });
                }
                StickyEdge::Right => {
                    min_right_stuck_left = Some(match min_right_stuck_left {
                        Some(prev) => prev.min(placement.x),
                        None => placement.x,
                    });
                }
                StickyEdge::Natural => {}
            }
        }

        let left_rail = max_left_stuck_right.and_then(|right_edge| {
            let rail_right = (right_edge + gap).min(viewport_right);
            let width = rail_right - viewport_left;
            (width > 0.0)
                .then(|| Bounds::new(bounds.origin, gpui_kit::size(px(width), bounds.size.height)))
        });
        let left_rail_right = left_rail
            .map(|r| f32::from(r.right()))
            .unwrap_or(viewport_left);
        let right_rail = min_right_stuck_left.and_then(|left_edge| {
            let rail_left = (left_edge - gap).max(left_rail_right);
            let width = viewport_right - rail_left;
            (width > 0.0).then(|| {
                Bounds::new(
                    gpui_kit::point(px(rail_left), bounds.origin.y),
                    gpui_kit::size(px(width), bounds.size.height),
                )
            })
        });

        let last_left_pos = placements.iter().rposition(|p| p.edge == StickyEdge::Left);
        let first_right_pos = placements.iter().position(|p| p.edge == StickyEdge::Right);
        let left_rail_right_opt = left_rail.map(|r| f32::from(r.right()));
        let right_rail_left_opt = right_rail.map(|r| f32::from(r.left()));
        let group_bounds_snapshot = self.measured_group_bounds.borrow();

        let mut stuck_underlines = Vec::new();
        window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
            if let Some(rail) = left_rail {
                window.insert_hitbox(rail, gpui_kit::HitboxBehavior::BlockMouse);
            }
            if let Some(rail) = right_rail {
                window.insert_hitbox(rail, gpui_kit::HitboxBehavior::BlockMouse);
            }
            {
                let mut edges = self.measured_edges.borrow_mut();
                edges.fill(StickyEdge::Natural);
                for (&pill_idx, &placement) in active_indices.iter().zip(placements.iter()) {
                    if let Some(slot) = edges.get_mut(pill_idx) {
                        *slot = placement.edge;
                    }
                }
            }
            for (pos, ((&pill_idx, &nat), &placement)) in active_indices
                .iter()
                .zip(nat_bounds_list.iter())
                .zip(placements.iter())
                .enumerate()
            {
                let item = &mut self.pills[pill_idx];
                let available = gpui_kit::size(
                    gpui_kit::AvailableSpace::Definite(nat.size.width),
                    gpui_kit::AvailableSpace::Definite(nat.size.height),
                );
                item.element.layout_as_root(available, window, cx);
                item.element.prepaint_at(
                    gpui_kit::point(px(placement.x), nat.origin.y),
                    window,
                    cx,
                );
                if placement.edge != StickyEdge::Natural && item.show_underline {
                    let group_bounds = group_bounds_snapshot.get(pill_idx).and_then(|slot| *slot);
                    let is_innermost = match placement.edge {
                        StickyEdge::Left => last_left_pos == Some(pos),
                        StickyEdge::Right => first_right_pos == Some(pos),
                        StickyEdge::Natural => false,
                    };
                    let group_x_range =
                        group_bounds.map(|g| (f32::from(g.left()), f32::from(g.right())));
                    let (u_start, u_end) = compute_stuck_underline_span(
                        placement.edge,
                        placement.x,
                        f32::from(nat.size.width),
                        group_x_range,
                        left_rail_right_opt,
                        right_rail_left_opt,
                        is_innermost,
                    );
                    let underline_bottom =
                        group_bounds.map(|g| g.bottom()).unwrap_or(bounds.bottom());
                    let underline_bounds = Bounds::new(
                        gpui_kit::point(px(u_start), underline_bottom - px(2.0)),
                        gpui_kit::size(px((u_end - u_start).max(0.0)), px(2.0)),
                    );
                    stuck_underlines.push((underline_bounds, item.accent));
                }
            }
        });
        drop(group_bounds_snapshot);

        Some(StickyWorkspaceTagsPrepaint {
            viewport_bounds: bounds,
            left_rail,
            right_rail,
            stuck_underlines,
            painted_indices: active_indices,
        })
    }

    fn paint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(state) = prepaint.as_ref() else {
            return;
        };
        let bounds = state.viewport_bounds;
        let divider_v_inset = px(6.0);
        let divider_height = (bounds.size.height - divider_v_inset * 2.0).max(px(0.0));
        window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
            if let Some(rail) = state.left_rail {
                window.paint_quad(gpui_kit::fill(rail, self.backdrop_color));
                if divider_height > px(0.0) && rail.right() < bounds.right() {
                    let divider = Bounds::new(
                        gpui_kit::point(rail.right() - px(1.0), bounds.origin.y + divider_v_inset),
                        gpui_kit::size(px(1.0), divider_height),
                    );
                    window.paint_quad(gpui_kit::fill(divider, self.divider_color));
                }
            }
            if let Some(rail) = state.right_rail {
                window.paint_quad(gpui_kit::fill(rail, self.backdrop_color));
                if divider_height > px(0.0) && rail.left() > bounds.left() {
                    let divider = Bounds::new(
                        gpui_kit::point(rail.left(), bounds.origin.y + divider_v_inset),
                        gpui_kit::size(px(1.0), divider_height),
                    );
                    window.paint_quad(gpui_kit::fill(divider, self.divider_color));
                }
            }
            for &(underline_bounds, accent) in &state.stuck_underlines {
                window.paint_quad(gpui_kit::fill(underline_bounds, accent));
            }
            for &pill_idx in &state.painted_indices {
                self.pills[pill_idx].element.paint(window, cx);
            }
        });
    }
}

#[cfg(test)]
mod sticky_workspace_pill_tests {
    use super::{
        StickyEdge, StickyPillPlacement, compute_sticky_workspace_pill_xs,
        compute_stuck_underline_span, compute_workspace_pill_jump_scroll_x, px,
        tab_bar_scroll_delta_x,
    };

    #[test]
    fn left_stuck_underline_bridges_rail_gap_when_group_continues_right() {
        assert_eq!(
            compute_stuck_underline_span(
                StickyEdge::Left,
                0.0,
                60.0,
                Some((-100.0, 320.0)),
                Some(64.0),
                None,
                true,
            ),
            (0.0, 64.0)
        );
        assert_eq!(
            compute_stuck_underline_span(
                StickyEdge::Left,
                0.0,
                60.0,
                Some((-400.0, 50.0)),
                Some(64.0),
                None,
                true,
            ),
            (0.0, 60.0)
        );
        assert_eq!(
            compute_stuck_underline_span(
                StickyEdge::Left,
                0.0,
                60.0,
                Some((-100.0, 320.0)),
                Some(128.0),
                None,
                false,
            ),
            (0.0, 60.0)
        );
    }

    #[test]
    fn pills_within_viewport_stay_at_natural_positions() {
        let placements =
            compute_sticky_workspace_pill_xs(&[(10.0, 60.0), (200.0, 70.0)], 0.0, 500.0, 4.0);
        assert_eq!(
            placements,
            vec![
                StickyPillPlacement {
                    x: 10.0,
                    edge: StickyEdge::Natural,
                },
                StickyPillPlacement {
                    x: 200.0,
                    edge: StickyEdge::Natural,
                },
            ]
        );
    }

    #[test]
    fn scrolled_left_and_offscreen_right_pills_stick_to_respective_edges() {
        let placements = compute_sticky_workspace_pill_xs(
            &[(-180.0, 60.0), (120.0, 50.0), (540.0, 70.0)],
            0.0,
            400.0,
            4.0,
        );
        assert_eq!(
            placements,
            vec![
                StickyPillPlacement {
                    x: 0.0,
                    edge: StickyEdge::Left,
                },
                StickyPillPlacement {
                    x: 120.0,
                    edge: StickyEdge::Natural,
                },
                StickyPillPlacement {
                    x: 330.0,
                    edge: StickyEdge::Right,
                },
            ]
        );
    }

    #[test]
    fn multiple_pills_stack_in_order_on_both_left_and_right_edges() {
        let placements = compute_sticky_workspace_pill_xs(
            &[(-400.0, 50.0), (-150.0, 60.0), (520.0, 70.0), (900.0, 80.0)],
            20.0,
            420.0,
            4.0,
        );
        assert_eq!(
            placements,
            vec![
                StickyPillPlacement {
                    x: 20.0,
                    edge: StickyEdge::Left,
                },
                StickyPillPlacement {
                    x: 74.0,
                    edge: StickyEdge::Left,
                },
                StickyPillPlacement {
                    x: 266.0,
                    edge: StickyEdge::Right,
                },
                StickyPillPlacement {
                    x: 340.0,
                    edge: StickyEdge::Right,
                },
            ]
        );
    }

    #[test]
    fn ultra_narrow_viewport_never_panics_or_overlaps() {
        let placements = compute_sticky_workspace_pill_xs(
            &[(0.0, 60.0), (200.0, 60.0), (400.0, 60.0)],
            10.0,
            100.0,
            4.0,
        );
        assert_eq!(placements.len(), 3);
        assert_eq!(placements[0].x, 10.0);
        assert_eq!(placements[1].x, 74.0);
        assert_eq!(placements[2].x, 138.0);
    }

    #[test]
    fn jump_scroll_brings_right_and_left_stuck_workspace_pills_into_view() {
        let next_x = compute_workspace_pill_jump_scroll_x(
            &[(100.0, 80.0), (1800.0, 80.0)],
            1,
            100.0,
            500.0,
            2500.0,
            0.0,
            4.0,
        )
        .unwrap();
        assert_eq!(next_x, -1616.0);

        let back_x = compute_workspace_pill_jump_scroll_x(
            &[(-1516.0, 80.0), (184.0, 80.0)],
            0,
            100.0,
            500.0,
            2500.0,
            -1616.0,
            4.0,
        )
        .unwrap();
        assert_eq!(back_x, 0.0);
    }

    #[test]
    fn tab_bar_scroll_delta_maps_vertical_wheel_for_pixels_and_lines() {
        let lh = px(20.0);
        assert_eq!(
            tab_bar_scroll_delta_x(
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.0), px(-48.0))),
                lh,
                true,
            ),
            Some(px(-48.0))
        );
        assert_eq!(
            tab_bar_scroll_delta_x(
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(-30.0), px(0.0))),
                lh,
                true,
            ),
            None
        );
        assert_eq!(
            tab_bar_scroll_delta_x(
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(-30.0), px(0.0))),
                lh,
                false,
            ),
            Some(px(-30.0))
        );
        assert_eq!(
            tab_bar_scroll_delta_x(
                gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -3.0)),
                lh,
                true,
            ),
            Some(px(-60.0))
        );
    }

    #[test]
    fn titlebar_leading_inset_respects_collapse_fullscreen_option() {
        let desktop = crate::host::WindowChromeOptions::default();
        assert!(desktop.collapse_fullscreen_titlebar_inset);
        assert_eq!(
            super::effective_titlebar_leading_inset(Some(px(76.0)), desktop, true, true),
            Some(px(0.0))
        );
        assert_eq!(
            super::effective_titlebar_leading_inset(Some(px(76.0)), desktop, true, false),
            Some(px(76.0))
        );
        assert_eq!(
            super::effective_titlebar_leading_inset(Some(px(76.0)), desktop, false, true),
            Some(px(76.0))
        );

        let virtual_host = crate::host::WindowChromeOptions {
            collapse_fullscreen_titlebar_inset: false,
            ..desktop
        };
        assert_eq!(
            super::effective_titlebar_leading_inset(Some(px(76.0)), virtual_host, true, true),
            Some(px(76.0))
        );
    }
}
