use super::*;

pub(super) struct WorkspaceSidebarPanel {
    pub(super) sidebar_view: Entity<ui::sidebar::SidebarView>,
    pub(super) focus_handle: FocusHandle,
    pub(super) _subscriptions: Vec<Subscription>,
}

impl WorkspaceSidebarPanel {
    pub(super) fn new(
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

pub(super) struct WorkspaceCenterPanel {
    pub(super) app: WeakEntity<GitHunk>,
    pub(super) focus_handle: FocusHandle,
    pub(super) _subscriptions: Vec<Subscription>,
}

impl WorkspaceCenterPanel {
    pub(super) fn new(app: &Entity<GitHunk>, cx: &mut Context<Self>) -> Self {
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

pub(super) struct WorkspaceInspectorPanel {
    pub(super) app: WeakEntity<GitHunk>,
    pub(super) focus_handle: FocusHandle,
    pub(super) _subscriptions: Vec<Subscription>,
}

impl WorkspaceInspectorPanel {
    pub(super) fn new(app: &Entity<GitHunk>, cx: &mut Context<Self>) -> Self {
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

pub(super) struct WorkspaceLogPanel {
    pub(super) app: WeakEntity<GitHunk>,
    pub(super) focus_handle: FocusHandle,
    pub(super) _subscriptions: Vec<Subscription>,
}

impl WorkspaceLogPanel {
    pub(super) fn new(app: &Entity<GitHunk>, cx: &mut Context<Self>) -> Self {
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

pub(super) struct SidebarResizeTracker {
    pub(super) app: WeakEntity<GitHunk>,
    pub(super) area: WeakEntity<DockArea>,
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
        let app = self.app.clone();
        let area = self.area.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() || !drag.borrow().active {
                return;
            }
            let rem_size = window.rem_size();
            let max_width = rems(crate::app::SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
            let live = {
                let mut state = drag.borrow_mut();
                let live = (event.position.x - state.origin_x).clamp(px(0.), max_width);
                state.live_width = Some(live);
                live
            };
            let show_rail = live < rems(crate::app::SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
            let min_expanded = rems(crate::app::SIDEBAR_MIN_EXPANDED_WIDTH)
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
