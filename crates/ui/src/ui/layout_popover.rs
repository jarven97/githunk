use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, FontWeight, SharedString, Window, div, rems};

use crate::settings::{SidebarPlacement, StandaloneTabBarSide, TabBarPlacement};
use crate::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutControlProps {
    pub tab_bar_placement: TabBarPlacement,
    pub standalone_tab_bar_side: StandaloneTabBarSide,
    pub sidebar_placement: SidebarPlacement,
    pub nav_sidebar_hover_open: bool,
}

pub type SetTabBarPlacementCallback = Rc<dyn Fn(TabBarPlacement, &mut Window, &mut App)>;
pub type SetStandaloneTabBarSideCallback = Rc<dyn Fn(StandaloneTabBarSide, &mut App)>;
pub type SetSidebarPlacementCallback = Rc<dyn Fn(SidebarPlacement, &mut Window, &mut App)>;
pub type SetNavSidebarHoverOpenCallback = Rc<dyn Fn(bool, &mut App)>;
pub type ResetLayoutCallback = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct LayoutControlCallbacks {
    pub on_set_tab_bar_placement: SetTabBarPlacementCallback,
    pub on_set_standalone_tab_bar_side: SetStandaloneTabBarSideCallback,
    pub on_set_sidebar_placement: SetSidebarPlacementCallback,
    pub on_set_nav_sidebar_hover_open: SetNavSidebarHoverOpenCallback,
    pub on_reset_layout: ResetLayoutCallback,
}

fn segment_button(
    id: &'static str,
    label: String,
    icon: AssetIconName,
    selected: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .debug_selector(move || id.to_owned())
        .xsmall()
        .flex_1()
        .min_w_0()
        .icon(Icon::new(icon).size_3())
        .label(label)
        .when(selected, |btn| btn.secondary().selected(true))
        .when(!selected, |btn| btn.ghost())
        .aria_selected(selected)
        .on_click(move |_, window, cx| on_click(window, cx))
}

