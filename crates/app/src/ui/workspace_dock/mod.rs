mod panels;
mod renderers;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use gpui_kit::{
    AnyElement, App, AppContext as _, Axis, Context, Div, Element, Empty, Entity, EventEmitter,
    FocusHandle, Focusable, GlobalElementId, InspectorElementId, InteractiveElement as _,
    IntoElement, LayoutId, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Render,
    Stateful, Style, Styled as _, Subscription, Window,
    base::{ElementExt as _, HandleEdge, PANEL_MIN_SIZE, ResizeHandleContext},
    component::{
        ActiveTheme as _,
        dock::{
            BasePanel, BasePanelView, DockArea, DockAreaRenderer, DockContext, DockEvent,
            DockLayout, DockPlacement, DockSkin, DockToggleEvent, DropIndicator, NodeId, Panel,
            PanelControl, PanelEvent, PanelState, PanelStyle, TabGroupContext, TabGroupRenderer,
            panel_handle,
        },
        resizable::resize_handle,
    },
    div, px, rems,
};

use crate::ui;

pub(crate) const INSPECTOR_DEFAULT_WIDTH: f32 = 19.;
pub(crate) const INSPECTOR_MIN_WIDTH: f32 = 17.;
pub(crate) const INSPECTOR_MAX_WIDTH: f32 = 28.;
pub(crate) const LOG_PANEL_DEFAULT_HEIGHT: f32 = 13.;

