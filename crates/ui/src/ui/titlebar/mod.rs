mod menus;
mod sticky;
use sticky::*;
pub use sticky::{effective_titlebar_leading_inset, macos_traffic_light_position};
mod tabs;
pub mod vertical;
pub use vertical::{
    VerticalTabBarCallbacks, VerticalTabBarPresentation, VerticalTabContextMenuOpenCallback,
    render_vertical_tab_bar,
};
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{ActiveTheme, Icon, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Context, DragMoveEvent, MouseButton, Pixels, Point,
    ScrollHandle, SharedString, Window, div, px, rems,
};

use crate::host::WindowChromeOptions;
use crate::t;
use crate::types::{AppTabId, DragInsertSide, WorkspaceColor};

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
pub type TitleBarWorkspaceMenuCallback =
    Rc<dyn Fn(PopupMenu, String, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;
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
    pub icon: Option<AssetIconName>,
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
    pub layout_control: Option<AnyElement>,
    pub titlebar_leading_inset: Option<Pixels>,
    pub window_chrome: WindowChromeOptions,
}

#[derive(Clone)]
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
    pub on_append_workspace_menu: Option<TitleBarWorkspaceMenuCallback>,
    pub on_close_workspace_tabs: Option<TitleBarWorkspaceIdCallback>,
    pub on_delete_workspace: Option<TitleBarWorkspaceIdCallback>,
}

pub fn render(
    mut props: TitleBarProps,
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

    let (
        rendered_elements,
        sticky_pills,
        measured_pill_bounds,
        measured_group_bounds,
        measured_pill_edges,
    ) = tabs::build_tab_groups(
        &mut props,
        &callbacks,
        colors,
        is_dark,
        hover_background,
        tab_button_variant,
        tab_min_w,
        tab_max_w,
        stop_control_mouse_down,
        window,
        cx,
    );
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
    let layout_control = props.layout_control;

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
        .when_some(
            props
                .show_tab_mode_toggle
                .then_some(on_toggle_tab_mode)
                .flatten(),
            |actions, cb| {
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
        .when_some(layout_control, |actions, control| {
            actions
                .child(div().h_3p5().w_px().flex_shrink_0().bg(colors.border))
                .child(control)
        })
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
        .when_some(props.window_chrome.window_corner_radius, |el, radius| {
            el.rounded_t(radius)
        })
        .on_drop(move |dragged: &AppTabId, window, cx| {
            root_drop(*dragged, window, cx);
        })
        .child(
            TitleBar::new()
                .h_10()
                .when_some(props.window_chrome.window_corner_radius, |bar, radius| {
                    bar.rounded_t(radius)
                })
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

pub struct UnifiedHeaderProps {
    pub title: String,
    pub subtitle: Option<String>,
    pub leading_controls: Vec<AnyElement>,
    pub header_actions: Vec<AnyElement>,
    pub trailing_actions: Vec<AnyElement>,
    pub titlebar_leading_inset: Option<Pixels>,
    pub window_chrome: WindowChromeOptions,
}

pub fn render_unified_non_repo_header(
    props: UnifiedHeaderProps,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let stop_control_mouse_down = props.window_chrome.stop_titlebar_control_mouse_down;
    let leading_inset = effective_titlebar_leading_inset(
        props.titlebar_leading_inset,
        props.window_chrome,
        cfg!(target_os = "macos"),
        window.is_fullscreen(),
    );
    let mut right_actions = div()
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
        });
    let has_header_actions = !props.header_actions.is_empty();
    let has_trailing_actions = !props.trailing_actions.is_empty();
    if has_header_actions {
        right_actions = right_actions.child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .children(props.header_actions),
        );
        if has_trailing_actions {
            right_actions =
                right_actions.child(div().h_3p5().w_px().flex_shrink_0().bg(colors.border));
        }
    }
    for (ix, action) in props.trailing_actions.into_iter().enumerate() {
        if ix > 0 {
            right_actions =
                right_actions.child(div().h_3p5().w_px().flex_shrink_0().bg(colors.border));
        }
        right_actions = right_actions.child(action);
    }

    div()
        .debug_selector(|| "app-titlebar".into())
        .w_full()
        .h_10()
        .flex_shrink_0()
        .when_some(props.window_chrome.window_corner_radius, |el, radius| {
            el.rounded_t(radius)
        })
        .child(
            TitleBar::new()
                .h_10()
                .when_some(props.window_chrome.window_corner_radius, |bar, radius| {
                    bar.rounded_t(radius)
                })
                .when(leading_inset == Some(px(0.0)), |bar| {
                    bar.rounded_tl(px(0.0))
                })
                .when_some(leading_inset, |bar, inset| bar.pl(inset))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .when(!props.leading_controls.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .when(stop_control_mouse_down, |el| {
                                        el.on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                    })
                                    .children(props.leading_controls),
                            )
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(colors.foreground)
                                .child(props.title),
                        )
                        .when_some(props.subtitle, |row, subtitle| {
                            row.child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(subtitle),
                            )
                        }),
                )
                .child(right_actions),
        )
        .into_any_element()
}
