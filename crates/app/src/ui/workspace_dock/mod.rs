mod panels;
mod renderers;

use std::{cell::RefCell, rc::Rc, sync::Arc};

use gpui_kit::{
    AnyElement, App, AppContext as _, Axis, Context, Div, Element, Empty, Entity, EventEmitter,
    FocusHandle, Focusable, GlobalElementId, InspectorElementId, InteractiveElement as _,
    IntoElement, LayoutId, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Render,
    Stateful, Style, Styled as _, Subscription, WeakEntity, Window,
    base::{ElementExt as _, HandleEdge, PANEL_MIN_SIZE, ResizeHandleContext},
    component::{
        dock::{
            BasePanel, BasePanelView, DockArea, DockAreaRenderer, DockContext, DockLayout,
            DockPlacement, DockSkin, DockToggleEvent, DropIndicator, NodeId, Panel, PanelControl,
            PanelEvent, PanelState, PanelStyle, TabGroupContext, TabGroupRenderer, panel_handle,
        },
        resizable::resize_handle,
    },
    div,
    prelude::FluentBuilder as _,
    px, rems,
};

use crate::{GitHunk, ui};

pub(crate) const INSPECTOR_DEFAULT_WIDTH: f32 = 19.;
pub(crate) const INSPECTOR_MIN_WIDTH: f32 = 17.;
pub(crate) const INSPECTOR_MAX_WIDTH: f32 = 28.;
pub(crate) const LOG_PANEL_DEFAULT_HEIGHT: f32 = 13.;
pub(crate) const LOG_PANEL_MIN_HEIGHT: f32 = 6.;
pub(crate) const LOG_PANEL_MAX_HEIGHT: f32 = 28.;

use panels::*;
use renderers::*;

#[derive(Clone)]
pub(crate) struct WorkspaceDock {
    area: Entity<DockArea>,
    drag: Rc<RefCell<SidebarDragState>>,
    _subscriptions: Rc<Vec<Subscription>>,
}

