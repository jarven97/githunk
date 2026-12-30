use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, Element, ElementId, Entity, GlobalElementId, Hitbox, HitboxBehavior,
    InputEvent as _, InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Position, Style, Window, point, px, relative, size,
};

use super::state::NativeDiffState;

const SPLIT_DIVIDER_HIT_HALF_WIDTH: f32 = 5.0;

#[derive(Default)]
struct SelectionAutoScrollState {
    dragging: bool,
    pane_x: (Pixels, Pixels),
    viewport_bounds: Bounds<Pixels>,
    sticky_inset: Pixels,
    max_horizontal_scroll: Pixels,
    last_pointer: Point<Pixels>,
    scroll_delta: Point<Pixels>,
    dispatching_synthetic: bool,
    auto_scroll: gpui_kit::base::AutoScroll,
}

impl SelectionAutoScrollState {
    fn stop(&mut self) {
        self.dragging = false;
        self.scroll_delta = Point::default();
        self.auto_scroll.stop();
    }
}

/// Computes the horizontal auto-scroll delta (in pixels per frame) when the
/// user drags a text selection near or past the left/right edges of a pane.
///
/// Positive delta means scrolling right (revealing content further right);
/// negative delta means scrolling left (revealing content further left).
pub fn compute_horizontal_auto_scroll_delta(
    x: Pixels,
    pane_left: Pixels,
    pane_right: Pixels,
) -> Option<Pixels> {
    const MIN_SPEED: f32 = 12.0;
    const MAX_SPEED: f32 = 64.0;
    const LEFT_INNER_ZONE: f32 = 36.0;
    const RIGHT_INNER_ZONE: f32 = 24.0;
    const OUTER_RAMP: f32 = 80.0;

    if pane_right - pane_left <= px(LEFT_INNER_ZONE + RIGHT_INNER_ZONE + 4.0) {
        return None;
    }

    let right_trigger = pane_right - px(RIGHT_INNER_ZONE);
    let left_trigger = pane_left + px(LEFT_INNER_ZONE);

    if x > right_trigger {
        let t = ((x - right_trigger) / px(RIGHT_INNER_ZONE + OUTER_RAMP)).min(1.0);
        Some(px(MIN_SPEED + t * (MAX_SPEED - MIN_SPEED)))
    } else if x < left_trigger {
        let t = ((left_trigger - x) / px(LEFT_INNER_ZONE + OUTER_RAMP)).min(1.0);
        Some(px(-(MIN_SPEED + t * (MAX_SPEED - MIN_SPEED))))
    } else {
        None
    }
}

/// Computes the vertical auto-scroll delta (in pixels per frame) when the
/// user drags a text selection near or past the top/bottom edges of a viewport.
///
/// Positive delta means scrolling down (revealing lines further down);
/// negative delta means scrolling up (revealing lines further up).
pub fn compute_vertical_auto_scroll_delta(
    y: Pixels,
    viewport_top: Pixels,
    viewport_bottom: Pixels,
) -> Option<Pixels> {
    const MIN_SPEED: f32 = 10.0;
    const MAX_SPEED: f32 = 56.0;
    const TOP_INNER_ZONE: f32 = 24.0;
    const BOTTOM_INNER_ZONE: f32 = 36.0;
    const OUTER_RAMP: f32 = 80.0;

    if viewport_bottom - viewport_top <= px(TOP_INNER_ZONE + BOTTOM_INNER_ZONE + 4.0) {
        return None;
    }

    let bottom_trigger = viewport_bottom - px(BOTTOM_INNER_ZONE);
    let top_trigger = viewport_top + px(TOP_INNER_ZONE);

    if y > bottom_trigger {
        let t = ((y - bottom_trigger) / px(BOTTOM_INNER_ZONE + OUTER_RAMP)).min(1.0);
        Some(px(MIN_SPEED + t * (MAX_SPEED - MIN_SPEED)))
    } else if y < top_trigger {
        let t = ((top_trigger - y) / px(TOP_INNER_ZONE + OUTER_RAMP)).min(1.0);
        Some(px(-(MIN_SPEED + t * (MAX_SPEED - MIN_SPEED))))
    } else {
        None
    }
}

