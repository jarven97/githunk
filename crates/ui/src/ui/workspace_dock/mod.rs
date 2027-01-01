mod activity_bar;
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
    IntoElement, LayoutId, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels,
    Render, Stateful, StatefulInteractiveElement as _, Style, Styled as _, Subscription, Window,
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

use crate::settings::SidebarPlacement;
use crate::ui;

pub const INSPECTOR_DEFAULT_WIDTH: f32 = 19.;
pub const INSPECTOR_MIN_WIDTH: f32 = 17.;
pub const INSPECTOR_MAX_WIDTH: f32 = 28.;
pub const LOG_PANEL_DEFAULT_HEIGHT: f32 = 13.;
pub const LOG_PANEL_HEADER_HEIGHT_REMS: f32 = 33. / 16.;

#[derive(Clone, Copy, Debug)]
pub struct WorkspaceDockInitialLayout {
    pub left_width: Pixels,
    pub right_width: Pixels,
    pub right_collapsed: bool,
    pub bottom_height: Pixels,
    pub bottom_open: bool,
    pub bottom_minimized: bool,
    pub sidebar_placement: SidebarPlacement,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockLayoutSnapshot {
    pub right_width: Option<Pixels>,
    pub right_collapsed: bool,
    pub bottom_height: Option<Pixels>,
    pub bottom_open: bool,
}

pub type DockPanelRenderFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;
pub type DockBottomToggleCallback = Rc<dyn Fn(bool, &mut App)>;
pub type DockLayoutChangedCallback = Rc<dyn Fn(DockLayoutSnapshot, &mut App)>;
pub type DockNotifyCallback = Rc<dyn Fn(&mut App)>;
pub type DockSidebarWidthCallback = Rc<dyn Fn(Option<Pixels>, &mut Window, &mut App)>;
pub type DockWindowActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct WorkspaceDockCallbacks {
    pub render_center: DockPanelRenderFn,
    pub render_inspector: DockPanelRenderFn,
    pub render_log_panel: DockPanelRenderFn,
    pub on_bottom_toggled: DockBottomToggleCallback,
    pub on_layout_changed: DockLayoutChangedCallback,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActivityBarTarget {
    Builtin(crate::settings::SidebarPanel),
    PluginView(String),
}

#[derive(Clone, Debug)]
pub struct ActivityBarItem {
    pub id: String,
    pub icon: gpui_kit::assets::IconName,
    pub tooltip: String,
    pub target: ActivityBarTarget,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityBarDropEdge {
    Before,
    After,
}

#[derive(Clone, Debug)]
struct DraggedActivityBarItem {
    id: String,
    label: String,
}

struct DraggedActivityBarLabel(String);

impl Render for DraggedActivityBarLabel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        div()
            .px_2p5()
            .py_1()
            .rounded_sm()
            .bg(colors.popover)
            .border_1()
            .border_color(colors.border)
            .text_xs()
            .text_color(colors.popover_foreground)
            .child(self.0.clone())
    }
}

pub type DockActivityBarSelectCallback = Rc<dyn Fn(ActivityBarTarget, &mut Window, &mut App)>;
pub type DockActivityBarHoverCallback = Rc<dyn Fn(Option<(String, ActivityBarDropEdge)>, &mut App)>;
pub type DockActivityBarReorderCallback = Rc<dyn Fn(String, String, ActivityBarDropEdge, &mut App)>;
pub type DockSidebarHoverCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type DockActivityBarItemHoverCallback =
    Rc<dyn Fn(ActivityBarTarget, bool, &mut Window, &mut App)>;

pub struct WorkspaceDockRenderProps {
    pub sidebar_collapsed: bool,
    pub sidebar_expanded_width: Pixels,
    pub sidebar_panel: crate::settings::SidebarPanel,
    pub sidebar_placement: SidebarPlacement,
    pub nav_popover_open: bool,
    pub nav_popover_focus_handle: FocusHandle,
    pub embedded_tabs_panel: Option<AnyElement>,
    pub activity_items: Vec<ActivityBarItem>,
    pub activity_drag_indicator: Option<(String, ActivityBarDropEdge)>,
    pub active_plugin_sidebar: Option<AnyElement>,
    pub log_panel_open: bool,
    pub log_panel_minimized: bool,
    pub inspector_collapsed: bool,
    pub on_notify: DockNotifyCallback,
    pub on_commit_sidebar_width: DockSidebarWidthCallback,
    pub on_select_activity_item: DockActivityBarSelectCallback,
    pub on_dismiss_popover_sidebar: DockWindowActionCallback,
    pub on_activity_bar_hover: DockSidebarHoverCallback,
    pub on_activity_item_hover: DockActivityBarItemHoverCallback,
    pub on_activity_drag_hover: DockActivityBarHoverCallback,
    pub on_reorder_activity_items: DockActivityBarReorderCallback,
    pub on_sidebar_hover: DockSidebarHoverCallback,
}

use activity_bar::render_activity_bar;
use panels::*;
use renderers::*;

fn inspector_placement_for(sidebar_placement: SidebarPlacement) -> DockPlacement {
    if sidebar_placement.is_swapped() {
        DockPlacement::Left
    } else {
        DockPlacement::Right
    }
}

fn clamp_dock_sizes(
    area: &Entity<DockArea>,
    inspector_placement: DockPlacement,
    window: &mut Window,
    cx: &mut App,
) {
    let rem_size = window.rem_size();
    let min_w = rems(INSPECTOR_MIN_WIDTH).to_pixels(rem_size);
    let max_w = rems(INSPECTOR_MAX_WIDTH).to_pixels(rem_size);

    area.update(cx, |area, cx| {
        if let Some(size) = area.dock_size(inspector_placement) {
            let clamped = size.clamp(min_w, max_w);
            if (size - clamped).abs() >= px(0.5) {
                area.set_dock_size(inspector_placement, clamped, window, cx);
            }
        }
    });
}

fn read_layout_snapshot(area: &DockArea, inspector_placement: DockPlacement) -> DockLayoutSnapshot {
    DockLayoutSnapshot {
        right_width: area.dock_size(inspector_placement),
        right_collapsed: !area.is_dock_open(inspector_placement),
        bottom_height: area.dock_size(DockPlacement::Bottom),
        bottom_open: area.is_dock_open(DockPlacement::Bottom),
    }
}

pub(crate) fn popover_close_button(on_close: DockWindowActionCallback) -> impl IntoElement {
    use gpui_kit::assets::IconName as AssetIconName;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::{FocusableExt as _, Icon, Sizable as _};

    let label = crate::t!("layout.close_popover").to_string();
    Button::new("nav-sidebar-popover-close")
        .debug_selector(|| "nav-sidebar-popover-close".into())
        .ghost()
        .small()
        .p_0()
        .focus_ring(false)
        .flex_none()
        .icon(Icon::new(AssetIconName::X).size_3p5())
        .tooltip(label.clone())
        .accessibility_label(label)
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_close(window, cx);
        })
}

