use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{ActiveTheme, Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ElementId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    SharedString, Window, div, px,
};

pub const PANE_HEADER_HEIGHT: f32 = 36.0;
// Match gpui-component's `resize_handle` hit band (4px padding on each side + 1px hairline).
const HANDLE_PADDING: f32 = 4.0;
const HANDLE_LINE_SIZE: f32 = 1.0;

pub struct AccordionPane {
    pub id: &'static str,
    pub header: AnyElement,
    pub body: Option<AnyElement>,
    pub expanded: bool,
    pub min_height: f32,
    pub max_height: Option<f32>,
}

/// Reusable collapsible section header shared by right inspector panes and left
/// sidebar collapsible groups.
#[allow(clippy::too_many_arguments)]
pub fn collapsible_section_header(
    id: impl Into<ElementId>,
    title: String,
    title_selector: Option<&'static str>,
    count: Option<usize>,
    collapsed: bool,
    on_toggle: Rc<dyn Fn(&mut App)>,
    trailing: Option<AnyElement>,
    colors: ThemeColor,
) -> AnyElement {
    let mut title_el = div()
        .flex_1()
        .min_w_0()
        .truncate()
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .child(title);
    if let Some(selector) = title_selector {
        title_el = title_el.debug_selector(move || selector.into());
    }
    div()
        .id(id)
        .h_9()
        .w_full()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .gap_1p5()
        .bg(colors.sidebar)
        .hover(|style| style.bg(colors.list_hover.opacity(0.45)))
        .on_click(move |_, _, cx| on_toggle(cx))
        .child(
            Icon::new(if collapsed {
                AssetIconName::ChevronRight
            } else {
                AssetIconName::ChevronDown
            })
            .size_3p5()
            .flex_shrink_0()
            .text_color(colors.muted_foreground),
        )
        .child(title_el)
        .when_some(count, |row, count| {
            row.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(count.to_string()),
            )
        })
        .when_some(trailing, |row, trailing| {
            row.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(trailing),
            )
        })
        .into_any_element()
}

#[derive(Clone, Debug)]
struct PaneDragState {
    upper_id: &'static str,
    lower_id: &'static str,
    start_y: f32,
    upper_start_h: f32,
    lower_start_h: f32,
    upper_min_h: f32,
    upper_max_h: f32,
    lower_min_h: f32,
    lower_max_h: f32,
}

#[derive(Default)]
pub struct AccordionPaneStackState {
    pub heights: HashMap<&'static str, f32>,
    pub container_height: f32,
    prev_anim_container_height: Cell<f32>,
    drag: Option<PaneDragState>,
}

impl AccordionPaneStackState {
    fn compute_expanded_heights(
        &self,
        panes: &[AccordionPane],
        zoom: f32,
    ) -> HashMap<&'static str, f32> {
        let mut result = HashMap::new();
        let expanded: Vec<&AccordionPane> = panes.iter().filter(|p| p.expanded).collect();
        if expanded.len() <= 1 || self.container_height <= 0.0 {
            return result;
        }
        let header_height = PANE_HEADER_HEIGHT * zoom;
        let collapsed_count = panes.len() - expanded.len();
        let min_sum: f32 = expanded.iter().map(|p| p.min_height * zoom).sum();
        let available = (self.container_height - collapsed_count as f32 * header_height)
            .max(min_sum)
            .max(1.0);

