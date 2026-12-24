mod rows;

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{ElementExt as _, HandleEdge};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, ThemeColor};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Axis, Bounds, Context, Element, Empty, GlobalElementId, InspectorElementId,
    LayoutId, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Render, Style, Window, div, rems,
};

use super::{TitleBarActionCallback, TitleBarCallbacks, TitleBarProps};
use crate::t;
use crate::types::AppTabId;
use rows::build_vertical_group_rows;

#[derive(Clone, Default)]
struct VerticalTabDragState {
    active: bool,
    origin_x: Pixels,
    origin_right_x: Pixels,
    on_right: bool,
    live_width: Option<Pixels>,
}

#[derive(Clone)]
struct VerticalTabResizeDrag;

impl Render for VerticalTabResizeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

type VerticalTabCommitWidthCallback = Rc<dyn Fn(Option<Pixels>, &mut Window, &mut App)>;
type VerticalTabHoverCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type VerticalTabContextMenuOpenCallback =
    Rc<dyn Fn(&mut Window, &mut App) -> TitleBarActionCallback>;

struct VerticalTabResizeTracker {
    drag: Rc<RefCell<VerticalTabDragState>>,
    on_notify: Rc<dyn Fn(&mut App)>,
    on_commit_width: VerticalTabCommitWidthCallback,
}

impl Element for VerticalTabResizeTracker {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui_kit::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (window.request_layout(Style::default(), None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        let drag = self.drag.clone();
        let on_notify = self.on_notify.clone();
        let on_commit_move = self.on_commit_width.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() || !drag.borrow().active {
                return;
            }
            if event.pressed_button != Some(MouseButton::Left) {
                let live = {
                    let mut state = drag.borrow_mut();
                    state.active = false;
                    state.live_width.take()
                };
                on_commit_move(live, window, cx);
                return;
            }
            let rem_size = window.rem_size();
            let min_w = rems(crate::types::VERTICAL_TAB_BAR_MIN_WIDTH).to_pixels(rem_size);
            let max_w = rems(crate::types::VERTICAL_TAB_BAR_MAX_WIDTH).to_pixels(rem_size);
            {
                let mut state = drag.borrow_mut();
                let next_width = if state.on_right {
                    state.origin_right_x - event.position.x
                } else {
                    event.position.x - state.origin_x
                };
                state.live_width = Some(next_width.clamp(min_w, max_w));
            }
            on_notify(cx);
        });

        let drag = self.drag.clone();
        let on_commit = self.on_commit_width.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
            if !phase.capture() || !drag.borrow().active {
                return;
            }
            let live = {
                let mut state = drag.borrow_mut();
                state.active = false;
                state.live_width.take()
            };
            on_commit(live, window, cx);
        });
    }
}

#[derive(Clone, Copy)]
pub enum VerticalTabBarPresentation {
    StandaloneRail {
        expanded_width: Pixels,
        expanded: bool,
        motion_epoch: u64,
        on_right: bool,
    },
    Docked {
        width: Pixels,
        on_right: bool,
    },
    EmbeddedPanel,
}

pub struct VerticalTabBarCallbacks {
    pub titlebar: TitleBarCallbacks,
    pub on_commit_width: VerticalTabCommitWidthCallback,
    pub on_notify: Rc<dyn Fn(&mut App)>,
    pub on_open_repo_picker: Option<TitleBarActionCallback>,
    pub on_close_popover: Option<TitleBarActionCallback>,
    pub on_hover: Option<VerticalTabHoverCallback>,
    pub on_context_menu_open: Option<VerticalTabContextMenuOpenCallback>,
}

fn sidebar_icon_button(
    id: &'static str,
    selector: &'static str,
    icon: AssetIconName,
    tooltip: String,
    active: bool,
    colors: ThemeColor,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .debug_selector(move || selector.into())
        .size_7()
        .p_0()
        .flex_none()
        .when(active, |btn| {
            btn.secondary().selected(true).text_color(colors.foreground)
        })
        .when(!active, |btn| {
            btn.ghost().text_color(colors.muted_foreground)
        })
        .aria_selected(active)
        .icon(Icon::new(icon).size_4())
        .tooltip(tooltip.clone())
        .accessibility_label(tooltip)
        .on_click(move |_, window, cx| on_click(window, cx))
}

