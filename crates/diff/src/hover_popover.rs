use std::ops::Range;
use std::rc::Rc;

use crate::document::DiffDocumentFile;
use crate::types::DiffTextPosition;
use gpui_kit::component::ThemeColor;
use gpui_kit::component::text::TextView;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Bounds, MouseButton, Pixels, Point, SharedString, deferred, div, px};

/// Callback returning optional Markdown tooltip content for a hovered code token.
pub type DiffHoverProviderFn = Rc<dyn Fn(&DiffDocumentFile, &DiffTextPosition) -> Option<String>>;

/// Active floating hover tooltip rendered over [`crate::NativeDiff`].
#[derive(Clone, Debug, PartialEq)]
pub struct DiffHoverPopover {
    pub position: DiffTextPosition,
    pub word_range: Option<Range<usize>>,
    pub anchor_point: Point<Pixels>,
    pub markdown: SharedString,
}

pub(crate) fn render_hover_popover(
    popover: &DiffHoverPopover,
    root_bounds: Bounds<Pixels>,
    colors: ThemeColor,
) -> AnyElement {
    let max_w = px(420.0);
    let est_h = px(120.0);
    let rel_x = popover.anchor_point.x - root_bounds.left();
    let rel_y = popover.anchor_point.y - root_bounds.top();
    let root_w = root_bounds.size.width;
    let root_h = root_bounds.size.height;

    let left = if root_w > px(16.0) {
        rel_x.clamp(px(8.0), (root_w - max_w - px(8.0)).max(px(8.0)))
    } else {
        rel_x.max(px(8.0))
    };

    let below_top = rel_y + px(14.0);
    let top = if root_h > est_h + px(24.0) && below_top + est_h > root_h - px(8.0) {
        (rel_y - est_h - px(8.0)).max(px(8.0))
    } else {
        below_top.max(px(8.0))
    };

    deferred(
        div()
            .id("nd-hover-popover")
            .debug_selector(|| "diff-hover-popover".into())
            .absolute()
            .left(left)
            .top(top)
            .max_w(max_w)
            .max_h(px(260.0))
            .overflow_hidden()
            .px_2p5()
            .py_1p5()
            .rounded(px(6.0))
            .bg(colors.popover)
            .text_color(colors.popover_foreground)
            .border_1()
            .border_color(colors.border)
            .shadow_md()
            .text_xs()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(TextView::markdown(
                "nd-hover-popover-md",
                popover.markdown.clone(),
            )),
    )
    .with_priority(2)
    .into_any_element()
}
