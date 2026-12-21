mod gutter_and_popover;
mod selection_and_export;

use githunk_plugin_review_api::{
    ActiveReviewPopover, ReviewCategory, ReviewPopoverMode, ReviewSeverity,
};
use gpui_kit::component::ThemeColor;
use gpui_kit::component::diff::{DiffLinePosition, DiffSide};

use crate::ui::{
    ReviewAnnotationData, ReviewGutterMarkerKind, build_review_decorations,
    build_review_gutter_markers, classify_review_gutter_marker,
};

fn make_annotation(
    id: &str,
    line: usize,
    end_line: usize,
    severity: ReviewSeverity,
    resolved: bool,
) -> ReviewAnnotationData {
    ReviewAnnotationData {
        id: id.to_string(),
        path: "src/app.rs".to_string(),
        side: DiffSide::Modified,
        line,
        end_line,
        severity,
        category: ReviewCategory::General,
        resolved,
        body: format!("Comment {id}"),
    }
}