#[derive(Clone)]
pub struct WorkspaceDock {
    area: Entity<DockArea>,
    center_panel: Entity<WorkspaceCenterPanel>,
    inspector_panel: Entity<WorkspaceInspectorPanel>,
    log_panel: Entity<WorkspaceLogPanel>,
    sidebar_view: Entity<ui::sidebar::SidebarView>,
    drag: Rc<RefCell<SidebarDragState>>,
    dock_active: Rc<Cell<bool>>,
    bottom_open: Rc<Cell<bool>>,
    inspector_visible: Rc<Cell<bool>>,
    inspector_placement: Rc<Cell<DockPlacement>>,
    swapping_placement: Rc<Cell<bool>>,
    log_panel_visible: Rc<Cell<bool>>,
    popover_exiting: Rc<Cell<bool>>,
    rem_size: Rc<Cell<Pixels>>,
    _subscriptions: Rc<Vec<Subscription>>,
}

impl WorkspaceDock {
    pub fn new<H: 'static>(
        sidebar_view: Entity<ui::sidebar::SidebarView>,
        initial: WorkspaceDockInitialLayout,
        callbacks: WorkspaceDockCallbacks,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> Self {
        let _ = initial.left_width;
        let host = cx.entity();
        let drag = Rc::new(RefCell::new(SidebarDragState::default()));
        let dock_active = Rc::new(Cell::new(true));
        let bottom_open = Rc::new(Cell::new(initial.bottom_open));
        let inspector_visible = Rc::new(Cell::new(!initial.right_collapsed));
        let initial_inspector_placement = inspector_placement_for(initial.sidebar_placement);
        let inspector_placement = Rc::new(Cell::new(initial_inspector_placement));
        let swapping_placement = Rc::new(Cell::new(false));
        let log_panel_visible =
            Rc::new(Cell::new(initial.bottom_open && !initial.bottom_minimized));
        let rem_size = Rc::new(Cell::new(window.rem_size()));
        let mut skin_slot = None;
        let renderer_bottom_open = bottom_open.clone();
        let renderer_rem_size = rem_size.clone();
        let area = cx.new(|cx| {
            let skin = DockSkin::new(cx);
            skin_slot = Some(skin.clone());
            DockArea::new("workspace-dock", None, window, cx).with_renderer(Rc::new(
                WorkspaceDockRenderer {
                    skin,
                    bottom_open: renderer_bottom_open,
                    rem_size: renderer_rem_size,
                },
            ))
        });
        let skin = skin_slot.expect("DockSkin created inside DockArea::new");
        skin.set_panel_style(PanelStyle::Auto, cx);
        skin.set_toggle_button_visible(false, cx);
        skin.set_close_button_visible(false, cx);
        skin.set_collapsed_tab_bar_visible(false, cx);
        skin.set_split_divider_line_visible(false, cx);

        let center_panel = cx.new(|cx| {
            WorkspaceCenterPanel::new(
                &host,
                callbacks.render_center,
                bottom_open.clone(),
                dock_active.clone(),
                cx,
            )
        });
        let inspector_panel = cx.new(|cx| {
            WorkspaceInspectorPanel::new(
                &host,
                callbacks.render_inspector,
                inspector_visible.clone(),
                dock_active.clone(),
                cx,
            )
        });
        let log_panel = cx.new(|cx| {
            WorkspaceLogPanel::new(
                &host,
                callbacks.render_log_panel,
                log_panel_visible.clone(),
                dock_active.clone(),
                cx,
            )
        });

        let initial_rem_size = window.rem_size();
        let clamped_right = initial.right_width.clamp(
            rems(INSPECTOR_MIN_WIDTH).to_pixels(initial_rem_size),
            rems(INSPECTOR_MAX_WIDTH).to_pixels(initial_rem_size),
        );
        let bottom_height = initial.bottom_height.max(PANEL_MIN_SIZE);
        let center_panel_handle = panel_handle(center_panel.clone());
        let inspector_panel_handle = panel_handle(inspector_panel.clone());
        let log_panel_handle = panel_handle(log_panel.clone());
        area.update(cx, |area, cx| {
            area.set_locked(true, window, cx);
            area.set_center(
                DockLayout::tabs().panel_view(center_panel_handle, cx),
                window,
                cx,
            );

            area.set_dock(
                initial_inspector_placement,
                DockLayout::tabs().panel_view(inspector_panel_handle, cx),
                window,
                cx,
            );
            area.set_dock_size(initial_inspector_placement, clamped_right, window, cx);
            area.set_dock_collapsible(initial_inspector_placement, true, window, cx);
            if area.is_dock_open(initial_inspector_placement) == initial.right_collapsed {
                area.toggle_dock(initial_inspector_placement, window, cx);
            }

            area.set_dock(
                DockPlacement::Bottom,
                DockLayout::tabs().panel_view(log_panel_handle, cx),
                window,
                cx,
            );
            area.set_dock_size(DockPlacement::Bottom, bottom_height, window, cx);
            area.set_dock_collapsible(DockPlacement::Bottom, true, window, cx);
            let initial_expanded = initial.bottom_open && !initial.bottom_minimized;
            if area.is_dock_open(DockPlacement::Bottom) != initial_expanded {
                area.toggle_dock(DockPlacement::Bottom, window, cx);
            }
        });

        let on_bottom_toggled = callbacks.on_bottom_toggled;
        let inspector_visible_toggle = inspector_visible.clone();
        let log_visible_toggle = log_panel_visible.clone();
        let inspector_toggle_entity = inspector_panel.downgrade();
        let log_toggle_entity = log_panel.downgrade();
        let toggle_placement = inspector_placement.clone();
        let toggle_swapping = swapping_placement.clone();
        let toggle_sub = cx.subscribe_in(
            &area,
            window,
            move |_, _, event: &DockToggleEvent, _, cx| {
                if toggle_swapping.get() {
                    return;
                }
                let is_open = event.is_open();
                let placement = event.placement();
                if placement == DockPlacement::Bottom {
                    let was_visible = log_visible_toggle.replace(is_open);
                    if !was_visible && is_open {
                        let _ = log_toggle_entity.update(cx, |_, cx| cx.notify());
                    }
                    let on_bottom_toggled = on_bottom_toggled.clone();
                    cx.defer(move |cx| {
                        on_bottom_toggled(is_open, cx);
                    });
                } else if placement == toggle_placement.get() {
                    let was_visible = inspector_visible_toggle.replace(is_open);
                    if !was_visible && is_open {
                        let _ = inspector_toggle_entity.update(cx, |_, cx| cx.notify());
                    }
                }
            },
        );
        let on_layout_changed = callbacks.on_layout_changed;
        let layout_placement = inspector_placement.clone();
        let layout_swapping = swapping_placement.clone();
        let layout_sub =
            cx.subscribe_in(&area, window, move |_, area, event: &DockEvent, _, cx| {
                if layout_swapping.get() {
                    return;
                }
                if matches!(event, DockEvent::LayoutChanged) {
                    let snapshot = read_layout_snapshot(area.read(cx), layout_placement.get());
                    let on_layout_changed = on_layout_changed.clone();
                    cx.defer(move |cx| {
                        on_layout_changed(snapshot, cx);
                    });
                }
            });
        let clamp_placement = inspector_placement.clone();
        let clamp_sub = cx.observe_in(&area, window, move |_, area, window, cx| {
            clamp_dock_sizes(&area, clamp_placement.get(), window, cx);
        });

        Self {
            area,
            center_panel,
            inspector_panel,
            log_panel,
            sidebar_view,
            drag,
            dock_active,
            bottom_open,
            inspector_visible,
            inspector_placement,
            swapping_placement,
            log_panel_visible,
            popover_exiting: Rc::new(Cell::new(false)),
            rem_size,
            _subscriptions: Rc::new(vec![toggle_sub, layout_sub, clamp_sub]),
        }
    }

