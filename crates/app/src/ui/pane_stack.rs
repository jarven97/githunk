use std::collections::HashMap;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ElementId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    SharedString, div, px,
};

pub(crate) const PANE_HEADER_HEIGHT: f32 = 36.0;
// Match gpui-component's `resize_handle` hit band (4px padding on each side + 1px hairline).
const HANDLE_PADDING: f32 = 4.0;
const HANDLE_LINE_SIZE: f32 = 1.0;

pub(crate) struct AccordionPane {
    pub(crate) id: &'static str,
    pub(crate) header: AnyElement,
    pub(crate) body: Option<AnyElement>,
    pub(crate) expanded: bool,
    pub(crate) min_height: f32,
}

#[derive(Clone, Debug)]
struct PaneDragState {
    upper_id: &'static str,
    lower_id: &'static str,
    start_y: f32,
    upper_start_h: f32,
    lower_start_h: f32,
    upper_min_h: f32,
    lower_min_h: f32,
}

#[derive(Default)]
pub(crate) struct AccordionPaneStackState {
    pub(crate) heights: HashMap<&'static str, f32>,
    pub(crate) container_height: f32,
    drag: Option<PaneDragState>,
}

impl AccordionPaneStackState {
    fn compute_expanded_heights(&self, panes: &[AccordionPane]) -> HashMap<&'static str, f32> {
        let mut result = HashMap::new();
        let expanded: Vec<&AccordionPane> = panes.iter().filter(|p| p.expanded).collect();
        if expanded.len() <= 1 || self.container_height <= 0.0 {
            return result;
        }
        let collapsed_count = panes.len() - expanded.len();
        let min_sum: f32 = expanded.iter().map(|p| p.min_height).sum();
        let available = (self.container_height - collapsed_count as f32 * PANE_HEADER_HEIGHT)
            .max(min_sum)
            .max(1.0);

        let default_share = available / expanded.len() as f32;
        let mut raw: Vec<(&'static str, f32, f32)> = expanded
            .iter()
            .map(|p| {
                let h = self
                    .heights
                    .get(p.id)
                    .copied()
                    .unwrap_or(default_share)
                    .max(p.min_height);
                (p.id, h, p.min_height)
            })
            .collect();

        // Normalize so total equals `available` while respecting `min_height`.
        for _ in 0..4 {
            let sum: f32 = raw.iter().map(|(_, h, _)| *h).sum();
            let diff = available - sum;
            if diff.abs() < 0.5 {
                break;
            }
            if diff > 0.0 {
                let weight_sum: f32 = raw.iter().map(|(_, h, _)| *h).sum();
                for (_, h, _) in &mut raw {
                    *h += diff * (*h / weight_sum.max(1.0));
                }
            } else {
                let reducible_sum: f32 = raw.iter().map(|(_, h, m)| (*h - *m).max(0.0)).sum();
                if reducible_sum <= 0.5 {
                    break;
                }
                let shrink = (-diff).min(reducible_sum);
                for (_, h, m) in &mut raw {
                    let slack = (*h - *m).max(0.0);
                    *h -= shrink * (slack / reducible_sum);
                }
            }
        }

        for (id, h, _) in raw {
            result.insert(id, h);
        }
        result
    }
}

