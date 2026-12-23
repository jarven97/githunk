use std::sync::Arc;

use gpui_kit::component::ThemeColor;
use gpui_kit::{AnyElement, SharedString};

pub use gpui_diff::{cached_shared_markdown, clear_markdown_caches};

pub(super) fn render_markdown_preview(
    before: Option<&Arc<String>>,
    after: Option<&Arc<String>>,
    on_request_redraw: Option<super::super::RedrawCallback>,
    colors: ThemeColor,
) -> AnyElement {
    let labels = gpui_diff::MarkdownDiffLabels {
        not_present: SharedString::from(crate::t!("diff.not_present").to_string()),
    };
    gpui_diff::render_markdown_diff(before, after, &labels, on_request_redraw, colors)
}