    pub fn is_popover_rendered(&self) -> bool {
        self.popover_exiting.get()
    }

    pub fn is_sidebar_resizing(&self) -> bool {
        self.drag.borrow().active
    }

    pub fn set_dock_active(&self, active: bool, cx: &mut App) {
        let was_active = self.dock_active.replace(active);
        if !was_active && active {
            self.center_panel.update(cx, |_, cx| cx.notify());
            if self.inspector_visible.get() {
                self.inspector_panel.update(cx, |_, cx| cx.notify());
            }
            if self.log_panel_visible.get() {
                self.log_panel.update(cx, |_, cx| cx.notify());
            }
        }
    }

    pub fn inspector_placement(&self) -> DockPlacement {
        self.inspector_placement.get()
    }

    pub fn set_sidebar_placement(
        &self,
        placement: SidebarPlacement,
        window: &mut Window,
        cx: &mut App,
    ) {
        let next = inspector_placement_for(placement);
        let old = self.inspector_placement.get();
        if next == old {
            return;
        }
        self.swapping_placement.set(true);
        let inspector_handle = panel_handle(self.inspector_panel.clone());
        let rem_size = window.rem_size();
        let default_width = rems(INSPECTOR_DEFAULT_WIDTH).to_pixels(rem_size);
        let min_w = rems(INSPECTOR_MIN_WIDTH).to_pixels(rem_size);
        let max_w = rems(INSPECTOR_MAX_WIDTH).to_pixels(rem_size);
        self.inspector_placement.set(next);
        self.area.update(cx, |area, cx| {
            let saved_width = area
                .dock_size(old)
                .unwrap_or(default_width)
                .clamp(min_w, max_w);
            let was_open = area.is_dock_open(old);
            // Install at the destination before removing the source dock so the
            // retained inspector panel entity is moved rather than torn down.
            area.set_dock(
                next,
                DockLayout::tabs().panel_view(inspector_handle, cx),
                window,
                cx,
            );
            area.remove_dock(old, window, cx);
            area.set_dock_size(next, saved_width, window, cx);
            area.set_dock_collapsible(next, true, window, cx);
            if area.is_dock_open(next) != was_open {
                area.toggle_dock(next, window, cx);
            }
        });
        self.swapping_placement.set(false);
        clamp_dock_sizes(&self.area, next, window, cx);
        self.inspector_panel.update(cx, |_, cx| cx.notify());
        self.center_panel.update(cx, |_, cx| cx.notify());
    }