        let default_share = available / expanded.len() as f32;
        let mut raw: Vec<(&'static str, f32, f32, f32)> = expanded
            .iter()
            .map(|p| {
                let min_h = p.min_height * zoom;
                let scaled_max = p.max_height.map(|h| h * zoom);
                let max_h = scaled_max.unwrap_or(f32::INFINITY).max(min_h);
                let initial = self
                    .heights
                    .get(p.id)
                    .copied()
                    .unwrap_or_else(|| scaled_max.unwrap_or(default_share));
                let h = initial.clamp(min_h, max_h);
                (p.id, h, min_h, max_h)
            })
            .collect();

        // Normalize so total equals `available` while respecting `[min_height, max_height]`.
        for _ in 0..6 {
            let sum: f32 = raw.iter().map(|(_, h, _, _)| *h).sum();
            let diff = available - sum;
            if diff.abs() < 0.5 {
                break;
            }
            if diff > 0.0 {
                let growable_count = raw
                    .iter()
                    .filter(|(_, h, _, max_h)| *h < *max_h - 0.5)
                    .count();
                if growable_count == 0 {
                    break;
                }
                let weight_sum: f32 = raw
                    .iter()
                    .filter(|(_, h, _, max_h)| *h < *max_h - 0.5)
                    .map(|(_, h, _, _)| *h)
                    .sum();
                for (_, h, _, max_h) in &mut raw {
                    if *h < *max_h - 0.5 {
                        let share = diff * (*h / weight_sum.max(1.0));
                        *h = (*h + share).min(*max_h);
                    }
                }
            } else {
                let reducible_sum: f32 = raw.iter().map(|(_, h, m, _)| (*h - *m).max(0.0)).sum();
                if reducible_sum <= 0.5 {
                    break;
                }
                let shrink = (-diff).min(reducible_sum);
                for (_, h, m, _) in &mut raw {
                    let slack = (*h - *m).max(0.0);
                    *h -= shrink * (slack / reducible_sum);
                }
            }
        }

        for (id, h, _, _) in raw {
            result.insert(id, h);
        }
        result
    }
}