pub(crate) fn render_accordion_pane_stack(
    id: &'static str,
    state: gpui_kit::Entity<AccordionPaneStackState>,
    panes: Vec<AccordionPane>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let pane_count = panes.len();
    let expanded_count = panes.iter().filter(|p| p.expanded).count();
    let computed_heights = state.read(cx).compute_expanded_heights(&panes);
    let active_drag_lower = state.read(cx).drag.as_ref().map(|d| d.lower_id);
    let min_heights: HashMap<&'static str, f32> =
        panes.iter().map(|p| (p.id, p.min_height)).collect();

    // Find the previous expanded pane for each expanded pane so we can place a
    // resize handle along the top seam of every expanded pane after the first.
    let mut prev_expanded_id: Option<&'static str> = None;

    let mut children: Vec<AnyElement> = Vec::with_capacity(pane_count + 1);
    for (pane_ix, pane) in panes.into_iter().enumerate() {
        let pane_id = pane.id;
        let is_expanded = pane.expanded;
        let is_first = pane_ix == 0;
        let is_last = pane_ix + 1 == pane_count;
        let sash = if is_expanded {
            let upper_opt = prev_expanded_id;
            prev_expanded_id = Some(pane_id);
            upper_opt.map(|upper_id| {
                let state_down = state.clone();
                let upper_h = computed_heights
                    .get(upper_id)
                    .copied()
                    .unwrap_or_else(|| min_heights.get(upper_id).copied().unwrap_or(140.0));
                let lower_h = computed_heights
                    .get(pane_id)
                    .copied()
                    .unwrap_or(pane.min_height);
                let upper_min = min_heights.get(upper_id).copied().unwrap_or(120.0);
                let lower_min = pane.min_height;
                let is_active = active_drag_lower == Some(pane_id);
                let handle_group: SharedString =
                    format!("{id}-handle-{upper_id}-{pane_id}").into();

                div()
                    .id(ElementId::Name(
                        format!("{id}-sash-{upper_id}-{pane_id}").into(),
                    ))
                    .group(handle_group.clone())
                    .absolute()
                    .top(px(-HANDLE_PADDING))
                    .left_0()
                    .right_0()
                    .h(px(HANDLE_LINE_SIZE + HANDLE_PADDING * 2.0))
                    .py(px(HANDLE_PADDING))
                    .cursor_row_resize()
                    .child(
                        div()
                            .w_full()
                            .h(px(HANDLE_LINE_SIZE))
                            .bg(if is_active {
                                colors.drag_border
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .group_hover(handle_group, |s| s.bg(colors.drag_border)),
                    )
                    .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        let start_y = f32::from(event.position.y);
                        state_down.update(cx, |st, cx| {
                            st.heights.insert(upper_id, upper_h);
                            st.heights.insert(pane_id, lower_h);
                            st.drag = Some(PaneDragState {
                                upper_id,
                                lower_id: pane_id,
                                start_y,
                                upper_start_h: upper_h,
                                lower_start_h: lower_h,
                                upper_min_h: upper_min,
                                lower_min_h: lower_min,
                            });
                            cx.notify();
                        });
                    })
                    .into_any_element()
            })
        } else {
            None
        };

        if !is_expanded {
            // Only draw a single top border between panes (not on the very top
            // pane, which already sits under the toolbar border), and only draw
            // a bottom border on the last collapsed pane when all panes are
            // collapsed so it separates cleanly from the empty spacer below.
            children.push(
                div()
                    .id(ElementId::Name(format!("{id}-pane-{pane_id}").into()))
                    .w_full()
                    .h(px(PANE_HEADER_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .when(!is_first, |d| {
                        d.border_t_1().border_color(colors.sidebar_border)
                    })
                    .when(is_last && expanded_count == 0, |d| {
                        d.border_b_1().border_color(colors.sidebar_border)
                    })
                    .child(pane.header)
                    .into_any_element(),
            );
        } else {
            let body = pane.body.unwrap_or_else(|| div().into_any_element());
            let mut container = div()
                .id(ElementId::Name(format!("{id}-pane-{pane_id}").into()))
                .relative()
                .w_full()
                .min_h(px(pane.min_height))
                .flex()
                .flex_col()
                .overflow_hidden()
                .when(!is_first, |d| {
                    d.border_t_1().border_color(colors.sidebar_border)
                })
                .child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(colors.sidebar_border)
                        .child(pane.header),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(body),
                )
                .children(sash);

            if expanded_count == 1 {
                container = container.flex_1();
            } else if let Some(&h) = computed_heights.get(pane_id) {
                container = container.h(px(h)).flex_shrink_0();
            } else {
                container = container.flex_1();
            }
            children.push(container.into_any_element());
        }
    }

    if expanded_count == 0 {
        children.push(div().flex_1().min_h_0().into_any_element());
    }

    let state_prepaint = state.clone();
    let state_move = state.clone();
    let state_up = state.clone();
    let state_up_out = state.clone();
    let is_dragging = state.read(cx).drag.is_some();

    div()
        .id(id)
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .when(is_dragging, |d| d.cursor_row_resize())
        .on_prepaint(move |bounds, _, cx| {
            let h = f32::from(bounds.size.height);
            if (state_prepaint.read(cx).container_height - h).abs() >= 1.0 {
                let state_update = state_prepaint.clone();
                cx.defer(move |cx| {
                    state_update.update(cx, |st, cx| {
                        if (st.container_height - h).abs() >= 1.0 {
                            st.container_height = h;
                            cx.notify();
                        }
                    });
                });
            }
        })
        .on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
            if state_move.read(cx).drag.is_none() {
                return;
            }
            let current_y = f32::from(event.position.y);
            state_move.update(cx, |st, cx| {
                if let Some(drag) = st.drag.as_ref() {
                    let delta = current_y - drag.start_y;
                    let max_grow_upper = (drag.lower_start_h - drag.lower_min_h).max(0.0);
                    let max_shrink_upper = (drag.upper_start_h - drag.upper_min_h).max(0.0);
                    let clamped = delta.clamp(-max_shrink_upper, max_grow_upper);
                    st.heights
                        .insert(drag.upper_id, drag.upper_start_h + clamped);
                    st.heights
                        .insert(drag.lower_id, drag.lower_start_h - clamped);
                    cx.notify();
                }
            });
        })
        .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, _, cx| {
            if state_up.read(cx).drag.is_some() {
                state_up.update(cx, |st, cx| {
                    st.drag = None;
                    cx.notify();
                });
            }
        })
        .on_mouse_up_out(MouseButton::Left, move |_: &MouseUpEvent, _, cx| {
            if state_up_out.read(cx).drag.is_some() {
                state_up_out.update(cx, |st, cx| {
                    st.drag = None;
                    cx.notify();
                });
            }
        })
        .children(children)
        .into_any_element()
}