#[derive(Clone, Copy, Debug)]
pub(crate) struct WorkspaceDockInitialLayout {
    pub(crate) left_width: Pixels,
    pub(crate) right_width: Pixels,
    pub(crate) right_collapsed: bool,
    pub(crate) bottom_height: Pixels,
    pub(crate) bottom_open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DockLayoutSnapshot {
    pub(crate) right_width: Option<Pixels>,
    pub(crate) right_collapsed: bool,
    pub(crate) bottom_height: Option<Pixels>,
    pub(crate) bottom_open: bool,
}

pub(crate) type DockPanelRenderFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;
pub(crate) type DockBottomToggleCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub(crate) type DockLayoutChangedCallback = Rc<dyn Fn(DockLayoutSnapshot, &mut App)>;
pub(crate) type DockNotifyCallback = Rc<dyn Fn(&mut App)>;
pub(crate) type DockSidebarWidthCallback = Rc<dyn Fn(Option<Pixels>, &mut Window, &mut App)>;

pub(crate) struct WorkspaceDockCallbacks {
    pub(crate) render_center: DockPanelRenderFn,
    pub(crate) render_inspector: DockPanelRenderFn,
    pub(crate) render_log_panel: DockPanelRenderFn,
    pub(crate) on_bottom_toggled: DockBottomToggleCallback,
    pub(crate) on_layout_changed: DockLayoutChangedCallback,
}

pub(crate) struct WorkspaceDockRenderProps {
    pub(crate) sidebar_collapsed: bool,
    pub(crate) sidebar_expanded_width: Pixels,
    pub(crate) log_panel_open: bool,
    pub(crate) inspector_collapsed: bool,
    pub(crate) on_notify: DockNotifyCallback,
    pub(crate) on_commit_sidebar_width: DockSidebarWidthCallback,
}

use panels::*;
use renderers::*;

fn clamp_dock_sizes(area: &Entity<DockArea>, window: &mut Window, cx: &mut App) {
    let rem_size = window.rem_size();
    let right_min = rems(INSPECTOR_MIN_WIDTH).to_pixels(rem_size);
    let right_max = rems(INSPECTOR_MAX_WIDTH).to_pixels(rem_size);

    area.update(cx, |area, cx| {
        if let Some(size) = area.dock_size(DockPlacement::Right) {
            let clamped = size.clamp(right_min, right_max);
            if (size - clamped).abs() >= px(0.5) {
                area.set_dock_size(DockPlacement::Right, clamped, window, cx);
            }
        }
    });
}

fn read_layout_snapshot(area: &DockArea) -> DockLayoutSnapshot {
    DockLayoutSnapshot {
        right_width: area.dock_size(DockPlacement::Right),
        right_collapsed: !area.is_dock_open(DockPlacement::Right),
        bottom_height: area.dock_size(DockPlacement::Bottom),
        bottom_open: area.is_dock_open(DockPlacement::Bottom),
    }
}

#[derive(Clone)]
pub(crate) struct WorkspaceDock {
    area: Entity<DockArea>,
    sidebar_view: Entity<ui::sidebar::SidebarView>,
    drag: Rc<RefCell<SidebarDragState>>,
    bottom_open: Rc<Cell<bool>>,
    _subscriptions: Rc<Vec<Subscription>>,
}

impl WorkspaceDock {
    pub(crate) fn new<H: 'static>(
        sidebar_view: Entity<ui::sidebar::SidebarView>,
        initial: WorkspaceDockInitialLayout,
        callbacks: WorkspaceDockCallbacks,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> Self {
        let _ = initial.left_width;
        let host = cx.entity();
        let drag = Rc::new(RefCell::new(SidebarDragState::default()));
        let bottom_open = Rc::new(Cell::new(initial.bottom_open));
        let mut skin_slot = None;
        let area = cx.new(|cx| {
            let skin = DockSkin::new(cx);
            skin_slot = Some(skin.clone());
            DockArea::new("workspace-dock", None, window, cx)
                .with_renderer(Rc::new(WorkspaceDockRenderer { skin }))
        });
        let skin = skin_slot.expect("DockSkin created inside DockArea::new");
        skin.set_panel_style(PanelStyle::Auto, cx);
        skin.set_toggle_button_visible(false, cx);
        skin.set_close_button_visible(false, cx);
        skin.set_collapsed_tab_bar_visible(false, cx);
        skin.set_split_divider_line_visible(false, cx);

        let center_panel = cx.new(|cx| {
            WorkspaceCenterPanel::new(&host, callbacks.render_center, bottom_open.clone(), cx)
        });
        let inspector_panel =
            cx.new(|cx| WorkspaceInspectorPanel::new(&host, callbacks.render_inspector, cx));
        let log_panel = cx.new(|cx| WorkspaceLogPanel::new(&host, callbacks.render_log_panel, cx));

        let rem_size = window.rem_size();
        let clamped_right = initial.right_width.clamp(
            rems(INSPECTOR_MIN_WIDTH).to_pixels(rem_size),
            rems(INSPECTOR_MAX_WIDTH).to_pixels(rem_size),
        );
        let bottom_height = initial.bottom_height.max(PANEL_MIN_SIZE);
        area.update(cx, |area, cx| {
            area.set_locked(true, window, cx);
            area.set_center(
                DockLayout::tabs().panel_view(panel_handle(center_panel), cx),
                window,
                cx,
            );

            area.set_dock(
                DockPlacement::Right,
                DockLayout::tabs().panel_view(panel_handle(inspector_panel), cx),
                window,
                cx,
            );
            area.set_dock_size(DockPlacement::Right, clamped_right, window, cx);
            area.set_dock_collapsible(DockPlacement::Right, true, window, cx);
            if area.is_dock_open(DockPlacement::Right) == initial.right_collapsed {
                area.toggle_dock(DockPlacement::Right, window, cx);
            }

            area.set_dock(
                DockPlacement::Bottom,
                DockLayout::tabs().panel_view(panel_handle(log_panel), cx),
                window,
                cx,
            );
            area.set_dock_size(DockPlacement::Bottom, bottom_height, window, cx);
            area.set_dock_collapsible(DockPlacement::Bottom, true, window, cx);
            if area.is_dock_open(DockPlacement::Bottom) != initial.bottom_open {
                area.toggle_dock(DockPlacement::Bottom, window, cx);
            }
        });

        let on_bottom_toggled = callbacks.on_bottom_toggled;
        let toggle_sub = cx.subscribe_in(
            &area,
            window,
            move |_, _, event: &DockToggleEvent, window, cx| {
                if event.placement() == DockPlacement::Bottom {
                    on_bottom_toggled(event.is_open(), window, cx);
                }
            },
        );
        let on_layout_changed = callbacks.on_layout_changed;
        let layout_sub =
            cx.subscribe_in(&area, window, move |_, area, event: &DockEvent, _, cx| {
                if matches!(event, DockEvent::LayoutChanged) {
                    let snapshot = read_layout_snapshot(area.read(cx));
                    let on_layout_changed = on_layout_changed.clone();
                    cx.defer(move |cx| {
                        on_layout_changed(snapshot, cx);
                    });
                }
            });
        let clamp_sub = cx.observe_in(&area, window, |_, area, window, cx| {
            clamp_dock_sizes(&area, window, cx);
        });

        Self {
            area,
            sidebar_view,
            drag,
            bottom_open,
            _subscriptions: Rc::new(vec![toggle_sub, layout_sub, clamp_sub]),
        }
    }

