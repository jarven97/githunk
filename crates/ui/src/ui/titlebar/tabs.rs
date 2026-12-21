use super::*;
use gpui_kit::Hsla;
use gpui_kit::component::ThemeColor;
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, ClipboardItem, DragMoveEvent, FontWeight, MouseButton,
    Pixels, SharedString, Window, div, px, rems,
};

use crate::t;
use crate::types::{AppTabId, DragInsertSide, WorkspaceColor, WorkspaceColorExt as _};

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn build_tab_groups(
    props: &mut TitleBarProps,
    callbacks: &TitleBarCallbacks,
    colors: ThemeColor,
    is_dark: bool,
    hover_background: Hsla,
    tab_button_variant: ButtonCustomVariant,
    tab_min_w: Pixels,
    tab_max_w: Pixels,
    stop_control_mouse_down: bool,
    window: &Window,
    cx: &App,
) -> (
    Vec<AnyElement>,
    Vec<StickyWorkspacePillItem>,
    Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>,
    Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>,
    Rc<RefCell<Vec<StickyEdge>>>,
) {
    let _ = (window, cx);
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

    for group in std::mem::take(&mut props.groups) {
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
                .aria_label(pill_label.clone())
                .aria_expanded(!collapsed)
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .h_6()
                .px_2()
                .rounded_md()
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .bg(accent)
                .text_color(pill_fg)
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .focus_visible(|s| s.border_color(colors.ring))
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
                    let tooltip_path =
                        display_path.or_else(|| path.map(|p| p.display().to_string()));
                    Button::new((element_kind, key))
                        .label(name.clone())
                        .custom(tab_button_variant)
                        .large()
                        .h_full()
                        .when(only_hub_tab, |button| button.px_3())
                        .when(!only_hub_tab, |button| button.pl_3().pr_1())
                        .flex_1()
                        .min_w_0()
                        .aria_selected(selected)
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
                                el.hoverable_tooltip(move |window, cx| {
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
                            .child(
                                Button::new(("close-app-tab", key))
                                    .icon(Icon::new(AssetIconName::X))
                                    .custom(tab_button_variant)
                                    .small()
                                    .mr_1p5()
                                    .flex_shrink_0()
                                    .when(!selected, |close| {
                                        close
                                            .opacity(0.)
                                            .group_hover(hover_group, |close| close.opacity(1.))
                                            .focus_visible(|close| close.opacity(1.))
                                    })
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

    (
        rendered_elements,
        sticky_pills,
        measured_pill_bounds,
        measured_group_bounds,
        measured_pill_edges,
    )
}
