use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::v_flex;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, DragMoveEvent, FontWeight, MouseButton, SharedString, Window, div,
    px, rems,
};

use super::super::menus::{
    TabMenuActions, TabMenuItemMeta, populate_tab_item_menu, populate_workspace_group_menu,
};
use super::super::{DraggedAppTabLabel, TitleBarCallbacks, TitleBarProps};
use super::VerticalTabContextMenuOpenCallback;
use crate::t;
use crate::types::{AppTabId, DragInsertSide, WorkspaceColorExt as _};

fn tab_monogram(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "·".to_owned())
}

pub(super) fn build_vertical_group_rows(
    props: &TitleBarProps,
    callbacks: &TitleBarCallbacks,
    expand_progress: f32,
    stop_control_mouse_down: bool,
    on_context_menu_open: Option<&VerticalTabContextMenuOpenCallback>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let colors = cx.theme().colors;
    let is_dark = cx.theme().is_dark();
    let menu_actions = TabMenuActions::from_callbacks(callbacks);
    let progress = expand_progress.clamp(0.0, 1.0);
    let show_expanded_details = progress > githunk_motion::DRAWER_DETAILS_THRESHOLD;
    let label_opacity = githunk_motion::reveal_opacity(progress);
    let mut rows = Vec::new();

    for group in &props.groups {
        let ws_collapsed = group.workspace.as_ref().is_some_and(|w| w.collapsed);
        let group_accent = group.workspace.as_ref().map(|ws| ws.color.accent(is_dark));
        let group_soft_bg = group.workspace.as_ref().map(|ws| ws.color.soft_bg(is_dark));

        let mut header_element: Option<AnyElement> = None;
        let mut member_rows: Vec<AnyElement> = Vec::new();

        if let Some(ws) = &group.workspace {
            let ws_id = ws.id.clone();
            let ws_id_menu = ws.id.clone();
            let ws_id_debug = ws.id.clone();
            let ws_color = ws.color;
            let accent = ws.color.accent(is_dark);
            let pill_fg = ws.color.pill_fg(is_dark);
            let on_toggle_ws = callbacks.on_toggle_workspace_collapsed.clone();
            let ws_callbacks = callbacks.clone();
            let menu_open_cb = on_context_menu_open.cloned();
            let count = group.tabs.len();
            let ws_name = ws.name.clone();
            let ws_monogram = tab_monogram(&ws_name);
            let ws_tooltip = format!("{ws_name} ({count})");

            let header = div()
                .id(SharedString::from(format!("vtab-ws-header-{ws_id}")))
                .debug_selector(move || format!("vtab-ws-header-{ws_id_debug}"))
                .w_full()
                .h_7()
                .px(rems(0.375))
                .flex()
                .items_center()
                .overflow_hidden()
                .cursor_pointer()
                .hover(|s| s.bg(colors.list_hover.opacity(0.65)))
                .when(stop_control_mouse_down, |el| {
                    el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                })
                .on_click(move |_, window, cx| {
                    if let Some(cb) = &on_toggle_ws {
                        cb(ws_id.clone(), window, cx);
                    }
                })
                .when(!show_expanded_details, |el| {
                    let tip = ws_tooltip.clone();
                    el.hoverable_tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                })
                .context_menu(move |menu, window, cx| {
                    if let Some(on_open) = &menu_open_cb {
                        let on_dismiss = on_open(window, cx);
                        let menu_entity = cx.entity();
                        window
                            .subscribe(
                                &menu_entity,
                                cx,
                                move |_, _: &gpui_kit::DismissEvent, window, cx| {
                                    on_dismiss(window, cx);
                                },
                            )
                            .detach();
                    }
                    populate_workspace_group_menu(
                        menu,
                        ws_id_menu.clone(),
                        ws_color,
                        ws_collapsed,
                        &ws_callbacks,
                        window,
                        cx,
                    )
                })
                .child(if show_expanded_details {
                    div()
                        .flex_1()
                        .min_w_0()
                        .pl(rems(0.4375))
                        .pr_1()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .overflow_hidden()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .max_w_full()
                                        .h_5()
                                        .min_w(rems(1.375))
                                        .px_1p5()
                                        .rounded_md()
                                        .bg(accent)
                                        .text_color(pill_fg)
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .whitespace_nowrap()
                                                .child(ws_name.clone()),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .opacity(label_opacity)
                                .child(count.to_string())
                                .child(
                                    Icon::new(if ws_collapsed {
                                        AssetIconName::ChevronRight
                                    } else {
                                        AssetIconName::ChevronDown
                                    })
                                    .size_3()
                                    .flex_shrink_0(),
                                ),
                        )
                        .into_any_element()
                } else {
                    div()
                        .w(rems(2.25))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .h_5()
                                .min_w(rems(1.375))
                                .px_1p5()
                                .rounded_md()
                                .bg(accent)
                                .text_color(pill_fg)
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(ws_monogram),
                        )
                        .into_any_element()
                });
            header_element = Some(header.into_any_element());
        }

        let disclosure = group.workspace.as_ref().map(|ws| {
            githunk_motion::sample_disclosure(
                SharedString::from(format!("vtab-ws-disclosure-{}", ws.id)),
                !ws_collapsed,
                window,
                cx,
            )
        });
        let render_members = disclosure.is_none_or(|d| d.is_visible()) || group.workspace.is_some();

        if render_members {
            for tab in &group.tabs {
                let id = tab.id;
                let key = id.key();
                let index = tab.index;
                let selected = props.active == Some(id);
                let name = tab.name.clone();
                let tooltip_path = tab
                    .display_path
                    .clone()
                    .or_else(|| tab.path.as_ref().map(|p| p.display().to_string()));
                let rail_tooltip = match &tooltip_path {
                    Some(path) => format!("{name} — {path}"),
                    None => name.clone(),
                };
                let on_activate = Rc::clone(&callbacks.on_activate_tab);
                let on_close = Rc::clone(&callbacks.on_close_tab);
                let lookup_index = Rc::clone(&callbacks.app_tab_index);
                let lookup_indicator = Rc::clone(&callbacks.current_drag_indicator);
                let set_indicator = Rc::clone(&callbacks.on_set_drag_indicator);
                let on_drop_tab = Rc::clone(&callbacks.on_drop_tab);
                let drag_label = name.clone();
                let hover_group = SharedString::from(format!("vtab-hover-{key}"));
                let drag_indicator = props
                    .tab_drag_indicator
                    .filter(|(target_id, _)| *target_id == id)
                    .map(|(_, side)| side);
                let menu_meta = TabMenuItemMeta {
                    id,
                    index,
                    total_tabs: props.total_tabs,
                    only_hub_tab: props.total_tabs <= 1 && id == AppTabId::Hub,
                    path: tab.path.clone(),
                    display_path: tab.display_path.clone(),
                    can_open_external: tab.can_open_external,
                    is_url_path: tab.is_url_path,
                    current_workspace_id: tab.current_workspace_id.clone(),
                    workspaces: Rc::clone(&props.workspaces),
                };
                let actions = menu_actions.clone();
                let menu_open_cb = on_context_menu_open.cloned();

                let indicator_color = group_accent.unwrap_or(colors.primary);
                let selected_bg = group_soft_bg.unwrap_or(colors.list_active);
                let remote_icon = tab.remote_icon_path.clone();
                let remote_badge = tab.remote_badge.clone();

                let leading_visual = match id {
                    AppTabId::Settings => Icon::new(AssetIconName::Settings)
                        .size_4()
                        .text_color(colors.muted_foreground)
                        .into_any_element(),
                    AppTabId::Plugin(_) if tab.icon.is_some() => {
                        Icon::new(tab.icon.unwrap())
                            .size_4()
                            .text_color(colors.muted_foreground)
                            .into_any_element()
                    }
                    _ => {
                        if let Some(icon_path) = remote_icon {
                            Icon::empty()
                                .path(icon_path)
                                .size_4()
                                .text_color(colors.muted_foreground)
                                .into_any_element()
                        } else {
                            let avatar = div()
                                .size_5()
                                .rounded_sm()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .map(|el| {
                                    if let (Some(soft), Some(accent)) =
                                        (group_soft_bg, group_accent)
                                    {
                                        el.bg(soft).text_color(accent)
                                    } else {
                                        el.bg(colors.secondary).text_color(colors.muted_foreground)
                                    }
                                })
                                .child(tab_monogram(&name));
                            avatar.into_any_element()
                        }
                    }
                };

                let row = div()
                    .id(SharedString::from(format!("vtab-item-{key}")))
                    .debug_selector(move || format!("vtab-item-{key}"))
                    .group(hover_group.clone())
                    .relative()
                    .w_full()
                    .h_8()
                    .px(rems(0.375))
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .cursor_pointer()
                    .when(stop_control_mouse_down, |el| {
                        el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    })
                    .when(!show_expanded_details, |el| {
                        let tip = rail_tooltip.clone();
                        el.hoverable_tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                .build(window, cx)
                        })
                    })
                    .on_click(move |_: &ClickEvent, window, cx| {
                        on_activate(index, window, cx);
                    })
                    .on_drag(id, move |_, _, _, cx| {
                        cx.new(|_| DraggedAppTabLabel(drag_label.clone()))
                    })
                    .on_drag_move::<AppTabId>(move |event: &DragMoveEvent<AppTabId>, _, cx| {
                        let pos = event.event.position;
                        let hit = pos.y >= event.bounds.top() - px(2.0)
                            && pos.y <= event.bounds.bottom() + px(2.0)
                            && pos.x >= event.bounds.left() - px(4.0)
                            && pos.x <= event.bounds.right() + px(4.0);
                        let current = lookup_indicator(cx);
                        if !hit {
                            if current.is_some_and(|(target, _)| target == id) {
                                set_indicator(None, cx);
                            }
                            return;
                        }
                        let dragged = *event.drag(cx);
                        let next = if dragged == id {
                            None
                        } else if pos.y < event.bounds.center().y {
                            Some((id, DragInsertSide::Before))
                        } else {
                            Some((id, DragInsertSide::After))
                        };
                        if current != next {
                            set_indicator(next, cx);
                        }
                    })
                    .on_drop(move |dragged: &AppTabId, window, cx| {
                        on_drop_tab(*dragged, id, window, cx);
                    })
                    .context_menu(move |menu, window, cx| {
                        if let Some(on_open) = &menu_open_cb {
                            let on_dismiss = on_open(window, cx);
                            let menu_entity = cx.entity();
                            window
                                .subscribe(
                                    &menu_entity,
                                    cx,
                                    move |_, _: &gpui_kit::DismissEvent, window, cx| {
                                        on_dismiss(window, cx);
                                    },
                                )
                                .detach();
                        }
                        populate_tab_item_menu(menu, menu_meta.clone(), &actions, window, cx)
                    })
                    .when_some(drag_indicator, |el, side| {
                        let bar = div()
                            .absolute()
                            .left_1()
                            .right_1()
                            .h(px(2.0))
                            .rounded_full()
                            .bg(colors.primary);
                        el.child(match side {
                            DragInsertSide::Before => bar.top_0(),
                            DragInsertSide::After => bar.bottom_0(),
                        })
                    })
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h_full()
                            .rounded_md()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .text_color(colors.muted_foreground)
                            .when(selected, |el| el.bg(selected_bg))
                            .when(!selected, |el| {
                                el.hover(|s| s.bg(colors.list_hover).text_color(colors.foreground))
                            })
                            // Overlay hairline border so row geometry stays pure rem across zoom levels.
                            .when(selected, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(indicator_color.opacity(0.45)),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "vtab-active-indicator-{key}"
                                        )))
                                        .debug_selector(|| "vtab-active-indicator".into())
                                        .absolute()
                                        .left_0()
                                        .top(px(5.0))
                                        .bottom(px(5.0))
                                        .w(px(3.0))
                                        .rounded_full()
                                        .bg(indicator_color),
                                )
                            })
                            .child(
                                div()
                                    .w(rems(2.25))
                                    .h_full()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(leading_visual),
                            )
                            .when(show_expanded_details, |el| {
                                el.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .pr_1()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .overflow_hidden()
                                        .opacity(label_opacity)
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("vtab-label-{key}")))
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .whitespace_nowrap()
                                                .when_some(tooltip_path, |el, tip| {
                                                    el.hoverable_tooltip(move |window, cx| {
                                                        gpui_kit::component::tooltip::Tooltip::new(
                                                            tip.clone(),
                                                        )
                                                        .build(window, cx)
                                                    })
                                                })
                                                .child(name),
                                        )
                                        .when_some(remote_badge, |el, badge| {
                                            el.child(
                                                div()
                                                    .px_1()
                                                    .rounded_sm()
                                                    .bg(colors.secondary)
                                                    .border_1()
                                                    .border_color(colors.border)
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .flex_shrink_0()
                                                    .child(badge),
                                            )
                                        })
                                        .when(id != AppTabId::Hub, |el| {
                                            el.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .when(!selected, |w| {
                                                        w.opacity(0.0)
                                                            .group_hover(hover_group.clone(), |s| {
                                                                s.opacity(1.0)
                                                            })
                                                    })
                                                    .child(
                                                        Button::new(SharedString::from(format!(
                                                            "vtab-close-{key}"
                                                        )))
                                                        .ghost()
                                                        .xsmall()
                                                        .size_5()
                                                        .p_0()
                                                        .icon(Icon::new(AssetIconName::X).size_3())
                                                        .accessibility_label(
                                                            t!("tabs.close").to_string(),
                                                        )
                                                        .on_click(move |_, window, cx| {
                                                            cx.stop_propagation();
                                                            if let Some(i) = lookup_index(id, cx) {
                                                                on_close(i, window, cx);
                                                            }
                                                        }),
                                                    ),
                                            )
                                        }),
                                )
                            }),
                    );
                member_rows.push(row.into_any_element());
            }
        }

        if let Some(ws) = &group.workspace {
            let ws_id = ws.id.clone();
            let ws_id_debug = ws.id.clone();
            let ws_line_id = ws.id.clone();
            let accent = group_accent.unwrap_or(colors.primary);
            let disclosure = disclosure.expect("workspace group must sample disclosure");
            let reveal_id = SharedString::from(format!("vtab-ws-reveal-{}", ws.id));
            rows.push(
                v_flex()
                    .id(SharedString::from(format!("vtab-ws-group-{ws_id}")))
                    .debug_selector(move || format!("vtab-ws-group-{ws_id_debug}"))
                    .relative()
                    .w_full()
                    .gap_0p5()
                    .when(disclosure.is_visible(), |el| {
                        el.child(
                            div()
                                .id(SharedString::from(format!(
                                    "vtab-ws-group-line-{ws_line_id}"
                                )))
                                .debug_selector(|| "vtab-ws-group-line".into())
                                .absolute()
                                .left(px(2.0))
                                .top(px(3.0))
                                .bottom(px(3.0))
                                .w(px(2.5))
                                .rounded_full()
                                .bg(accent)
                                .opacity(disclosure.progress),
                        )
                    })
                    .when_some(header_element, |el, header| el.child(header))
                    .child(githunk_motion::disclosure_reveal(
                        reveal_id,
                        disclosure.progress,
                        v_flex()
                            .w_full()
                            .gap_0p5()
                            .children(member_rows)
                            .into_any_element(),
                    ))
                    .into_any_element(),
            );
        } else {
            rows.extend(member_rows);
        }
    }

    rows
}