    #[cfg(test)]
    pub(crate) fn dock_size(&self, placement: DockPlacement, cx: &App) -> Option<Pixels> {
        self.area.read(cx).dock_size(placement)
    }

    #[cfg(test)]
    pub(crate) fn set_bottom_height_for_test(
        &self,
        height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.area.update(cx, |area, cx| {
            area.set_dock_size(DockPlacement::Bottom, height, window, cx);
            cx.emit(DockEvent::LayoutChanged);
        });
    }

    pub(crate) fn set_bottom_open(&self, open: bool, window: &mut Window, cx: &mut App) {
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
        cx: &mut App,
    ) {
        self.area.update(cx, |area, cx| {
            if area.is_dock_open(DockPlacement::Right) == collapsed {
                area.toggle_dock(DockPlacement::Right, window, cx);
            }
        });
    }

    pub(crate) fn set_sidebar_width(
        &self,
        _collapsed: bool,
        _expanded_width: Pixels,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    pub(crate) fn render(
        &self,
        props: WorkspaceDockRenderProps,
        render_collapsed_sidebar: impl FnOnce(&mut Window, &mut App) -> AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let rem_size = window.rem_size();
        let rail_min = rems(crate::app::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size);
        let max_width = rems(crate::app::SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
        let threshold = rems(crate::app::SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
        let (drag_active, live_width) = {
            let drag = self.drag.borrow();
            (drag.active, drag.live_width)
        };
        let sidebar_rail = if drag_active {
            live_width.is_some_and(|width| width < threshold)
        } else {
            props.sidebar_collapsed
        };
        self.bottom_open.set(props.log_panel_open);
        self.set_bottom_open(props.log_panel_open, window, cx);
        self.set_inspector_collapsed(props.inspector_collapsed, window, cx);

        let sidebar_width = if drag_active {
            live_width
                .unwrap_or(if sidebar_rail {
                    rail_min
                } else {
                    props.sidebar_expanded_width
                })
                .clamp(rail_min, max_width)
        } else if sidebar_rail {
            rail_min
        } else {
            props.sidebar_expanded_width.clamp(threshold, max_width)
        };
        let drag_prepaint = self.drag.clone();
        let drag_handle = self.drag.clone();
        let sidebar_slot = if sidebar_rail {
            div()
                .id("workspace-sidebar-rail-slot")
                .relative()
                .flex_none()
                .h_full()
                .w(sidebar_width)
                .debug_selector(|| "workspace-sidebar".into())
                .child(render_collapsed_sidebar(window, cx))
                .child(sidebar_resize_handle(
                    "workspace-sidebar-rail-handle",
                    drag_handle,
                ))
        } else {
            div()
                .id("workspace-sidebar-slot")
                .relative()
                .flex_none()
                .h_full()
                .w(sidebar_width)
                .overflow_hidden()
                .child(self.sidebar_view.clone())
                .child(sidebar_resize_handle("resize-handle-left", drag_handle))
        };

        div()
            .id("workspace-dock-shell")
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(cx.theme().colors.sidebar)
            .overflow_hidden()
            .on_prepaint(move |bounds, _, _| {
                drag_prepaint.borrow_mut().origin_x = bounds.left();
            })
            .child(sidebar_slot)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .child(self.area.clone()),
            )
            .child(SidebarResizeTracker {
                on_notify: props.on_notify,
                on_commit_sidebar_width: props.on_commit_sidebar_width,
                drag: self.drag.clone(),
            })
            .into_any_element()
    }
}
