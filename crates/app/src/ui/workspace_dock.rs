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

#[derive(Clone, Default)]
struct SidebarDragState {
    active: bool,
    origin_x: Pixels,
    live_width: Option<Pixels>,
}

#[derive(Clone)]
struct SidebarResizeDrag;

impl Render for SidebarResizeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

fn sidebar_resize_handle(
    id: &'static str,
    drag: Rc<RefCell<SidebarDragState>>,
) -> impl IntoElement {
    resize_handle(id, Axis::Horizontal)
        .inside(HandleEdge::Trailing)
        .on_drag(SidebarResizeDrag, move |value, _, _, cx| {
            cx.stop_propagation();
            drag.borrow_mut().active = true;
            cx.new(|_| value.clone())
        })
}

struct WorkspaceTabGroupRenderer {
    inner: Rc<dyn TabGroupRenderer>,
}

impl TabGroupRenderer for WorkspaceTabGroupRenderer {
    fn frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.frame(group, window, cx)
    }

    fn content_frame(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        self.inner.content_frame(group, window, cx)
    }

    fn render_tab_bar(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.inner.render_tab_bar(group, window, cx)
    }

    fn render_active_panel(
        &self,
        panel: gpui_kit::AnyView,
        group: &TabGroupContext,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        if group.is_collapsed() {
            return Empty.into_any_element();
        }
        div()
            .id("tab-content")
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(panel)
            .into_any_element()
    }

    fn render_drop_indicator(
        &self,
        indicator: DropIndicator,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.inner.render_drop_indicator(indicator, window, cx)
    }

    fn render_empty(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.inner.render_empty(group, window, cx)
    }
}

struct WorkspaceDockRenderer {
    skin: Rc<DockSkin>,
    drag: Rc<RefCell<SidebarDragState>>,
}

impl DockAreaRenderer for WorkspaceDockRenderer {
    fn closed_dock_extent(&self, placement: DockPlacement) -> Pixels {
        self.skin.closed_dock_extent(placement)
    }

    fn frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.skin.frame(window, cx)
    }

    fn split_frame(
        &self,
        node: NodeId,
        axis: Axis,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        self.skin.split_frame(node, axis, window, cx)
    }

    fn center_frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.skin.center_frame(window, cx)
    }

    fn render_split_handle(
        &self,
        handle: &ResizeHandleContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.skin.render_split_handle(handle, window, cx)
    }

    fn render_dock(
        &self,
        dock: &DockContext,
        content: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if dock.placement() == DockPlacement::Left {
            return div()
                .flex()
                .size_full()
                .relative()
                .child(content)
                .child(sidebar_resize_handle(
                    "resize-handle-left",
                    self.drag.clone(),
                ))
                .into_any_element();
        }
        self.skin.render_dock(dock, content, window, cx)
    }

    fn build_placeholder(
        &self,
        state: &PanelState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<dyn BasePanelView>> {
        self.skin.build_placeholder(state, window, cx)
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(WorkspaceTabGroupRenderer {
            inner: self.skin.tab_group_renderer(),
        })
    }
}

struct WorkspaceSidebarPanel {
    sidebar_view: Entity<ui::sidebar::SidebarView>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceSidebarPanel {
    fn new(
        app: &Entity<GitHunk>,
        sidebar_view: Entity<ui::sidebar::SidebarView>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            cx.observe(app, |_, _, cx| cx.notify()),
            cx.observe(&sidebar_view, |_, _, cx| cx.notify()),
        ];
        Self {
            sidebar_view,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }
}

impl EventEmitter<PanelEvent> for WorkspaceSidebarPanel {}

impl Focusable for WorkspaceSidebarPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for WorkspaceSidebarPanel {
    fn panel_name(&self) -> &'static str {
        "WorkspaceSidebarPanel"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for WorkspaceSidebarPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::t!("dock.sidebar").to_string()
    }

    fn title_bar(&self, _: &App) -> bool {
        false
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }
}

impl Render for WorkspaceSidebarPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .debug_selector(|| "workspace-sidebar".into())
            .child(self.sidebar_view.clone())
    }
}

struct WorkspaceCenterPanel {
    app: WeakEntity<GitHunk>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceCenterPanel {
    fn new(app: &Entity<GitHunk>, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.observe(app, |_, _, cx| cx.notify())];
        Self {
            app: app.downgrade(),
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }
}

impl EventEmitter<PanelEvent> for WorkspaceCenterPanel {}

impl Focusable for WorkspaceCenterPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for WorkspaceCenterPanel {
    fn panel_name(&self) -> &'static str {
        "WorkspaceCenterPanel"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for WorkspaceCenterPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::t!("dock.history").to_string()
    }

    fn title_bar(&self, _: &App) -> bool {
        false
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }
}

impl Render for WorkspaceCenterPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self
            .app
            .update(cx, |app, cx| app.render_workspace_center(window, cx))
            .unwrap_or_else(|_| div().into_any_element());
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .debug_selector(|| "workspace-center".into())
            .child(content)
    }
}

