use super::*;

#[derive(Clone, Default)]
pub(super) struct SidebarDragState {
    pub(super) active: bool,
    pub(super) origin_x: Pixels,
    pub(super) origin_right_x: Pixels,
    pub(super) nav_on_right: bool,
    pub(super) popover_mode: bool,
    pub(super) live_width: Option<Pixels>,
}

#[derive(Clone)]
pub(super) struct SidebarResizeDrag;

impl Render for SidebarResizeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

pub(super) fn sidebar_resize_handle(
    id: &'static str,
    edge: HandleEdge,
    drag: Rc<RefCell<SidebarDragState>>,
) -> impl IntoElement {
    resize_handle(id, Axis::Horizontal).inside(edge).on_drag(
        SidebarResizeDrag,
        move |value, _, _, cx| {
            cx.stop_propagation();
            drag.borrow_mut().active = true;
            cx.new(|_| value.clone())
        },
    )
}

pub(super) struct WorkspaceTabGroupRenderer {
    pub(super) inner: Rc<dyn TabGroupRenderer>,
    pub(super) bottom_open: Rc<Cell<bool>>,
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
        if group.is_collapsed() && !self.bottom_open.get() {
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

pub(super) struct WorkspaceDockRenderer {
    pub(super) skin: Rc<DockSkin>,
    pub(super) bottom_open: Rc<Cell<bool>>,
    pub(super) rem_size: Rc<Cell<Pixels>>,
}

impl DockAreaRenderer for WorkspaceDockRenderer {
    fn closed_dock_extent(&self, placement: DockPlacement) -> Pixels {
        if placement == DockPlacement::Bottom {
            return if self.bottom_open.get() {
                rems(LOG_PANEL_HEADER_HEIGHT_REMS).to_pixels(self.rem_size.get())
            } else {
                px(0.)
            };
        }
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
            bottom_open: self.bottom_open.clone(),
        })
    }
}