fn sidebar_open_repo_footer(
    id: &'static str,
    expand_progress: f32,
    on_open_repo: TitleBarActionCallback,
    colors: ThemeColor,
) -> impl IntoElement {
    let show_expanded = expand_progress > githunk_motion::DRAWER_DETAILS_THRESHOLD;
    let label_opacity = githunk_motion::reveal_opacity(expand_progress);
    let label = t!("hub.open").to_string();
    div()
        .flex_none()
        .w_full()
        .px(rems(0.375))
        .py_1p5()
        .border_t_1()
        .border_color(colors.sidebar_border)
        .child(
            div()
                .id(id)
                .w_full()
                .h_8()
                .rounded_md()
                .overflow_hidden()
                .flex()
                .items_center()
                .cursor_pointer()
                .text_color(colors.muted_foreground)
                .hover(|s| s.bg(colors.list_hover).text_color(colors.foreground))
                .when(!show_expanded, |el| {
                    let tip = label.clone();
                    el.hoverable_tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                })
                .on_click(move |_, window, cx| on_open_repo(window, cx))
                .child(
                    div()
                        .w(rems(2.25))
                        .h_full()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(AssetIconName::Plus).size_4()),
                )
                .when(show_expanded, |el| {
                    el.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pr_2()
                            .truncate()
                            .whitespace_nowrap()
                            .opacity(label_opacity)
                            .child(label),
                    )
                }),
        )
}

#[allow(clippy::too_many_arguments)]
fn build_inline_action_bar(
    hub_id: &'static str,
    settings_id: &'static str,
    mode_id: &'static str,
    hub_selected: bool,
    settings_selected: bool,
    hub_tooltip: String,
    settings_tooltip: String,
    expand_progress: f32,
    on_open_hub: TitleBarActionCallback,
    on_open_settings: TitleBarActionCallback,
    mode_toggle: Option<(bool, TitleBarActionCallback)>,
    trailing: Option<AnyElement>,
    colors: ThemeColor,
) -> impl IntoElement {
    let show_expanded = expand_progress > githunk_motion::DRAWER_DETAILS_THRESHOLD;
    let label_opacity = githunk_motion::reveal_opacity(expand_progress);
    h_flex()
        .h_9()
        .flex_none()
        .w_full()
        .px(rems(0.375))
        .items_center()
        .overflow_hidden()
        .border_b_1()
        .border_color(colors.sidebar_border)
        .child(
            div()
                .w(rems(2.25))
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(sidebar_icon_button(
                    hub_id,
                    "vertical-tab-hub",
                    AssetIconName::LayoutDashboard,
                    hub_tooltip,
                    hub_selected,
                    colors,
                    move |window, cx| on_open_hub(window, cx),
                )),
        )
        .when(show_expanded, |bar| {
            bar.child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pl_0p5()
                    .items_center()
                    .gap_0p5()
                    .overflow_hidden()
                    .opacity(label_opacity)
                    .child(sidebar_icon_button(
                        settings_id,
                        "vertical-tab-settings",
                        AssetIconName::Settings,
                        settings_tooltip,
                        settings_selected,
                        colors,
                        move |window, cx| on_open_settings(window, cx),
                    ))
                    .child(div().flex_1())
                    .when_some(mode_toggle, |row, (grouped, cb)| {
                        let mode_label = if grouped {
                            t!("workspace.tab_mode_grouped")
                        } else {
                            t!("workspace.tab_mode_flat")
                        }
                        .to_string();
                        row.child(sidebar_icon_button(
                            mode_id,
                            mode_id,
                            if grouped {
                                AssetIconName::Layers
                            } else {
                                AssetIconName::PanelTop
                            },
                            mode_label,
                            false,
                            colors,
                            move |window, cx| cb(window, cx),
                        ))
                    })
                    .when_some(trailing, |row, el| row.child(el)),
            )
        })
}