impl WorkspaceDock {
    pub(crate) fn new(
        sidebar_view: Entity<ui::sidebar::SidebarView>,
        initial_sidebar_width: Pixels,
        window: &mut Window,
        cx: &mut Context<GitHunk>,
    ) -> Self {
        let app = cx.entity();
        let drag = Rc::new(RefCell::new(SidebarDragState::default()));
        let renderer_drag = drag.clone();
        let mut skin_slot = None;
        let area = cx.new(|cx| {
            let skin = DockSkin::new(cx);
            skin_slot = Some(skin.clone());
            DockArea::new("workspace-dock", None, window, cx).with_renderer(Rc::new(
                WorkspaceDockRenderer {
                    skin,
                    drag: renderer_drag,
                },
            ))
        });
        let skin = skin_slot.expect("DockSkin created inside DockArea::new");
        skin.set_panel_style(PanelStyle::Auto, cx);
        skin.set_toggle_button_visible(false, cx);
        skin.set_close_button_visible(false, cx);
        skin.set_collapsed_tab_bar_visible(false, cx);
        skin.set_split_divider_line_visible(false, cx);

        let sidebar_panel = cx.new(|cx| WorkspaceSidebarPanel::new(&app, sidebar_view, cx));
        let center_panel = cx.new(|cx| WorkspaceCenterPanel::new(&app, cx));
        let inspector_panel = cx.new(|cx| WorkspaceInspectorPanel::new(&app, cx));
        let log_panel = cx.new(|cx| WorkspaceLogPanel::new(&app, cx));

        let rem_size = window.rem_size();
        let clamped_left = initial_sidebar_width.clamp(
            rems(crate::app::SIDEBAR_MIN_EXPANDED_WIDTH)
                .to_pixels(rem_size)
                .max(PANEL_MIN_SIZE),
            rems(crate::app::SIDEBAR_MAX_WIDTH).to_pixels(rem_size),
        );
        area.update(cx, |area, cx| {
            area.set_locked(true, window, cx);
            area.set_center(
                DockLayout::tabs().panel_view(panel_handle(center_panel), cx),
                window,
                cx,
            );
            area.set_dock(
                DockPlacement::Left,
                DockLayout::tabs().panel_view(panel_handle(sidebar_panel), cx),
                window,
                cx,
            );
            area.set_dock_size(DockPlacement::Left, clamped_left, window, cx);
            area.set_dock_collapsible(DockPlacement::Left, true, window, cx);

            area.set_dock(
                DockPlacement::Right,
                DockLayout::tabs().panel_view(panel_handle(inspector_panel), cx),
                window,
                cx,
            );
            area.set_dock_size(
                DockPlacement::Right,
                rems(INSPECTOR_DEFAULT_WIDTH).to_pixels(rem_size),
                window,
                cx,
            );
            area.set_dock_collapsible(DockPlacement::Right, true, window, cx);

            area.set_dock(
                DockPlacement::Bottom,
                DockLayout::tabs().panel_view(panel_handle(log_panel), cx),
                window,
                cx,
            );
            area.set_dock_size(
                DockPlacement::Bottom,
                rems(LOG_PANEL_DEFAULT_HEIGHT).to_pixels(rem_size),
                window,
                cx,
            );
            area.set_dock_collapsible(DockPlacement::Bottom, true, window, cx);
            if area.is_dock_open(DockPlacement::Bottom) {
                area.toggle_dock(DockPlacement::Bottom, window, cx);
            }
        });

        let toggle_sub =
            cx.subscribe_in(&area, window, |app, _, event: &DockToggleEvent, _, cx| {
                if event.placement() == DockPlacement::Bottom
                    && app.bottom_panel.log_panel_open != event.is_open()
                {
                    app.bottom_panel.log_panel_open = event.is_open();
                    cx.notify();
                }
            });
        let clamp_sub = cx.observe_in(&area, window, |app, area, window, cx| {
            app.workspace_dock.clamp_dock_sizes(&area, window, cx);
        });

        Self {
            area,
            drag,
            _subscriptions: Rc::new(vec![toggle_sub, clamp_sub]),
        }
    }

