use super::*;

pub(super) struct WorkspaceCenterPanel {
    pub(super) render_content: DockPanelRenderFn,
    pub(super) bottom_open: Rc<Cell<bool>>,
    pub(super) focus_handle: FocusHandle,
    pub(super) _subscriptions: Vec<Subscription>,
}

impl WorkspaceCenterPanel {
    pub(super) fn new<H: 'static>(
        host: &Entity<H>,
        render_content: DockPanelRenderFn,
        bottom_open: Rc<Cell<bool>>,
        dock_active: Rc<Cell<bool>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![cx.observe(host, move |_, _, cx| {
            if dock_active.get() {
                cx.notify();
            }
        })];
        Self {
            render_content,
            bottom_open,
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
        let _ = self.bottom_open.get();
        let content = (self.render_content)(window, cx);
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .debug_selector(|| "workspace-center".into())
            .child(content)
    }
}

pub(super) struct WorkspaceInspectorPanel {
    pub(super) render_content: DockPanelRenderFn,
    pub(super) visible: Rc<Cell<bool>>,
    pub(super) focus_handle: FocusHandle,
    pub(super) _subscriptions: Vec<Subscription>,
}

impl WorkspaceInspectorPanel {
    pub(super) fn new<H: 'static>(
        host: &Entity<H>,
        render_content: DockPanelRenderFn,
        visible: Rc<Cell<bool>>,
        dock_active: Rc<Cell<bool>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe_visible = visible.clone();
        let subscriptions = vec![cx.observe(host, move |_, _, cx| {
            if dock_active.get() && observe_visible.get() {
                cx.notify();
            }
        })];
        Self {
            render_content,
            visible,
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
        let _ = self.visible.get();
        let content = (self.render_content)(window, cx);
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(cx.theme().colors.sidebar)
            .debug_selector(|| "workspace-inspector".into())
            .child(content)
    }
}

pub(super) struct WorkspaceLogPanel {
    pub(super) render_content: DockPanelRenderFn,
    pub(super) visible: Rc<Cell<bool>>,
    pub(super) focus_handle: FocusHandle,
    pub(super) _subscriptions: Vec<Subscription>,
}

impl WorkspaceLogPanel {
    pub(super) fn new<H: 'static>(
        host: &Entity<H>,
        render_content: DockPanelRenderFn,
        visible: Rc<Cell<bool>>,
        dock_active: Rc<Cell<bool>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe_visible = visible.clone();
        let subscriptions = vec![cx.observe(host, move |_, _, cx| {
            if dock_active.get() && observe_visible.get() {
                cx.notify();
            }
        })];
        Self {
            render_content,
            visible,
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
        let _ = self.visible.get();
        (self.render_content)(window, cx)
    }
}

pub(super) struct SidebarResizeTracker {
    pub(super) on_notify: DockNotifyCallback,
    pub(super) on_commit_sidebar_width: DockSidebarWidthCallback,
    pub(super) drag: Rc<RefCell<SidebarDragState>>,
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
        let on_notify = self.on_notify.clone();
        let on_commit_move = self.on_commit_sidebar_width.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() || !drag.borrow().active {
                return;
            }
            if event.pressed_button != Some(gpui_kit::MouseButton::Left) {
                let live = {
                    let mut state = drag.borrow_mut();
                    state.active = false;
                    state.live_width.take()
                };
                on_commit_move(live, window, cx);
                return;
            }
            let rem_size = window.rem_size();
            let max_width = rems(crate::types::SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
            {
                let mut state = drag.borrow_mut();
                let min_width = if state.popover_mode {
                    rems(crate::types::SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size)
                } else {
                    rems(crate::types::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size)
                };
                let raw = if state.nav_on_right {
                    state.origin_right_x - event.position.x
                } else {
                    event.position.x - state.origin_x
                };
                let live = raw.clamp(min_width, max_width);
                state.live_width = Some(live);
            }
            on_notify(cx);
        });

        let drag = self.drag.clone();
        let on_commit_sidebar_width = self.on_commit_sidebar_width.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
            if !phase.capture() || !drag.borrow().active {
                return;
            }
            let live = {
                let mut state = drag.borrow_mut();
                state.active = false;
                state.live_width.take()
            };
            on_commit_sidebar_width(live, window, cx);
        });
    }
}