/// Clamps an out-of-bounds drag pointer back inside the visible code area so
/// synthetic mouse-move events during auto-scroll hit the top/bottom visible
/// code row and keep extending the selection smoothly.
pub fn clamp_pointer_to_viewport(
    pointer: Point<Pixels>,
    viewport_bounds: Bounds<Pixels>,
    pane_x: (Pixels, Pixels),
    sticky_inset: Pixels,
) -> Point<Pixels> {
    let min_y = (viewport_bounds.top() + sticky_inset + px(2.0))
        .min((viewport_bounds.bottom() - px(2.0)).max(viewport_bounds.top()));
    let max_y = (viewport_bounds.bottom() - px(2.0)).max(min_y);
    let min_x = (pane_x.0 + px(1.0)).min((pane_x.1 - px(1.0)).max(pane_x.0));
    let max_x = (pane_x.1 - px(1.0)).max(min_x);
    point(pointer.x.clamp(min_x, max_x), pointer.y.clamp(min_y, max_y))
}

struct SelectionAutoScroll {
    diff_state: Entity<NativeDiffState>,
    split_mode: bool,
    split_ratio: f32,
    max_horizontal_scroll: Pixels,
    sticky_inset: Pixels,
}

/// Overlay element that enables both horizontal and vertical auto-scrolling
/// while dragging a text/line/gutter selection toward or beyond any edge of a
/// `NativeDiff` viewport (covering both single-file and multi-file diffs).
pub fn selection_auto_scroll(
    diff_state: Entity<NativeDiffState>,
    split_mode: bool,
    split_ratio: f32,
    max_horizontal_scroll: Pixels,
    sticky_inset: Pixels,
) -> impl IntoElement {
    SelectionAutoScroll {
        diff_state,
        split_mode,
        split_ratio,
        max_horizontal_scroll,
        sticky_inset,
    }
}