    pub(crate) fn clamp_dock_sizes(
        &self,
        area: &Entity<DockArea>,
        window: &mut Window,
        cx: &mut Context<GitHunk>,
    ) {
        let rem_size = window.rem_size();
        let left_min = rems(crate::app::SIDEBAR_MIN_EXPANDED_WIDTH)
            .to_pixels(rem_size)
            .max(PANEL_MIN_SIZE);
        let left_max = rems(crate::app::SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
        let right_min = rems(INSPECTOR_MIN_WIDTH).to_pixels(rem_size);
        let right_max = rems(INSPECTOR_MAX_WIDTH).to_pixels(rem_size);
        let bottom_min = rems(LOG_PANEL_MIN_HEIGHT).to_pixels(rem_size);
        let bottom_max = rems(LOG_PANEL_MAX_HEIGHT).to_pixels(rem_size);

        area.update(cx, |area, cx| {
            if let Some(size) = area.dock_size(DockPlacement::Left) {
                let clamped = size.clamp(left_min, left_max);
                if (size - clamped).abs() >= px(0.5) {
                    area.set_dock_size(DockPlacement::Left, clamped, window, cx);
                }
            }
            if let Some(size) = area.dock_size(DockPlacement::Right) {
                let clamped = size.clamp(right_min, right_max);
                if (size - clamped).abs() >= px(0.5) {
                    area.set_dock_size(DockPlacement::Right, clamped, window, cx);
                }
            }
            if let Some(size) = area.dock_size(DockPlacement::Bottom) {
                let clamped = size.clamp(bottom_min, bottom_max);
                if (size - clamped).abs() >= px(0.5) {
                    area.set_dock_size(DockPlacement::Bottom, clamped, window, cx);
                }
            }
        });
    }

    pub(crate) fn set_bottom_open(
        &self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<GitHunk>,
    ) {
        self.area.update(cx, |area, cx| {
            if area.is_dock_open(DockPlacement::Bottom) != open {
                area.toggle_dock(DockPlacement::Bottom, window, cx);
            }
        });
    }

    pub(crate) fn set_inspector_collapsed(
        &self,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<GitHunk>,
    ) {
        self.area.update(cx, |area, cx| {
            if area.is_dock_open(DockPlacement::Right) == collapsed {
                area.toggle_dock(DockPlacement::Right, window, cx);
            }
        });
    }

    pub(crate) fn set_sidebar_width(
        &self,
        collapsed: bool,
        expanded_width: Pixels,
        window: &mut Window,
        cx: &mut Context<GitHunk>,
    ) {
        let rem_size = window.rem_size();
        let clamped = expanded_width.clamp(
            rems(crate::app::SIDEBAR_MIN_EXPANDED_WIDTH)
                .to_pixels(rem_size)
                .max(PANEL_MIN_SIZE),
            rems(crate::app::SIDEBAR_MAX_WIDTH).to_pixels(rem_size),
        );
        self.area.update(cx, |area, cx| {
            if area.is_dock_open(DockPlacement::Left) == collapsed {
                area.toggle_dock(DockPlacement::Left, window, cx);
            }
            if !collapsed
                && area
                    .dock_size(DockPlacement::Left)
                    .is_none_or(|current| (current - clamped).abs() >= px(0.5))
            {
                area.set_dock_size(DockPlacement::Left, clamped, window, cx);
            }
        });
    }

    pub(crate) fn render(
        &self,
        app: &mut GitHunk,
        window: &mut Window,
        cx: &mut Context<GitHunk>,
    ) -> AnyElement {
        let rem_size = window.rem_size();
        let sidebar_collapsed = app
            .active_tab()
            .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
        let (drag_active, live_width) = {
            let drag = self.drag.borrow();
            (drag.active, drag.live_width)
        };
        let threshold = rems(crate::app::SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
        let sidebar_rail = if drag_active {
            live_width.is_some_and(|width| width < threshold)
        } else {
            sidebar_collapsed
        };
        let target_left_width = if drag_active {
            live_width.unwrap_or(app.sidebar_expanded_width)
        } else {
            app.sidebar_expanded_width
        };
        self.set_sidebar_width(sidebar_rail, target_left_width, window, cx);
        self.set_bottom_open(app.bottom_panel.log_panel_open, window, cx);
        self.set_inspector_collapsed(app.inspector_collapsed, window, cx);

        let rail_width = if drag_active && sidebar_rail {
            live_width.unwrap_or_else(|| rems(crate::app::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size))
        } else {
            rems(crate::app::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size)
        };
        let sidebar_view = app.sidebar_view.clone();
        let drag_prepaint = self.drag.clone();
        let drag_handle = self.drag.clone();
        let app_weak = cx.weak_entity();
        let area_weak = self.area.downgrade();

        div()
            .id("workspace-dock-shell")
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .on_prepaint(move |bounds, _, _| {
                drag_prepaint.borrow_mut().origin_x = bounds.left();
            })
            .when(sidebar_rail, move |shell| {
                shell.child(
                    div()
                        .id("workspace-sidebar-rail-slot")
                        .relative()
                        .flex_none()
                        .h_full()
                        .w(rail_width)
                        .debug_selector(|| "workspace-sidebar".into())
                        .child(ui::sidebar::render_collapsed(
                            &sidebar_view,
                            app,
                            window,
                            cx,
                        ))
                        .child(sidebar_resize_handle(
                            "workspace-sidebar-rail-handle",
                            drag_handle,
                        )),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .child(self.area.clone()),
            )
            .child(SidebarResizeTracker {
                app: app_weak,
                area: area_weak,
                drag: self.drag.clone(),
            })
            .into_any_element()
    }
}