pub fn render_vertical_tab_bar(
    props: TitleBarProps,
    callbacks: VerticalTabBarCallbacks,
    presentation: VerticalTabBarPresentation,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let hub_selected = props.active == Some(AppTabId::Hub);
    let settings_selected = props.active == Some(AppTabId::Settings);
    let hub_tooltip = if hub_selected && props.total_tabs > 1 {
        t!("layout.close_hub").to_string()
    } else {
        t!("hub.tab").to_string()
    };
    let settings_tooltip = if settings_selected {
        t!("layout.close_settings").to_string()
    } else {
        t!("settings.title").to_string()
    };
    let mode_toggle = props
        .show_tab_mode_toggle
        .then_some(callbacks.titlebar.on_toggle_tab_mode.clone())
        .flatten()
        .map(|cb| (props.tab_mode_grouped, cb));

    match presentation {
        VerticalTabBarPresentation::EmbeddedPanel => {
            let on_open_hub = Rc::clone(&callbacks.titlebar.on_open_hub);
            let on_open_settings = Rc::clone(&callbacks.titlebar.on_open_settings);
            let on_open_repo = callbacks.on_open_repo_picker.clone();
            let close_btn = callbacks
                .on_close_popover
                .map(|cb| crate::ui::workspace_dock::popover_close_button(cb).into_any_element());
            let rows = build_vertical_group_rows(
                &props,
                &callbacks.titlebar,
                1.0,
                false,
                callbacks.on_context_menu_open.as_ref(),
                window,
                cx,
            );

            v_flex()
                .id("vertical-tab-bar-embedded")
                .debug_selector(|| "vertical-tab-bar-embedded".into())
                .size_full()
                .min_h_0()
                .bg(colors.sidebar)
                .child(build_inline_action_bar(
                    "vtab-embedded-hub",
                    "vtab-embedded-settings",
                    "vtab-embedded-mode",
                    hub_selected,
                    settings_selected,
                    hub_tooltip,
                    settings_tooltip,
                    1.0,
                    on_open_hub,
                    on_open_settings,
                    mode_toggle,
                    close_btn,
                    colors,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .py_1p5()
                        .overflow_y_scrollbar()
                        .child(v_flex().w_full().gap_0p5().children(rows)),
                )
                .when_some(on_open_repo, |col, cb| {
                    col.child(sidebar_open_repo_footer(
                        "vtab-embedded-open-repo",
                        1.0,
                        cb,
                        colors,
                    ))
                })
                .into_any_element()
        }
        VerticalTabBarPresentation::StandaloneRail {
            expanded_width,
            expanded,
            motion_epoch,
            on_right,
        } => {
            let drag = window.use_keyed_state("vertical-tab-bar-drag", cx, |_, _| {
                Rc::new(RefCell::new(VerticalTabDragState::default()))
            });
            let drag_rc = drag.read(cx).clone();
            let rem_size = window.rem_size();
            let min_w = rems(crate::types::VERTICAL_TAB_BAR_MIN_WIDTH).to_pixels(rem_size);
            let max_w = rems(crate::types::VERTICAL_TAB_BAR_MAX_WIDTH).to_pixels(rem_size);
            let rail_w = rems(crate::types::VERTICAL_TAB_BAR_RAIL_WIDTH).to_pixels(rem_size);
            let (drag_active, target_w) = {
                let d = drag_rc.borrow();
                if d.active {
                    (
                        true,
                        d.live_width.unwrap_or(expanded_width).clamp(min_w, max_w),
                    )
                } else {
                    (false, expanded_width.clamp(min_w, max_w))
                }
            };
            let rail_motion = githunk_motion::sample_drawer_rail(
                gpui_kit::SharedString::from(format!("vertical-tab-rail-{motion_epoch}")),
                rail_w,
                target_w,
                expanded,
                drag_active,
                window,
                cx,
            );
            let progress = rail_motion.progress;
            let current_w = rail_motion.width;
            let floating = rail_motion.floating;
            let resizable = rail_motion.resizable;
            let drag_prepaint = Rc::clone(&drag_rc);
            let drag_handle = Rc::clone(&drag_rc);

            let on_open_hub = Rc::clone(&callbacks.titlebar.on_open_hub);
            let on_open_settings = Rc::clone(&callbacks.titlebar.on_open_settings);
            let on_open_repo = callbacks.on_open_repo_picker.clone();
            let on_hover = callbacks.on_hover;
            let rows = build_vertical_group_rows(
                &props,
                &callbacks.titlebar,
                progress,
                false,
                callbacks.on_context_menu_open.as_ref(),
                window,
                cx,
            );

            v_flex()
                .id("vertical-tab-bar")
                .debug_selector(|| "vertical-tab-bar".into())
                .relative()
                .flex_none()
                .w(current_w)
                .h_full()
                .overflow_hidden()
                .bg(colors.sidebar)
                .when(!on_right, |el| el.border_r_1())
                .when(on_right, |el| el.border_l_1())
                .border_color(colors.border)
                .occlude()
                .when(floating, |el| el.shadow_lg())
                .when_some(on_hover, |el, cb| {
                    el.on_hover(move |hovered, window, cx| cb(*hovered, window, cx))
                })
                .on_prepaint(move |bounds, _, _| {
                    let mut state = drag_prepaint.borrow_mut();
                    state.origin_x = bounds.left();
                    state.origin_right_x = bounds.right();
                    state.on_right = on_right;
                })
                .child(build_inline_action_bar(
                    "vertical-tab-hub",
                    "vertical-tab-settings",
                    "vertical-tab-mode-toggle",
                    hub_selected,
                    settings_selected,
                    hub_tooltip,
                    settings_tooltip,
                    progress,
                    on_open_hub,
                    on_open_settings,
                    mode_toggle,
                    None,
                    colors,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .py_1p5()
                        .overflow_y_scrollbar()
                        .child(v_flex().w_full().gap_0p5().children(rows)),
                )
                .when_some(on_open_repo, |col, cb| {
                    col.child(sidebar_open_repo_footer(
                        "vertical-tab-open-repo",
                        progress,
                        cb,
                        colors,
                    ))
                })
                .when(resizable, |el| {
                    el.child(
                        resize_handle("vertical-tab-resize-handle", Axis::Horizontal)
                            .inside(if on_right {
                                HandleEdge::Leading
                            } else {
                                HandleEdge::Trailing
                            })
                            .on_drag(VerticalTabResizeDrag, move |value, _, _, cx| {
                                cx.stop_propagation();
                                drag_handle.borrow_mut().active = true;
                                cx.new(|_| value.clone())
                            }),
                    )
                })
                .child(VerticalTabResizeTracker {
                    drag: drag_rc,
                    on_notify: callbacks.on_notify,
                    on_commit_width: callbacks.on_commit_width,
                })
                .into_any_element()
        }
        VerticalTabBarPresentation::Docked { width, on_right } => {
            let drag = window.use_keyed_state("vertical-tab-bar-drag", cx, |_, _| {
                Rc::new(RefCell::new(VerticalTabDragState::default()))
            });
            let drag_rc = drag.read(cx).clone();
            let rem_size = window.rem_size();
            let min_w = rems(crate::types::VERTICAL_TAB_BAR_MIN_WIDTH).to_pixels(rem_size);
            let max_w = rems(crate::types::VERTICAL_TAB_BAR_MAX_WIDTH).to_pixels(rem_size);
            let effective_width = {
                let d = drag_rc.borrow();
                if d.active {
                    d.live_width.unwrap_or(width).clamp(min_w, max_w)
                } else {
                    width.clamp(min_w, max_w)
                }
            };
            let drag_prepaint = Rc::clone(&drag_rc);
            let drag_handle = Rc::clone(&drag_rc);

            let on_open_hub = Rc::clone(&callbacks.titlebar.on_open_hub);
            let on_open_settings = Rc::clone(&callbacks.titlebar.on_open_settings);
            let on_open_repo = callbacks.on_open_repo_picker.clone();
            let rows = build_vertical_group_rows(
                &props,
                &callbacks.titlebar,
                1.0,
                false,
                callbacks.on_context_menu_open.as_ref(),
                window,
                cx,
            );

            v_flex()
                .id("vertical-tab-bar")
                .debug_selector(|| "vertical-tab-bar".into())
                .relative()
                .flex_none()
                .w(effective_width)
                .h_full()
                .overflow_hidden()
                .bg(colors.sidebar)
                .when(!on_right, |el| el.border_r_1())
                .when(on_right, |el| el.border_l_1())
                .border_color(colors.border)
                .on_prepaint(move |bounds, _, _| {
                    let mut state = drag_prepaint.borrow_mut();
                    state.origin_x = bounds.left();
                    state.origin_right_x = bounds.right();
                    state.on_right = on_right;
                })
                .child(build_inline_action_bar(
                    "vertical-tab-hub",
                    "vertical-tab-settings",
                    "vertical-tab-mode-toggle",
                    hub_selected,
                    settings_selected,
                    hub_tooltip,
                    settings_tooltip,
                    1.0,
                    on_open_hub,
                    on_open_settings,
                    mode_toggle,
                    None,
                    colors,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .py_1p5()
                        .overflow_y_scrollbar()
                        .child(v_flex().w_full().gap_0p5().children(rows)),
                )
                .when_some(on_open_repo, |col, cb| {
                    col.child(sidebar_open_repo_footer(
                        "vertical-tab-open-repo",
                        1.0,
                        cb,
                        colors,
                    ))
                })
                .child(
                    resize_handle("vertical-tab-resize-handle", Axis::Horizontal)
                        .inside(if on_right {
                            HandleEdge::Leading
                        } else {
                            HandleEdge::Trailing
                        })
                        .on_drag(VerticalTabResizeDrag, move |value, _, _, cx| {
                            cx.stop_propagation();
                            drag_handle.borrow_mut().active = true;
                            cx.new(|_| value.clone())
                        }),
                )
                .child(VerticalTabResizeTracker {
                    drag: drag_rc,
                    on_notify: callbacks.on_notify,
                    on_commit_width: callbacks.on_commit_width,
                })
                .into_any_element()
        }
    }
}