impl Element for SelectionAutoScroll {
    type RequestLayoutState = ();
    type PrepaintState = (Bounds<Pixels>, Hitbox, Entity<SelectionAutoScrollState>);

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("diff-selection-auto-scroll".into()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    #[allow(clippy::field_reassign_with_default)]
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.position = Position::Absolute;
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.size = size(relative(1.).into(), relative(1.).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let state = window.use_keyed_state(
            ElementId::Name("diff-selection-auto-scroll-state".into()),
            cx,
            |_, _| SelectionAutoScrollState::default(),
        );
        (bounds, hitbox, state)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        (bounds, hitbox, state): &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        let bounds = *bounds;
        let hitbox = hitbox.clone();
        let diff_state = self.diff_state.clone();
        let split_mode = self.split_mode;
        let split_ratio = self.split_ratio;
        let max_horizontal_scroll = self.max_horizontal_scroll;
        let sticky_inset = self.sticky_inset;

        window.on_mouse_event({
            let state = state.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if !phase.capture() || event.button != MouseButton::Left {
                    return;
                }
                if hitbox.is_hovered(window) && bounds.contains(&event.position) {
                    let mid_x = bounds.left() + bounds.size.width * split_ratio;
                    if split_mode
                        && (event.position.x - mid_x).abs() <= px(SPLIT_DIVIDER_HIT_HALF_WIDTH)
                    {
                        return;
                    }
                    let pane_x = if split_mode {
                        if event.position.x < mid_x {
                            (bounds.left(), mid_x)
                        } else {
                            (mid_x, bounds.right())
                        }
                    } else {
                        (bounds.left(), bounds.right())
                    };
                    state.update(cx, |s, _| {
                        s.dragging = true;
                        s.pane_x = pane_x;
                        s.viewport_bounds = bounds;
                        s.sticky_inset = sticky_inset;
                        s.max_horizontal_scroll = max_horizontal_scroll;
                        s.last_pointer = event.position;
                        s.scroll_delta = Point::default();
                        s.auto_scroll.stop();
                    });
                } else if state.read(cx).dragging {
                    state.update(cx, |s, _| s.stop());
                }
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            let diff_state = diff_state.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if !phase.capture() {
                    return;
                }
                let (dispatching, dragging, pane_x) = {
                    let s = state.read(cx);
                    (s.dispatching_synthetic, s.dragging, s.pane_x)
                };
                if dispatching {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    if dragging {
                        state.update(cx, |s, _| s.stop());
                    }
                    return;
                }
                if !dragging {
                    return;
                }

                let is_selection_drag = {
                    let diff = diff_state.read(cx);
                    diff.is_text_dragging()
                        || diff.is_line_number_dragging()
                        || diff.is_gutter_dragging()
                };
                if !is_selection_drag {
                    state.update(cx, |s, _| {
                        s.scroll_delta = Point::default();
                        s.auto_scroll.stop();
                    });
                    return;
                }

                let dx = compute_horizontal_auto_scroll_delta(event.position.x, pane_x.0, pane_x.1)
                    .unwrap_or(px(0.));
                let dy = compute_vertical_auto_scroll_delta(
                    event.position.y,
                    bounds.top() + sticky_inset,
                    bounds.bottom(),
                )
                .unwrap_or(px(0.));
                let active = (dx != px(0.) || dy != px(0.)).then_some(px(1.));
                let window_handle = window.window_handle();
                let diff_for_tick = diff_state.clone();
                state.update(cx, |s, cx| {
                    s.last_pointer = event.position;
                    s.viewport_bounds = bounds;
                    s.sticky_inset = sticky_inset;
                    s.max_horizontal_scroll = max_horizontal_scroll;
                    s.scroll_delta = point(dx, dy);
                    s.auto_scroll.set(active, cx, move |_, state, cx| {
                        let pointer_pos = state.last_pointer;
                        let viewport_bounds = state.viewport_bounds;
                        let pane_x = state.pane_x;
                        let sticky_inset = state.sticky_inset;
                        let max_x = state.max_horizontal_scroll;
                        let delta = state.scroll_delta;
                        let weak = cx.weak_entity();
                        let diff_entity = diff_for_tick.clone();
                        cx.defer(move |cx| {
                            _ = window_handle.update(cx, |_, window, cx| {
                                let still_dragging = {
                                    let diff = diff_entity.read(cx);
                                    diff.is_text_dragging()
                                        || diff.is_line_number_dragging()
                                        || diff.is_gutter_dragging()
                                };
                                if !still_dragging {
                                    if let Some(entity) = weak.upgrade() {
                                        entity.update(cx, |s, _| s.stop());
                                    }
                                    return;
                                }

                                let mut scrolled = false;
                                diff_entity.update(cx, |diff, cx| {
                                    if delta.y != px(0.) {
                                        let before = diff.list_state().logical_scroll_top();
                                        diff.list_state().scroll_by(delta.y);
                                        if diff.list_state().logical_scroll_top() != before {
                                            diff.on_scroll_activity(cx);
                                            scrolled = true;
                                        }
                                    }
                                    if delta.x != px(0.) && max_x > px(0.5) {
                                        let before = diff.horizontal_scroll_x();
                                        diff.scroll_horizontal_by(delta.x, max_x, cx);
                                        if diff.horizontal_scroll_x() != before {
                                            scrolled = true;
                                        }
                                    }
                                    if scrolled {
                                        cx.notify();
                                    }
                                });

                                if let Some(entity) = weak.upgrade() {
                                    let clamped_pos = clamp_pointer_to_viewport(
                                        pointer_pos,
                                        viewport_bounds,
                                        pane_x,
                                        sticky_inset,
                                    );
                                    entity.update(cx, |s, _| s.dispatching_synthetic = true);
                                    window.dispatch_event(
                                        MouseMoveEvent {
                                            position: clamped_pos,
                                            pressed_button: Some(MouseButton::Left),
                                            modifiers: window.modifiers(),
                                        }
                                        .to_platform_input(),
                                        cx,
                                    );
                                    entity.update(cx, |s, _| s.dispatching_synthetic = false);
                                }
                            });
                        });
                    });
                });
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            move |event: &MouseUpEvent, phase, _, cx| {
                if phase.capture() && event.button == MouseButton::Left && state.read(cx).dragging {
                    state.update(cx, |s, _| s.stop());
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_pointer_to_viewport_keeps_out_of_bounds_drag_inside_visible_code_area() {
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(600.0), px(400.0)));
        let pane_x = (px(100.0), px(700.0));
        let sticky = px(32.0);

        let below =
            clamp_pointer_to_viewport(point(px(300.0), px(520.0)), viewport, pane_x, sticky);
        assert_eq!(below.x, px(300.0));
        assert_eq!(below.y, px(448.0));

        let above = clamp_pointer_to_viewport(point(px(50.0), px(10.0)), viewport, pane_x, sticky);
        assert_eq!(above.x, px(101.0));
        assert_eq!(above.y, px(84.0));

        let inside =
            clamp_pointer_to_viewport(point(px(250.0), px(200.0)), viewport, pane_x, sticky);
        assert_eq!(inside, point(px(250.0), px(200.0)));
    }
}
