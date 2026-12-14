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
    Stateful, StatefulInteractiveElement as _, Style, Styled as _, Subscription, Window,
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
pub(crate) const LOG_PANEL_HEADER_HEIGHT_REMS: f32 = 33. / 16.;

#[derive(Clone, Copy, Debug)]
pub(crate) struct WorkspaceDockInitialLayout {
    pub(crate) left_width: Pixels,
    pub(crate) right_width: Pixels,
    pub(crate) right_collapsed: bool,
    pub(crate) bottom_height: Pixels,
    pub(crate) bottom_open: bool,
    pub(crate) bottom_minimized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DockLayoutSnapshot {
    pub(crate) right_width: Option<Pixels>,
    pub(crate) right_collapsed: bool,
    pub(crate) bottom_height: Option<Pixels>,
    pub(crate) bottom_open: bool,
}

pub(crate) type DockPanelRenderFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;
pub(crate) type DockBottomToggleCallback = Rc<dyn Fn(bool, &mut App)>;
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

pub(crate) type DockSidebarPanelCallback =
    Rc<dyn Fn(crate::settings::SidebarPanel, &mut Window, &mut App)>;
pub(crate) type DockSidebarHoverCallback = Rc<dyn Fn(bool, &mut App)>;

pub(crate) struct WorkspaceDockRenderProps {
    pub(crate) sidebar_collapsed: bool,
    pub(crate) sidebar_expanded_width: Pixels,
    pub(crate) sidebar_panel: crate::settings::SidebarPanel,
    pub(crate) activity_tooltips: [String; 6],
    pub(crate) log_panel_open: bool,
    pub(crate) log_panel_minimized: bool,
    pub(crate) inspector_collapsed: bool,
    pub(crate) on_notify: DockNotifyCallback,
    pub(crate) on_commit_sidebar_width: DockSidebarWidthCallback,
    pub(crate) on_select_sidebar_panel: DockSidebarPanelCallback,
    pub(crate) on_sidebar_hover: DockSidebarHoverCallback,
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
    inspector_panel: Entity<WorkspaceInspectorPanel>,
    log_panel: Entity<WorkspaceLogPanel>,
    sidebar_view: Entity<ui::sidebar::SidebarView>,
    drag: Rc<RefCell<SidebarDragState>>,
    bottom_open: Rc<Cell<bool>>,
    inspector_visible: Rc<Cell<bool>>,
    log_panel_visible: Rc<Cell<bool>>,
    rem_size: Rc<Cell<Pixels>>,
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
        let inspector_visible = Rc::new(Cell::new(!initial.right_collapsed));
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
            WorkspaceCenterPanel::new(&host, callbacks.render_center, bottom_open.clone(), cx)
        });
        let inspector_panel = cx.new(|cx| {
            WorkspaceInspectorPanel::new(
                &host,
                callbacks.render_inspector,
                inspector_visible.clone(),
                cx,
            )
        });
        let log_panel = cx.new(|cx| {
            WorkspaceLogPanel::new(
                &host,
                callbacks.render_log_panel,
                log_panel_visible.clone(),
                cx,
            )
        });

        let initial_rem_size = window.rem_size();
        let clamped_right = initial.right_width.clamp(
            rems(INSPECTOR_MIN_WIDTH).to_pixels(initial_rem_size),
            rems(INSPECTOR_MAX_WIDTH).to_pixels(initial_rem_size),
        );
        let bottom_height = initial.bottom_height.max(PANEL_MIN_SIZE);
        let inspector_panel_handle = panel_handle(inspector_panel.clone());
        let log_panel_handle = panel_handle(log_panel.clone());
        area.update(cx, |area, cx| {
            area.set_locked(true, window, cx);
            area.set_center(
                DockLayout::tabs().panel_view(panel_handle(center_panel), cx),
                window,
                cx,
            );

            area.set_dock(
                DockPlacement::Right,
                DockLayout::tabs().panel_view(inspector_panel_handle, cx),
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
        let toggle_sub = cx.subscribe_in(
            &area,
            window,
            move |_, _, event: &DockToggleEvent, _, cx| {
                let is_open = event.is_open();
                match event.placement() {
                    DockPlacement::Bottom => {
                        let was_visible = log_visible_toggle.replace(is_open);
                        if !was_visible && is_open {
                            let _ = log_toggle_entity.update(cx, |_, cx| cx.notify());
                        }
                        let on_bottom_toggled = on_bottom_toggled.clone();
                        cx.defer(move |cx| {
                            on_bottom_toggled(is_open, cx);
                        });
                    }
                    DockPlacement::Right => {
                        let was_visible = inspector_visible_toggle.replace(is_open);
                        if !was_visible && is_open {
                            let _ = inspector_toggle_entity.update(cx, |_, cx| cx.notify());
                        }
                    }
                    _ => {}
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
            inspector_panel,
            log_panel,
            sidebar_view,
            drag,
            bottom_open,
            inspector_visible,
            log_panel_visible,
            rem_size,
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

    pub(crate) fn set_bottom_state(
        &self,
        open: bool,
        minimized: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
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

    pub(crate) fn set_inspector_collapsed(
        &self,
        collapsed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let visible = !collapsed;
        let was_visible = self.inspector_visible.replace(visible);
        self.area.update(cx, |area, cx| {
            if area.is_dock_open(DockPlacement::Right) == collapsed {
                area.toggle_dock(DockPlacement::Right, window, cx);
            }
        });
        if !was_visible && visible {
            self.inspector_panel.update(cx, |_, cx| cx.notify());
        }
    }

    pub(crate) fn set_sidebar_width(
        &self,
        _collapsed: bool,
        _expanded_width: Pixels,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    pub(crate) fn scale_dock_sizes(&self, ratio: f32, window: &mut Window, cx: &mut App) {
        self.rem_size.set(window.rem_size());
        if !ratio.is_finite() || ratio <= 0.0 || (ratio - 1.0).abs() < 0.001 {
            return;
        }
        self.area.update(cx, |area, cx| {
            if let Some(right) = area.dock_size(DockPlacement::Right) {
                area.set_dock_size(DockPlacement::Right, right * ratio, window, cx);
            }
            if let Some(bottom) = area.dock_size(DockPlacement::Bottom) {
                let next = (bottom * ratio).max(PANEL_MIN_SIZE);
                area.set_dock_size(DockPlacement::Bottom, next, window, cx);
            }
        });
        clamp_dock_sizes(&self.area, window, cx);
    }

    pub(crate) fn render(
        &self,
        props: WorkspaceDockRenderProps,
        render_collapsed_sidebar: impl FnOnce(&mut Window, &mut App) -> AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let rem_size = window.rem_size();
        self.rem_size.set(rem_size);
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
        self.set_bottom_state(props.log_panel_open, props.log_panel_minimized, window, cx);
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
        let activity_bar = render_activity_bar(
            props.sidebar_panel,
            sidebar_rail,
            props.activity_tooltips,
            props.on_select_sidebar_panel,
            cx,
        );
        let sidebar_slot = if sidebar_rail {
            div()
                .id("workspace-sidebar-rail-slot")
                .relative()
                .flex_none()
                .h_full()
                .w_0()
                .on_prepaint(move |bounds, _, _| {
                    drag_prepaint.borrow_mut().origin_x = bounds.left();
                })
                .debug_selector(|| "workspace-sidebar".into())
                .child(sidebar_resize_handle(
                    "workspace-sidebar-rail-handle",
                    drag_handle,
                ))
        } else {
            let panel_content: AnyElement = match props.sidebar_panel {
                crate::settings::SidebarPanel::FileTree => render_collapsed_sidebar(window, cx),
                _ => self
                    .sidebar_view
                    .clone()
                    .cached(gpui_kit::StyleRefinement::default().size_full())
                    .into_any_element(),
            };
            let on_sidebar_hover = props.on_sidebar_hover;
            div()
                .id("workspace-sidebar-slot")
                .relative()
                .flex_none()
                .h_full()
                .w(sidebar_width)
                .overflow_hidden()
                .on_hover(move |hovered, _, cx| {
                    on_sidebar_hover(*hovered, cx);
                })
                .on_prepaint(move |bounds, _, _| {
                    drag_prepaint.borrow_mut().origin_x = bounds.left();
                })
                .child(panel_content)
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
            .child(activity_bar)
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

fn activity_bar_icon(panel: crate::settings::SidebarPanel) -> gpui_kit::assets::IconName {
    use crate::settings::SidebarPanel;
    use gpui_kit::assets::IconName as AssetIconName;
    match panel {
        SidebarPanel::Local => AssetIconName::GitBranch,
        SidebarPanel::Stashes => AssetIconName::ArchiveRestore,
        SidebarPanel::Tags => AssetIconName::Tag,
        SidebarPanel::Worktrees => AssetIconName::FolderGit2,
        SidebarPanel::Submodules => AssetIconName::Boxes,
        SidebarPanel::FileTree => AssetIconName::FolderTree,
    }
}

fn render_activity_bar(
    active_panel: crate::settings::SidebarPanel,
    collapsed: bool,
    tooltips: [String; 6],
    on_select: DockSidebarPanelCallback,
    cx: &App,
) -> AnyElement {
    use gpui_kit::component::Icon;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::prelude::FluentBuilder as _;

    let colors = cx.theme().colors;
    let mut bar = div()
        .id("workspace-activity-bar")
        .debug_selector(|| "workspace-activity-bar".into())
        .flex_none()
        .w(rems(2.5))
        .h_full()
        .bg(colors.sidebar)
        .border_r_1()
        .border_color(colors.sidebar_border)
        .flex()
        .flex_col()
        .items_center()
        .py_1()
        .gap_1();

    for (panel, tooltip) in crate::settings::SidebarPanel::ALL.into_iter().zip(tooltips) {
        let id = panel.activity_bar_id();
        let icon = activity_bar_icon(panel);
        let is_active = !collapsed && active_panel == panel;
        let on_select = on_select.clone();
        bar = bar.child(
            div()
                .relative()
                .w_full()
                .h_9()
                .flex()
                .items_center()
                .justify_center()
                .when(is_active, |slot| {
                    slot.child(
                        div()
                            .absolute()
                            .left_0()
                            .top_1p5()
                            .bottom_1p5()
                            .w(px(2.0))
                            .bg(colors.primary),
                    )
                })
                .child(
                    Button::new(id)
                        .debug_selector(move || id.into())
                        .icon(Icon::new(icon).size_4())
                        .ghost()
                        .tooltip(tooltip.clone())
                        .accessibility_label(tooltip)
                        .text_color(if is_active {
                            colors.foreground
                        } else {
                            colors.muted_foreground
                        })
                        .on_click(move |_, window, cx| on_select(panel, window, cx)),
                ),
        );
    }

    bar.into_any_element()
}
