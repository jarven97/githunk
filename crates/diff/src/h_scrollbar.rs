use std::cell::Cell;
use std::rc::Rc;

use crate::types::DiffMode;
use gpui_kit::component::ThemeColor;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Bounds, Entity, MouseButton, Pixels, canvas, div, px, relative};

use super::state::NativeDiffState;

/// Computes `(max_scroll, effective_viewport_width)` for linked horizontal scrolling.
#[allow(clippy::too_many_arguments)]
pub(crate) fn linked_horizontal_metrics(
    content_unified_w: Pixels,
    content_left_w: Pixels,
    content_right_w: Pixels,
    total_width: Pixels,
    gutter_unified_w: Pixels,
    gutter_split_w: Pixels,
    mode: DiffMode,
    split_ratio: f32,
) -> (Pixels, Pixels) {
    let container_w = if total_width > px(1.0) {
        total_width
    } else {
        px(400.0)
    };
    match mode {
        DiffMode::Unified => {
            let viewport_w = (container_w - gutter_unified_w).max(px(80.0));
            let max_scroll = (content_unified_w - viewport_w).max(px(0.0));
            (max_scroll, viewport_w)
        }
        DiffMode::Split => {
            let left_vp = (container_w * split_ratio - gutter_split_w).max(px(60.0));
            let right_vp = (container_w * (1.0 - split_ratio) - gutter_split_w).max(px(60.0));
            let viewport_w = left_vp.min(right_vp);
            let max_scroll = (content_left_w.max(content_right_w) - viewport_w).max(px(0.0));
            (max_scroll, viewport_w)
        }
    }
}

pub(crate) fn render_horizontal_scrollbar(
    scroll_x: Pixels,
    max_scroll: Pixels,
    viewport_w: Pixels,
    state: &Entity<NativeDiffState>,
    colors: ThemeColor,
) -> Option<AnyElement> {
    if max_scroll <= px(0.5) {
        return None;
    }
    let track_bounds = Rc::new(Cell::new(Bounds::default()));
    let bounds_canvas = Rc::clone(&track_bounds);
    let bounds_down = Rc::clone(&track_bounds);
    let state_down = state.clone();

    let thumb_ratio = if viewport_w > px(0.0) {
        (f32::from(viewport_w) / f32::from(viewport_w + max_scroll)).clamp(0.08, 1.0)
    } else {
        0.5
    };
    let scroll_frac = (f32::from(scroll_x) / f32::from(max_scroll)).clamp(0.0, 1.0);
    let left_pct = scroll_frac * (1.0 - thumb_ratio);

    Some(
        div()
            .id("nd-hscroll-bar")
            .w_full()
            .h(px(12.0))
            .flex_shrink_0()
            .bg(colors.background)
            .border_t_1()
            .border_color(colors.border.opacity(0.4))
            .px_1()
            .child(
                div()
                    .id("nd-hscroll-track")
                    .relative()
                    .size_full()
                    .cursor_pointer()
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                bounds_canvas.set(bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                        cx.stop_propagation();
                        let bounds = bounds_down.get();
                        let track_w = bounds.size.width;
                        if track_w <= px(1.0) {
                            return;
                        }
                        let frac = (f32::from(event.position.x - bounds.left())
                            / f32::from(track_w))
                        .clamp(0.0, 1.0);
                        let target = max_scroll * frac;
                        state_down.update(cx, |s, cx| {
                            s.set_horizontal_scroll(target, max_scroll, cx);
                            s.begin_h_scrollbar_drag(event.position.x, target, track_w, max_scroll);
                        });
                    })
                    .child(
                        div()
                            .id("nd-hscroll-thumb")
                            .debug_selector(|| "diff-hscroll-thumb".into())
                            .absolute()
                            .top(px(3.0))
                            .h(px(6.0))
                            .left(relative(left_pct))
                            .w(relative(thumb_ratio))
                            .min_w(px(28.0))
                            .rounded_full()
                            .bg(colors.muted_foreground.opacity(0.35))
                            .hover(|s| s.bg(colors.muted_foreground.opacity(0.58))),
                    ),
            )
            .into_any_element(),
    )
}