struct WorkspaceInspectorPanel {
    app: WeakEntity<GitHunk>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceInspectorPanel {
    fn new(app: &Entity<GitHunk>, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.observe(app, |_, _, cx| cx.notify())];
        Self {
            app: app.downgrade(),
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }
}

impl EventEmitter<PanelEvent> for WorkspaceInspectorPanel {}

impl Focusable for WorkspaceInspectorPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for WorkspaceInspectorPanel {
    fn panel_name(&self) -> &'static str {
        "WorkspaceInspectorPanel"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for WorkspaceInspectorPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::t!("dock.inspector").to_string()
    }

    fn title_bar(&self, _: &App) -> bool {
        false
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }
}

impl Render for WorkspaceInspectorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self
            .app
            .update(cx, |app, cx| app.render_workspace_inspector(window, cx))
            .unwrap_or_else(|_| div().into_any_element());
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .debug_selector(|| "workspace-inspector".into())
            .child(content)
    }
}

struct WorkspaceLogPanel {
    app: WeakEntity<GitHunk>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceLogPanel {
    fn new(app: &Entity<GitHunk>, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.observe(app, |_, _, cx| cx.notify())];
        Self {
            app: app.downgrade(),
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }
}

impl EventEmitter<PanelEvent> for WorkspaceLogPanel {}

impl Focusable for WorkspaceLogPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for WorkspaceLogPanel {
    fn panel_name(&self) -> &'static str {
        "WorkspaceLogPanel"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for WorkspaceLogPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::t!("log_panel.title").to_string()
    }

    fn title_bar(&self, _: &App) -> bool {
        false
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }
}

impl Render for WorkspaceLogPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app
            .update(cx, |app, cx| app.render_workspace_log_panel(window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

struct SidebarResizeTracker {
    app: WeakEntity<GitHunk>,
    area: WeakEntity<DockArea>,
    drag: Rc<RefCell<SidebarDragState>>,
}

impl Element for SidebarResizeTracker {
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
        _: gpui_kit::Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: gpui_kit::Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        let drag = self.drag.clone();
        let app = self.app.clone();
        let area = self.area.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() || !drag.borrow().active {
                return;
            }
            let rem_size = window.rem_size();
            let max_width = rems(crate::SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
            let live = {
                let mut state = drag.borrow_mut();
                let live = (event.position.x - state.origin_x).clamp(px(0.), max_width);
                state.live_width = Some(live);
                live
            };
            let show_rail = live < rems(crate::SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
            let min_expanded = rems(crate::SIDEBAR_MIN_EXPANDED_WIDTH)
                .to_pixels(rem_size)
                .max(PANEL_MIN_SIZE);
            let dock_width = live.clamp(min_expanded, max_width);
            _ = area.update(cx, |area, cx| {
                if show_rail {
                    if area.is_dock_open(DockPlacement::Left) {
                        area.toggle_dock(DockPlacement::Left, window, cx);
                    }
                } else {
                    if !area.is_dock_open(DockPlacement::Left) {
                        area.toggle_dock(DockPlacement::Left, window, cx);
                    }
                    area.set_dock_size(DockPlacement::Left, dock_width, window, cx);
                }
            });
            _ = app.update(cx, |_, cx| cx.notify());
        });

        let drag = self.drag.clone();
        let app = self.app.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
            if !phase.bubble() || !drag.borrow().active {
                return;
            }
            let live = {
                let mut state = drag.borrow_mut();
                state.active = false;
                state.live_width.take()
            };
            _ = app.update(cx, |app, cx| {
                app.commit_sidebar_live_width(live, window, cx);
            });
        });
    }
}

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
            rems(crate::SIDEBAR_MIN_EXPANDED_WIDTH)
                .to_pixels(rem_size)
                .max(PANEL_MIN_SIZE),
            rems(crate::SIDEBAR_MAX_WIDTH).to_pixels(rem_size),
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
                    && app.log_panel_open != event.is_open()
                {
                    app.log_panel_open = event.is_open();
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
        let left_min = rems(crate::SIDEBAR_MIN_EXPANDED_WIDTH)
            .to_pixels(rem_size)
            .max(PANEL_MIN_SIZE);
        let left_max = rems(crate::SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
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
            rems(crate::SIDEBAR_MIN_EXPANDED_WIDTH)
                .to_pixels(rem_size)
                .max(PANEL_MIN_SIZE),
            rems(crate::SIDEBAR_MAX_WIDTH).to_pixels(rem_size),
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
        let threshold = rems(crate::SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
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
        self.set_bottom_open(app.log_panel_open, window, cx);
        self.set_inspector_collapsed(app.inspector_collapsed, window, cx);

        let rail_width = if drag_active && sidebar_rail {
            live_width.unwrap_or_else(|| rems(crate::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size))
        } else {
            rems(crate::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size)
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