    pub fn dock_size(&self, placement: DockPlacement, cx: &App) -> Option<Pixels> {
        let effective = if placement == DockPlacement::Right {
            self.inspector_placement.get()
        } else {
            placement
        };
        self.area.read(cx).dock_size(effective)
    }

    pub fn set_bottom_height(&self, height: Pixels, window: &mut Window, cx: &mut App) {
        let clamped = height.max(PANEL_MIN_SIZE);
        self.area.update(cx, |area, cx| {
            area.set_dock_size(DockPlacement::Bottom, clamped, window, cx);
            cx.emit(DockEvent::LayoutChanged);
        });
    }

    pub fn set_bottom_height_for_test(&self, height: Pixels, window: &mut Window, cx: &mut App) {
        self.set_bottom_height(height, window, cx);
    }

    pub fn set_bottom_state(&self, open: bool, minimized: bool, window: &mut Window, cx: &mut App) {
        let prev_open = self.bottom_open.replace(open);
        let dock_expanded = open && !minimized;
        let was_visible = self.log_panel_visible.replace(dock_expanded);
        self.area.update(cx, |area, cx| {
            if area.is_dock_open(DockPlacement::Bottom) != dock_expanded {
                area.toggle_dock(DockPlacement::Bottom, window, cx);
            } else if prev_open != open {
                cx.notify();
            }
        });
        if !was_visible && dock_expanded {
            self.log_panel.update(cx, |_, cx| cx.notify());
        }
    }

