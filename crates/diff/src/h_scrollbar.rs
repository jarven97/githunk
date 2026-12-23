use std::cell::RefCell;
use std::rc::Rc;

use crate::types::DiffMode;
use gpui_kit::base::ScrollbarHandle;
use gpui_kit::{Bounds, Pixels, Point, Size, point, px, size};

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

#[derive(Default)]
struct DiffHorizontalScrollInner {
    scroll_x: Pixels,
    max_scroll: Pixels,
    viewport_bounds: Bounds<Pixels>,
    dragging: bool,
}

/// `ScrollbarHandle` adapter for `NativeDiffState`'s linked horizontal scroll
/// offset so the horizontal scrollbar uses `gpui_kit::component::scroll::Scrollbar`
/// with the exact same styling, auto-hide, rounded thumb, and drag behavior as
/// the vertical scrollbar.
#[derive(Clone, Default)]
pub(crate) struct DiffHorizontalScrollHandle {
    inner: Rc<RefCell<DiffHorizontalScrollInner>>,
}

impl DiffHorizontalScrollHandle {
    pub(crate) fn scroll_x(&self) -> Pixels {
        self.inner.borrow().scroll_x
    }

    pub(crate) fn set_scroll_x(&self, value: Pixels, max_scroll: Pixels) -> bool {
        let mut inner = self.inner.borrow_mut();
        let max_clamped = if max_scroll <= px(0.5) {
            px(0.0)
        } else {
            max_scroll
        };
        inner.max_scroll = max_clamped;
        let next = value.clamp(px(0.0), max_clamped);
        if (inner.scroll_x - next).abs() < px(0.5) {
            return false;
        }
        inner.scroll_x = next;
        true
    }

    pub(crate) fn reset(&self) {
        self.inner.borrow_mut().scroll_x = px(0.0);
    }

    pub(crate) fn sync_metrics(&self, viewport_bounds: Bounds<Pixels>, max_scroll: Pixels) {
        let mut inner = self.inner.borrow_mut();
        inner.viewport_bounds = viewport_bounds;
        let max_clamped = if max_scroll <= px(0.5) {
            px(0.0)
        } else {
            max_scroll
        };
        inner.max_scroll = max_clamped;
        inner.scroll_x = inner.scroll_x.clamp(px(0.0), max_clamped);
    }

    pub(crate) fn is_dragging(&self) -> bool {
        self.inner.borrow().dragging
    }
}

impl ScrollbarHandle for DiffHorizontalScrollHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.inner.borrow().viewport_bounds
    }

    fn offset(&self) -> Point<Pixels> {
        point(-self.inner.borrow().scroll_x, px(0.0))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let mut inner = self.inner.borrow_mut();
        inner.scroll_x = (-offset.x).clamp(px(0.0), inner.max_scroll);
    }

    fn content_size(&self) -> Size<Pixels> {
        let inner = self.inner.borrow();
        size(
            inner.viewport_bounds.size.width + inner.max_scroll,
            inner.viewport_bounds.size.height,
        )
    }

    fn start_drag(&self) {
        self.inner.borrow_mut().dragging = true;
    }

    fn end_drag(&self) {
        self.inner.borrow_mut().dragging = false;
    }
}