pub fn render_layout_popover_button(
    id: &'static str,
    props: LayoutControlProps,
    callbacks: LayoutControlCallbacks,
    _cx: &App,
) -> AnyElement {
    let tooltip = t!("layout.customize").to_string();
    Popover::new(id)
        .anchor(Anchor::TopRight)
        .trigger(
            Button::new("titlebar-layout-menu")
                .debug_selector(|| "titlebar-layout-menu".into())
                .ghost()
                .size_8()
                .p_0()
                .icon(Icon::new(AssetIconName::LayoutPanelLeft))
                .tooltip(tooltip.clone())
                .accessibility_label(tooltip),
        )
        .content(move |popover_state, _window, cx| {
            let colors = cx.theme().colors;
            let on_tab_top = Rc::clone(&callbacks.on_set_tab_bar_placement);
            let on_tab_standalone = Rc::clone(&callbacks.on_set_tab_bar_placement);
            let on_tab_embedded = Rc::clone(&callbacks.on_set_tab_bar_placement);
            let on_side_left = Rc::clone(&callbacks.on_set_standalone_tab_bar_side);
            let on_side_right = Rc::clone(&callbacks.on_set_standalone_tab_bar_side);
            let on_nav_left = Rc::clone(&callbacks.on_set_sidebar_placement);
            let on_nav_right = Rc::clone(&callbacks.on_set_sidebar_placement);
            let on_hover_open = Rc::clone(&callbacks.on_set_nav_sidebar_hover_open);
            let on_reset = Rc::clone(&callbacks.on_reset_layout);
            let popover_entity = cx.entity();
            let _ = popover_state;

            v_flex()
                .debug_selector(|| "layout-customize-popover".into())
                .w(rems(21.0))
                .gap_3()
                .p_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(t!("layout.customize").to_string()),
                )
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(t!("layout.tab_bar_placement").to_string()),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .p_0p5()
                                .rounded_md()
                                .bg(colors.muted.opacity(0.45))
                                .child(segment_button(
                                    "layout-tab-top",
                                    t!("layout.tab_bar_top").to_string(),
                                    AssetIconName::PanelTop,
                                    props.tab_bar_placement == TabBarPlacement::Top,
                                    move |window, cx| on_tab_top(TabBarPlacement::Top, window, cx),
                                ))
                                .child(segment_button(
                                    "layout-tab-standalone",
                                    t!("layout.tab_bar_standalone").to_string(),
                                    AssetIconName::PanelLeft,
                                    props.tab_bar_placement == TabBarPlacement::SidebarStandalone,
                                    move |window, cx| {
                                        on_tab_standalone(
                                            TabBarPlacement::SidebarStandalone,
                                            window,
                                            cx,
                                        )
                                    },
                                ))
                                .child(segment_button(
                                    "layout-tab-embedded",
                                    t!("layout.tab_bar_embedded").to_string(),
                                    AssetIconName::PanelsTopLeft,
                                    props.tab_bar_placement == TabBarPlacement::SidebarEmbedded,
                                    move |window, cx| {
                                        on_tab_embedded(
                                            TabBarPlacement::SidebarEmbedded,
                                            window,
                                            cx,
                                        )
                                    },
                                )),
                        ),
                )
                .when(props.tab_bar_placement.is_standalone(), |panel| {
                    panel.child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(t!("layout.standalone_side").to_string()),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .p_0p5()
                                    .rounded_md()
                                    .bg(colors.muted.opacity(0.45))
                                    .child(segment_button(
                                        "layout-standalone-side-left",
                                        t!("layout.side_left").to_string(),
                                        AssetIconName::PanelLeft,
                                        props.standalone_tab_bar_side == StandaloneTabBarSide::Left,
                                        move |_, cx| on_side_left(StandaloneTabBarSide::Left, cx),
                                    ))
                                    .child(segment_button(
                                        "layout-standalone-side-right",
                                        t!("layout.side_right").to_string(),
                                        AssetIconName::PanelRight,
                                        props.standalone_tab_bar_side
                                            == StandaloneTabBarSide::Right,
                                        move |_, cx| on_side_right(StandaloneTabBarSide::Right, cx),
                                    )),
                            ),
                    )
                })
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(t!("layout.sidebar_placement").to_string()),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .p_0p5()
                                .rounded_md()
                                .bg(colors.muted.opacity(0.45))
                                .child(segment_button(
                                    "layout-sidebar-nav-left",
                                    t!("layout.sidebar_nav_left").to_string(),
                                    AssetIconName::PanelLeft,
                                    props.sidebar_placement == SidebarPlacement::NavLeft,
                                    move |window, cx| {
                                        on_nav_left(SidebarPlacement::NavLeft, window, cx)
                                    },
                                ))
                                .child(segment_button(
                                    "layout-sidebar-nav-right",
                                    t!("layout.sidebar_nav_right").to_string(),
                                    AssetIconName::ArrowLeftRight,
                                    props.sidebar_placement == SidebarPlacement::NavRight,
                                    move |window, cx| {
                                        on_nav_right(SidebarPlacement::NavRight, window, cx)
                                    },
                                )),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(t!("layout.hover_open").to_string()),
                                )
                                .child(div().text_xs().text_color(colors.muted_foreground).child(
                                    SharedString::from(t!("layout.hover_open_hint").to_string()),
                                )),
                        )
                        .child(
                            div()
                                .debug_selector(|| "layout-hover-open-switch".into())
                                .child(
                                    Switch::new("layout-hover-open-switch")
                                        .checked(props.nav_sidebar_hover_open)
                                        .on_click(move |checked, _, cx| {
                                            on_hover_open(*checked, cx);
                                        }),
                                ),
                        ),
                )
                .child(
                    div().pt_2().border_t_1().border_color(colors.border).child(
                        Button::new("layout-reset")
                            .debug_selector(|| "layout-reset".into())
                            .ghost()
                            .xsmall()
                            .w_full()
                            .icon(Icon::new(AssetIconName::RotateCcw).size_3())
                            .label(t!("layout.reset").to_string())
                            .on_click(move |_, window, cx| {
                                on_reset(window, cx);
                                popover_entity.update(cx, |state, cx| {
                                    state.dismiss(window, cx);
                                });
                            }),
                    ),
                )
        })
        .into_any_element()
}
