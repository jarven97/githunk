use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_activity_bar(
    items: Vec<ActivityBarItem>,
    panel_visible: bool,
    nav_on_right: bool,
    drag_indicator: Option<(String, ActivityBarDropEdge)>,
    on_select: DockActivityBarSelectCallback,
    on_hover_bar: DockSidebarHoverCallback,
    on_hover_item: DockActivityBarItemHoverCallback,
    on_drag_hover: DockActivityBarHoverCallback,
    on_reorder: DockActivityBarReorderCallback,
    cx: &App,
) -> AnyElement {
    use gpui_kit::component::Icon;
    use gpui_kit::component::Selectable as _;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::prelude::FluentBuilder as _;
    use gpui_kit::{DragMoveEvent, ElementId, SharedString};

    let colors = cx.theme().colors;
    let mut bar = div()
        .id("workspace-activity-bar")
        .debug_selector(|| "workspace-activity-bar".into())
        .flex_none()
        .w(rems(2.5))
        .h_full()
        .bg(colors.sidebar)
        .when(!nav_on_right, |el| el.border_r_1())
        .when(nav_on_right, |el| el.border_l_1())
        .border_color(colors.sidebar_border)
        .flex()
        .flex_col()
        .items_center()
        .py_1()
        .gap_1()
        .hover_listener_mode(gpui_kit::HoverListenerMode::InputModalityIndependent)
        .on_hover(move |hovered, window, cx| {
            on_hover_bar(*hovered, window, cx);
        });

    for item in items {
        let item_id = item.id.clone();
        let item_id_for_selector = item.id.clone();
        let item_id_for_drag = item.id.clone();
        let item_id_for_move = item.id.clone();
        let item_id_for_drop = item.id.clone();
        let drag_label = item.tooltip.clone();
        let target = item.target;
        let hover_target = target.clone();
        let is_active = panel_visible && item.active;
        let on_select = on_select.clone();
        let on_hover_item = on_hover_item.clone();
        let on_drag_hover_move = on_drag_hover.clone();
        let on_reorder_drop = on_reorder.clone();
        let indicator_edge = drag_indicator
            .as_ref()
            .filter(|(id, _)| id == &item_id)
            .map(|(_, edge)| *edge);
        let current_indicator = drag_indicator.clone();
        let drop_edge_for_drop = indicator_edge.unwrap_or(ActivityBarDropEdge::Before);
        let slot_id = ElementId::Name(SharedString::from(format!("activity-slot:{item_id}")));
        let btn_id = ElementId::Name(SharedString::from(item_id));

        bar = bar.child(
            div()
                .id(slot_id)
                .relative()
                .w_full()
                .h_9()
                .flex()
                .items_center()
                .justify_center()
                .hover_listener_mode(gpui_kit::HoverListenerMode::InputModalityIndependent)
                .on_hover(move |hovered, window, cx| {
                    on_hover_item(hover_target.clone(), *hovered, window, cx);
                })
                .on_drag(
                    DraggedActivityBarItem {
                        id: item_id_for_drag,
                        label: drag_label.clone(),
                    },
                    move |drag, _, _, cx| cx.new(|_| DraggedActivityBarLabel(drag.label.clone())),
                )
                .on_drag_move::<DraggedActivityBarItem>(
                    move |event: &DragMoveEvent<DraggedActivityBarItem>, _, cx| {
                        let pos = event.event.position;
                        let hit = pos.x >= event.bounds.left() - px(4.0)
                            && pos.x <= event.bounds.right() + px(4.0)
                            && pos.y >= event.bounds.top() - px(2.0)
                            && pos.y <= event.bounds.bottom() + px(2.0);
                        if !hit {
                            if current_indicator
                                .as_ref()
                                .is_some_and(|(id, _)| id == &item_id_for_move)
                            {
                                on_drag_hover_move(None, cx);
                            }
                            return;
                        }
                        let dragged_id = &event.drag(cx).id;
                        let next = if dragged_id == &item_id_for_move {
                            None
                        } else {
                            let edge = if pos.y < event.bounds.center().y {
                                ActivityBarDropEdge::Before
                            } else {
                                ActivityBarDropEdge::After
                            };
                            Some((item_id_for_move.clone(), edge))
                        };
                        if current_indicator != next {
                            on_drag_hover_move(next, cx);
                        }
                    },
                )
                .on_drop::<DraggedActivityBarItem>(move |dragged, _, cx| {
                    on_reorder_drop(
                        dragged.id.clone(),
                        item_id_for_drop.clone(),
                        drop_edge_for_drop,
                        cx,
                    );
                })
                .when_some(indicator_edge, |slot, edge| {
                    let bar = div()
                        .absolute()
                        .left_1()
                        .right_1()
                        .h(px(2.0))
                        .rounded_full()
                        .bg(colors.primary);
                    let bar = match edge {
                        ActivityBarDropEdge::Before => bar.top_0(),
                        ActivityBarDropEdge::After => bar.bottom_0(),
                    };
                    slot.child(bar)
                })
                .child(
                    Button::new(btn_id)
                        .debug_selector(move || item_id_for_selector.clone())
                        .icon(Icon::new(item.icon).size_4())
                        .when(is_active, |btn| btn.secondary().selected(true))
                        .when(!is_active, |btn| btn.ghost())
                        .aria_selected(is_active)
                        .tooltip(item.tooltip.clone())
                        .accessibility_label(item.tooltip)
                        .text_color(if is_active {
                            colors.foreground
                        } else {
                            colors.muted_foreground
                        })
                        .on_click(move |_, window, cx| on_select(target.clone(), window, cx)),
                ),
        );
    }

    bar.into_any_element()
}
