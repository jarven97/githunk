use std::rc::Rc;

use githunk_plugin_api::DiffLinePosition;
use githunk_plugin_review_api::{
    DiffPopoverMode, ReviewAnnotationData, ReviewOverlayContext, review_severity_color,
    review_severity_rank,
};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, div};

use super::popover::{render_review_compose_popover_body, render_review_view_popover_body};

/// Renders an open review comment thread or composer as a full-width,
/// variable-height inline card anchored beneath a diff or blame line.
pub fn render_review_inline_card(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    mode: DiffPopoverMode,
    overlay_ctx: &Rc<ReviewOverlayContext>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let accent = if mode == DiffPopoverMode::Compose {
        overlay_ctx
            .composer
            .as_ref()
            .map(|c| {
                if c.resolved {
                    colors.muted_foreground
                } else {
                    review_severity_color(c.severity, colors)
                }
            })
            .unwrap_or(colors.primary)
    } else if let Some(highest) = comments
        .iter()
        .filter(|c| !c.resolved)
        .max_by_key(|c| review_severity_rank(c.severity))
    {
        review_severity_color(highest.severity, colors)
    } else {
        colors.muted_foreground
    };

    let body = if mode == DiffPopoverMode::Compose
        && let Some(composer) = overlay_ctx.composer.as_ref()
    {
        render_review_compose_popover_body(pos, composer, overlay_ctx, colors, cx)
    } else {
        render_review_view_popover_body(pos, comments, overlay_ctx, colors, cx)
    };

    div()
        .w_full()
        .my_1()
        .flex()
        .items_stretch()
        .overflow_hidden()
        .rounded_md()
        .bg(colors.popover)
        .border_1()
        .border_color(colors.border)
        .child(div().w(gpui_kit::px(3.0)).flex_shrink_0().bg(accent))
        .child(div().flex_1().min_w_0().p_2p5().child(body))
        .into_any_element()
}