    pub fn set_inspector_collapsed(&self, collapsed: bool, window: &mut Window, cx: &mut App) {
        let visible = !collapsed;
        let was_visible = self.inspector_visible.replace(visible);
        let placement = self.inspector_placement.get();
        self.area.update(cx, |area, cx| {
            if area.is_dock_open(placement) == collapsed {
                area.toggle_dock(placement, window, cx);
            }
        });
        if !was_visible && visible {
            self.inspector_panel.update(cx, |_, cx| cx.notify());
        }
    }

    pub fn set_sidebar_width(
        &self,
        _collapsed: bool,
        _expanded_width: Pixels,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    pub fn scale_dock_sizes(&self, ratio: f32, window: &mut Window, cx: &mut App) {
        self.rem_size.set(window.rem_size());
        if !ratio.is_finite() || ratio <= 0.0 || (ratio - 1.0).abs() < 0.001 {
            return;
        }
        let inspector = self.inspector_placement.get();
        self.area.update(cx, |area, cx| {
            if let Some(size) = area.dock_size(inspector) {
                area.set_dock_size(inspector, size * ratio, window, cx);
            }
            if let Some(bottom) = area.dock_size(DockPlacement::Bottom) {
                let next = (bottom * ratio).max(PANEL_MIN_SIZE);
                area.set_dock_size(DockPlacement::Bottom, next, window, cx);
            }
        });
        clamp_dock_sizes(&self.area, inspector, window, cx);
    }

    pub fn render(
        &self,
        props: WorkspaceDockRenderProps,
        render_collapsed_sidebar: impl FnOnce(&mut Window, &mut App) -> AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        use gpui_kit::component::{Icon, h_flex};
        use gpui_kit::prelude::FluentBuilder as _;

        let rem_size = window.rem_size();
        self.rem_size.set(rem_size);
        let nav_on_right = props.sidebar_placement.is_swapped();
        let popover_open = props.sidebar_collapsed && props.nav_popover_open;
        let rail_min = rems(crate::types::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size);
        let max_width = rems(crate::types::SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
        let threshold = rems(crate::types::SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
        let (drag_active, live_width) = {
            let mut drag = self.drag.borrow_mut();
            drag.nav_on_right = nav_on_right;
            drag.popover_mode = popover_open;
            (drag.active, drag.live_width)
        };
        let sidebar_rail = if drag_active && !popover_open {
            live_width.is_some_and(|width| width < threshold)
        } else {
            props.sidebar_collapsed
        };
        let panel_visible = !sidebar_rail || popover_open;
        self.set_sidebar_placement(props.sidebar_placement, window, cx);
        self.set_bottom_state(props.log_panel_open, props.log_panel_minimized, window, cx);
        self.set_inspector_collapsed(props.inspector_collapsed, window, cx);

        let sidebar_width = if drag_active {
            live_width
                .unwrap_or(if sidebar_rail && !popover_open {
                    rail_min
                } else {
                    props.sidebar_expanded_width
                })
                .clamp(if popover_open { threshold } else { rail_min }, max_width)
        } else if sidebar_rail && !popover_open {
            rail_min
        } else {
            props.sidebar_expanded_width.clamp(threshold, max_width)
        };
        let handle_edge = if nav_on_right {
            HandleEdge::Leading
        } else {
            HandleEdge::Trailing
        };
        let drag_prepaint = self.drag.clone();
        let drag_handle = self.drag.clone();
        let colors = cx.theme().colors;
        let has_plugin_sidebar = props.active_plugin_sidebar.is_some();
        let active_plugin_header = has_plugin_sidebar.then(|| {
            props
                .activity_items
                .iter()
                .find(|item| item.active)
                .map(|item| (item.icon, item.tooltip.clone()))
        });
        let activity_bar = render_activity_bar(
            props.activity_items,
            panel_visible,
            nav_on_right,
            props.activity_drag_indicator,
            props.on_select_activity_item,
            props.on_activity_bar_hover,
            props.on_activity_item_hover,
            props.on_activity_drag_hover,
            props.on_reorder_activity_items,
            cx,
        );

        let build_panel_content = |window: &mut Window, cx: &mut App| -> AnyElement {
            if let Some(plugin_sidebar) = props.active_plugin_sidebar {
                plugin_sidebar
            } else if let Some(tabs_panel) = props.embedded_tabs_panel {
                tabs_panel
            } else {
                match props.sidebar_panel {
                    crate::settings::SidebarPanel::FileTree => render_collapsed_sidebar(window, cx),
                    _ => self.sidebar_view.clone().into_any_element(),
                }
            }
        };

        let popover_motion = githunk_motion::sample_floating_panel(
            "workspace-nav-popover",
            popover_open,
            if nav_on_right {
                githunk_motion::SlideEdge::FromRight
            } else {
                githunk_motion::SlideEdge::FromLeft
            },
            window,
            cx,
        );
        self.popover_exiting
            .set(!popover_open && sidebar_rail && popover_motion.should_render());
        let base_popover_inset = rems(3.0).to_pixels(rem_size);

        let build_popover_card = |is_open: bool,
                                  card_width: Pixels,
                                  panel_content: AnyElement,
                                  drag_prepaint: Rc<RefCell<SidebarDragState>>,
                                  drag_handle: Rc<RefCell<SidebarDragState>>|
         -> AnyElement {
            let on_sidebar_hover = props.on_sidebar_hover.clone();
            let on_close_btn = props.on_dismiss_popover_sidebar.clone();
            let plugin_header = active_plugin_header.map(|header_meta| {
                let (plugin_icon, plugin_title) = header_meta
                    .map(|(icon, title)| (Some(icon), title))
                    .unwrap_or((None, String::new()));
                h_flex()
                    .h_9()
                    .flex_none()
                    .px_3()
                    .items_center()
                    .gap_1p5()
                    .bg(colors.sidebar)
                    .border_b_1()
                    .border_color(colors.sidebar_border)
                    .when_some(plugin_icon, |row, icon| {
                        row.child(
                            Icon::new(icon)
                                .size_3p5()
                                .flex_none()
                                .text_color(colors.muted_foreground),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(plugin_title),
                    )
                    .child(popover_close_button(on_close_btn))
            });
            let mut card = div()
                .id("workspace-sidebar-popover-card")
                .debug_selector(move || {
                    if is_open {
                        "workspace-sidebar".into()
                    } else {
                        "workspace-sidebar-popover-exiting".into()
                    }
                })
                .absolute()
                .top_2()
                .bottom_2()
                .when(!nav_on_right, |el| {
                    el.left(base_popover_inset + popover_motion.offset_x)
                })
                .when(nav_on_right, |el| {
                    el.right(base_popover_inset - popover_motion.offset_x)
                })
                .w(card_width)
                .opacity(popover_motion.opacity)
                .rounded_lg()
                .overflow_hidden()
                .bg(colors.sidebar)
                .text_color(colors.sidebar_foreground)
                .border_1()
                .border_color(colors.border)
                .shadow_lg()
                .flex()
                .flex_col()
                .when_some(plugin_header, |el, header| el.child(header))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_hidden()
                        .child(panel_content),
                );
            if is_open {
                card = card
                    .track_focus(&props.nav_popover_focus_handle)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .hover_listener_mode(gpui_kit::HoverListenerMode::InputModalityIndependent)
                    .on_hover(move |hovered, window, cx| {
                        on_sidebar_hover(*hovered, window, cx);
                    })
                    .on_prepaint(move |bounds, _, _| {
                        let mut state = drag_prepaint.borrow_mut();
                        state.origin_x = bounds.left();
                        state.origin_right_x = bounds.right();
                    })
                    .child(sidebar_resize_handle(
                        "resize-handle-left",
                        handle_edge,
                        drag_handle,
                    ));
            }
            card.into_any_element()
        };

        let (docked_sidebar_slot, popover_overlay): (Option<AnyElement>, Option<AnyElement>) =
            if popover_open {
                let on_dismiss = props.on_dismiss_popover_sidebar.clone();
                let backdrop = div()
                    .id("workspace-sidebar-popover-backdrop")
                    .debug_selector(|| "workspace-sidebar-popover-backdrop".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .when(!nav_on_right, |el| el.left(rems(2.5)).right_0())
                    .when(nav_on_right, |el| el.left_0().right(rems(2.5)))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        on_dismiss(window, cx);
                    });
                let panel_content = build_panel_content(window, cx);
                let card = build_popover_card(
                    true,
                    sidebar_width,
                    panel_content,
                    drag_prepaint,
                    drag_handle,
                );
                let overlay = div()
                    .absolute()
                    .inset_0()
                    .child(backdrop)
                    .child(card)
                    .into_any_element();
                (None, Some(overlay))
            } else if sidebar_rail {
                let exiting_overlay = popover_motion.should_render().then(|| {
                    let panel_content = build_panel_content(window, cx);
                    build_popover_card(
                        false,
                        props.sidebar_expanded_width.clamp(threshold, max_width),
                        panel_content,
                        drag_prepaint.clone(),
                        drag_handle.clone(),
                    )
                });
                let rail_slot = div()
                    .id("workspace-sidebar-rail-slot")
                    .relative()
                    .flex_none()
                    .h_full()
                    .w_0()
                    .on_prepaint(move |bounds, _, _| {
                        let mut state = drag_prepaint.borrow_mut();
                        state.origin_x = bounds.left();
                        state.origin_right_x = bounds.right();
                    })
                    .debug_selector(|| "workspace-sidebar".into())
                    .child(sidebar_resize_handle(
                        "workspace-sidebar-rail-handle",
                        handle_edge,
                        drag_handle,
                    ))
                    .into_any_element();
                (Some(rail_slot), exiting_overlay)
            } else {
                let panel_content = build_panel_content(window, cx);
                let on_sidebar_hover = props.on_sidebar_hover;
                let slot = div()
                    .id("workspace-sidebar-slot")
                    .debug_selector(|| "workspace-sidebar".into())
                    .relative()
                    .flex_none()
                    .h_full()
                    .w(sidebar_width)
                    .overflow_hidden()
                    .hover_listener_mode(gpui_kit::HoverListenerMode::InputModalityIndependent)
                    .on_hover(move |hovered, window, cx| {
                        on_sidebar_hover(*hovered, window, cx);
                    })
                    .on_prepaint(move |bounds, _, _| {
                        let mut state = drag_prepaint.borrow_mut();
                        state.origin_x = bounds.left();
                        state.origin_right_x = bounds.right();
                    })
                    .child(panel_content)
                    .child(sidebar_resize_handle(
                        "resize-handle-left",
                        handle_edge,
                        drag_handle,
                    ))
                    .into_any_element();
                (Some(slot), None)
            };

        let dock_area = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .child(self.area.clone());

        let mut shell = div()
            .id("workspace-dock-shell")
            .relative()
            .flex()
            .flex_1()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(colors.sidebar)
            .overflow_hidden();

        if nav_on_right {
            shell = shell
                .child(dock_area)
                .when_some(docked_sidebar_slot, |el, slot| el.child(slot))
                .child(activity_bar);
        } else {
            shell = shell
                .child(activity_bar)
                .when_some(docked_sidebar_slot, |el, slot| el.child(slot))
                .child(dock_area);
        }

        shell
            .when_some(popover_overlay, |el, overlay| el.child(overlay))
            .child(SidebarResizeTracker {
                on_notify: props.on_notify,
                on_commit_sidebar_width: props.on_commit_sidebar_width,
                drag: self.drag.clone(),
            })
            .into_any_element()
    }
}

pub fn builtin_activity_bar_icon(
    panel: crate::settings::SidebarPanel,
) -> gpui_kit::assets::IconName {
    use crate::settings::SidebarPanel;
    use gpui_kit::assets::IconName as AssetIconName;
    match panel {
        SidebarPanel::Local => AssetIconName::GitBranch,
        SidebarPanel::Stashes => AssetIconName::ArchiveRestore,
        SidebarPanel::Tags => AssetIconName::Tag,
        SidebarPanel::Worktrees => AssetIconName::FolderGit2,
        SidebarPanel::Submodules => AssetIconName::Boxes,
        SidebarPanel::FileTree => AssetIconName::FolderTree,
        SidebarPanel::Tabs => AssetIconName::PanelsTopLeft,
    }
}
