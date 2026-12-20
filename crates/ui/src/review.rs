use githunk_plugin_review_ledger::{ReviewCategory, ReviewSeverity, ReviewVerdict};
use gpui_kit::component::diff::DiffLinePosition;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReviewCommentFilter {
    #[default]
    All,
    Unresolved,
    Blockers,
    Majors,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewPopoverMode {
    View,
    Compose,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveReviewPopover {
    pub anchor: DiffLinePosition,
    pub mode: ReviewPopoverMode,
}

pub fn verdict_label(verdict: ReviewVerdict) -> String {
    match verdict {
        ReviewVerdict::Approved => crate::t!("review.verdict.approved").to_string(),
        ReviewVerdict::Commented => crate::t!("review.verdict.commented").to_string(),
        ReviewVerdict::ChangesRequested => {
            crate::t!("review.verdict.changes_requested").to_string()
        }
    }
}

pub fn severity_label(severity: ReviewSeverity) -> String {
    match severity {
        ReviewSeverity::Blocker => crate::t!("review.severity.blocker").to_string(),
        ReviewSeverity::Major => crate::t!("review.severity.major").to_string(),
        ReviewSeverity::Suggestion => crate::t!("review.severity.suggestion").to_string(),
        ReviewSeverity::Note => crate::t!("review.severity.note").to_string(),
    }
}

pub fn category_label(category: ReviewCategory) -> String {
    match category {
        ReviewCategory::Bug => crate::t!("review.category.bug").to_string(),
        ReviewCategory::Security => crate::t!("review.category.security").to_string(),
        ReviewCategory::Performance => crate::t!("review.category.performance").to_string(),
        ReviewCategory::Design => crate::t!("review.category.design").to_string(),
        ReviewCategory::Style => crate::t!("review.category.style").to_string(),
        ReviewCategory::Test => crate::t!("review.category.test").to_string(),
        ReviewCategory::General => crate::t!("review.category.general").to_string(),
    }
}