pub fn render_accordion_pane_stack(
    id: &'static str,
    state: gpui_kit::Entity<AccordionPaneStackState>,
    panes: Vec<AccordionPane>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let zoom = crate::types::current_ui_zoom(cx);
    let header_height = PANE_HEADER_HEIGHT * zoom;
    let pane_count = panes.len();
    let expanded_count = panes.iter().filter(|p| p.expanded).count();
    let (container_height, is_dragging, prev_anim_container_height, active_drag_lower) = {
        let st = state.read(cx);
        (
            st.container_height,
            st.drag.is_some(),
            st.prev_anim_container_height.get(),
            st.drag.as_ref().map(|d| d.lower_id),
        )
    };
    let computed_heights = state.read(cx).compute_expanded_heights(&panes, zoom);
    let min_heights: HashMap<&'static str, f32> =
        panes.iter().map(|p| (p.id, p.min_height * zoom)).collect();
    let max_heights: HashMap<&'static str, f32> = panes
        .iter()
        .map(|p| {
            let min_h = p.min_height * zoom;
            (
                p.id,
                p.max_height
                    .map(|h| h * zoom)
                    .unwrap_or(f32::INFINITY)
                    .max(min_h),
            )
        })
        .collect();
    let single_capped = expanded_count == 1
        && panes
            .iter()
            .find(|p| p.expanded)
            .is_some_and(|p| p.max_height.is_some());

    let container_measured = container_height > 0.0;
    let container_resized = (container_height - prev_anim_container_height).abs() >= 1.0;
    if container_measured {
        state
            .read(cx)
            .prev_anim_container_height
            .set(container_height);
    }
    let immediate = is_dragging || !container_measured || container_resized;

    let target_heights: Vec<f32> = panes
        .iter()
        .map(|p| {
            if !p.expanded {
                return header_height;
            }
            let min_h = p.min_height * zoom;
            let max_h = p.max_height.map(|h| h * zoom);
            if expanded_count == 1 {
                if let Some(max_h) = max_h {
                    max_h
                } else {
                    (container_height - pane_count.saturating_sub(1) as f32 * header_height)
                        .max(min_h)
                }
            } else {
                computed_heights
                    .get(p.id)
                    .copied()
                    .unwrap_or_else(|| max_h.unwrap_or(min_h))
            }
        })
        .collect();

    let anim_heights: Vec<f32> = panes
        .iter()
        .zip(&target_heights)
        .map(|(pane, &target_h)| {
            if container_measured {
                githunk_motion::sample_pane_height(
                    SharedString::from(format!("{id}-h-{}", pane.id)),
                    target_h,
                    immediate,
                    window,
                    cx,
                )
                .max(header_height)
            } else {
                target_h
            }
        })
        .collect();

    let any_animating = container_measured
        && target_heights
            .iter()
            .zip(&anim_heights)
            .any(|(target, anim)| (target - anim).abs() > 0.5);

    // Find the previous expanded pane for each expanded pane so we can place a
    // resize handle along the top seam of every expanded pane after the first.
    let mut prev_expanded_id: Option<&'static str> = None;

    let mut children: Vec<AnyElement> = Vec::with_capacity(pane_count + 1);
    for (pane_ix, (pane, anim_h)) in panes.into_iter().zip(anim_heights).enumerate() {
        let pane_id = pane.id;
        let pane_min_h = pane.min_height * zoom;
        let pane_max_h = pane.max_height.map(|h| h * zoom);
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
                    .unwrap_or_else(|| min_heights.get(upper_id).copied().unwrap_or(140.0 * zoom));
                let lower_h = computed_heights.get(pane_id).copied().unwrap_or(pane_min_h);
                let upper_min = min_heights.get(upper_id).copied().unwrap_or(120.0 * zoom);
                let upper_max = max_heights.get(upper_id).copied().unwrap_or(f32::INFINITY);
                let lower_min = pane_min_h;
                let lower_max = max_heights.get(pane_id).copied().unwrap_or(f32::INFINITY);
                let is_active = active_drag_lower == Some(pane_id);
                let handle_group: SharedString = format!("{id}-handle-{upper_id}-{pane_id}").into();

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
                                upper_max_h: upper_max,
                                lower_min_h: lower_min,
                                lower_max_h: lower_max,
                            });
                            cx.notify();
                        });
                    })
                    .into_any_element()
            })
        } else {
            None
        };

        let body_height = (anim_h - header_height).max(0.0);
        let show_body = is_expanded || (container_measured && body_height > 0.5);

        if !show_body {
            children.push(
                div()
                    .id(ElementId::Name(format!("{id}-pane-{pane_id}").into()))
                    .w_full()
                    .h(px(header_height))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .when(!is_first, |d| {
                        d.border_t_1().border_color(colors.sidebar_border)
                    })
                    .when(is_last && (expanded_count == 0 || single_capped), |d| {
                        d.border_b_1().border_color(colors.sidebar_border)
                    })
                    .child(pane.header)
                    .into_any_element(),
            );
        } else {
            let body = pane.body.unwrap_or_else(|| div().into_any_element());
            let body_opacity = if any_animating {
                (body_height / 36.0).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let mut container = div()
                .id(ElementId::Name(format!("{id}-pane-{pane_id}").into()))
                .relative()
                .w_full()
                .when(!any_animating, |d| d.min_h(px(pane_min_h)))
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
                        .opacity(body_opacity)
                        .child(body),
                )
                .children(sash);

            if any_animating {
                container = container.h(px(anim_h)).flex_shrink_0();
            } else if expanded_count == 1 {
                if let Some(max_h) = pane_max_h {
                    container = container.h(px(max_h)).flex_shrink_0();
                } else {
                    container = container.flex_1();
                }
            } else if let Some(&h) = computed_heights.get(pane_id) {
                container = container.h(px(h)).flex_shrink_0();
            } else if let Some(max_h) = pane_max_h {
                container = container.h(px(max_h)).flex_shrink_0();
            } else {
                container = container.flex_1();
            }
            children.push(container.into_any_element());
        }
    }

    if expanded_count == 0 || single_capped {
        children.push(div().flex_1().min_h_0().into_any_element());
    }

    let state_prepaint = state.clone();
    let state_move = state.clone();
    let state_up = state.clone();
    let state_up_out = state.clone();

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
            if event.pressed_button != Some(MouseButton::Left) {
                state_move.update(cx, |st, cx| {
                    st.drag = None;
                    cx.notify();
                });
                return;
            }
            let current_y = f32::from(event.position.y);
            state_move.update(cx, |st, cx| {
                if let Some(drag) = st.drag.as_ref() {
                    let delta = current_y - drag.start_y;
                    let max_grow_upper = (drag.lower_start_h - drag.lower_min_h)
                        .min((drag.upper_max_h - drag.upper_start_h).max(0.0))
                        .max(0.0);
                    let max_shrink_upper = (drag.upper_start_h - drag.upper_min_h)
                        .min((drag.lower_max_h - drag.lower_start_h).max(0.0))
                        .max(0.0);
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
