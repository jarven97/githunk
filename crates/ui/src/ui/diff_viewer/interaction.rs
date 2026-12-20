use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, Element, ElementId, Entity, GlobalElementId, Hitbox, HitboxBehavior,
    InputEvent as _, InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Position, ScrollDelta, ScrollEvent, Style, Window, div, point, px,
    relative, size,
};

use super::types::DiffSplitRatioCallback;

#[derive(Default)]
struct SelectionAutoScrollState {
    dragging: bool,
    pane_x: (Pixels, Pixels),
    viewport_center: Point<Pixels>,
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

const SPLIT_DIVIDER_HIT_HALF_WIDTH: f32 = 5.0;

/// Renders only the animated hover/press/drag pill (without a resting 1px
/// hairline) because `gpui_kit::component::diff::Diff` already draws the
/// resting 1px vertical border between the original and modified panes.
pub(super) fn split_divider_pill_appearance() -> gpui_kit::base::ResizeHandleRenderer {
    Rc::new(|handle, window, cx| {
        use gpui_kit::base::{ResizeHandleState, Transition, transition};
        let (target_length, target_opacity) = match handle.state() {
            ResizeHandleState::Idle => (px(0.), 0.),
            ResizeHandleState::Hovered => (px(20.), 0.35),
            ResizeHandleState::Pressed => (px(28.), 0.6),
            ResizeHandleState::Dragging => (px(44.), 0.9),
        };
        let motion = cx.theme().motion_tokens();
        let policy = Transition::new(motion.duration_fast).easing(motion.easing_move.clone());
        let length = transition(
            "diff-split-divider-indicator-length",
            target_length,
            policy.clone(),
            window,
            cx,
        );
        let opacity = transition(
            "diff-split-divider-indicator-opacity",
            target_opacity,
            policy,
            window,
            cx,
        )
        .clamp(0., 1.);
        const INDICATOR_THICKNESS: Pixels = px(3.);
        Some(
            div()
                .flex_none()
                .flex()
                .w(px(1.))
                .h_full()
                .items_center()
                .when(length > px(0.5), |line| {
                    line.child(
                        div()
                            .flex_none()
                            .rounded(cx.theme().radius_full())
                            .bg(cx.theme().colors.muted_foreground)
                            .opacity(opacity)
                            .w(INDICATOR_THICKNESS)
                            .h(length)
                            .ml((INDICATOR_THICKNESS - px(1.)) * -0.5),
                    )
                })
                .into_any_element(),
        )
    })
}

#[derive(Clone)]
pub(super) struct SplitDividerDrag;

impl gpui_kit::Render for SplitDividerDrag {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        gpui_kit::Empty
    }
}

#[derive(Default)]
struct SplitDividerDragState {
    dragging: bool,
    last_ratio: f32,
}

struct SplitDividerOverlay {
    split_ratio: f32,
    on_set_split_ratio: DiffSplitRatioCallback,
}

pub(super) fn split_divider_overlay(
    split_ratio: f32,
    on_set_split_ratio: DiffSplitRatioCallback,
) -> impl IntoElement {
    SplitDividerOverlay {
        split_ratio,
        on_set_split_ratio,
    }
}

impl Element for SplitDividerOverlay {
    type RequestLayoutState = ();
    type PrepaintState = (Bounds<Pixels>, Hitbox, Entity<SplitDividerDragState>);

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("diff-split-divider-overlay".into()))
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
            ElementId::Name("diff-split-divider-drag-state".into()),
            cx,
            |_, _| SplitDividerDragState {
                dragging: false,
                last_ratio: crate::settings::DEFAULT_DIFF_SPLIT_RATIO,
            },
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
        let split_ratio = self.split_ratio;
        let on_set_split_ratio = self.on_set_split_ratio.clone();

        window.on_mouse_event({
            let state = state.clone();
            let on_set = on_set_split_ratio.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if !phase.capture() || event.button != MouseButton::Left {
                    return;
                }
                if !hitbox.is_hovered(window)
                    || !bounds.contains(&event.position)
                    || bounds.size.width <= px(1.0)
                {
                    return;
                }
                let seam_x = bounds.left() + bounds.size.width * split_ratio;
                if (event.position.x - seam_x).abs() > px(SPLIT_DIVIDER_HIT_HALF_WIDTH) {
                    return;
                }
                if event.click_count >= 2 {
                    let default_ratio = crate::settings::DEFAULT_DIFF_SPLIT_RATIO;
                    state.update(cx, |s, _| {
                        s.dragging = false;
                        s.last_ratio = default_ratio;
                    });
                    on_set(default_ratio, true, window, cx);
                } else {
                    state.update(cx, |s, _| {
                        s.dragging = true;
                        s.last_ratio = split_ratio;
                    });
                }
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            let on_set = on_set_split_ratio.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if !phase.capture() || !state.read(cx).dragging {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    let ratio = state.read(cx).last_ratio;
                    state.update(cx, |s, _| s.dragging = false);
                    on_set(ratio, true, window, cx);
                    return;
                }
                if bounds.size.width <= px(1.0) {
                    return;
                }
                let next = ((event.position.x - bounds.left()) / bounds.size.width).clamp(
                    crate::settings::DIFF_SPLIT_RATIO_MIN,
                    crate::settings::DIFF_SPLIT_RATIO_MAX,
                );
                state.update(cx, |s, _| s.last_ratio = next);
                on_set(next, false, window, cx);
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            let on_set = on_set_split_ratio;
            move |event: &MouseUpEvent, phase, window, cx| {
                if !phase.capture() || event.button != MouseButton::Left || !state.read(cx).dragging
                {
                    return;
                }
                let ratio = if bounds.size.width > px(1.0) {
                    ((event.position.x - bounds.left()) / bounds.size.width).clamp(
                        crate::settings::DIFF_SPLIT_RATIO_MIN,
                        crate::settings::DIFF_SPLIT_RATIO_MAX,
                    )
                } else {
                    state.read(cx).last_ratio
                };
                state.update(cx, |s, _| {
                    s.dragging = false;
                    s.last_ratio = ratio;
                });
                on_set(ratio, true, window, cx);
            }
        });
    }
}

struct SelectionAutoScroll {
    split_mode: bool,
    split_ratio: f32,
}

/// Overlay element that enables both horizontal and vertical auto-scrolling
/// while dragging a text selection toward or beyond any edge of a `Diff`
/// viewport (covering both Diff view in Unified/Split modes and File Preview).
pub fn selection_auto_scroll(split_mode: bool, split_ratio: f32) -> impl IntoElement {
    SelectionAutoScroll {
        split_mode,
        split_ratio,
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
        let split_mode = self.split_mode;
        let split_ratio = self.split_ratio;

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
                        s.viewport_center = bounds.center();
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

                let dx = compute_horizontal_auto_scroll_delta(event.position.x, pane_x.0, pane_x.1)
                    .unwrap_or(px(0.));
                let dy = compute_vertical_auto_scroll_delta(
                    event.position.y,
                    bounds.top(),
                    bounds.bottom(),
                )
                .unwrap_or(px(0.));
                let active = (dx != px(0.) || dy != px(0.)).then_some(px(1.));
                let window_handle = window.window_handle();
                state.update(cx, |s, cx| {
                    s.last_pointer = event.position;
                    s.viewport_center = bounds.center();
                    s.scroll_delta = point(dx, dy);
                    s.auto_scroll.set(active, cx, move |_, state, cx| {
                        let scroll_pos = state.viewport_center;
                        let pointer_pos = state.last_pointer;
                        let delta = state.scroll_delta;
                        let weak = cx.weak_entity();
                        cx.defer(move |cx| {
                            _ = window_handle.update(cx, |_, window, cx| {
                                if delta.x != px(0.) {
                                    window.dispatch_event(
                                        ScrollEvent {
                                            position: scroll_pos,
                                            delta: ScrollDelta::Pixels(point(-delta.x, px(0.))),
                                            ..Default::default()
                                        }
                                        .to_platform_input(),
                                        cx,
                                    );
                                }
                                if delta.y != px(0.) {
                                    window.dispatch_event(
                                        ScrollEvent {
                                            position: scroll_pos,
                                            delta: ScrollDelta::Pixels(point(px(0.), -delta.y)),
                                            ..Default::default()
                                        }
                                        .to_platform_input(),
                                        cx,
                                    );
                                }
                                if let Some(entity) = weak.upgrade() {
                                    entity.update(cx, |s, _| s.dispatching_synthetic = true);
                                    window.dispatch_event(
                                        MouseMoveEvent {
                                            position: pointer_pos,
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
