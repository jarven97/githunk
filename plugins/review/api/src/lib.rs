use githunk_plugin_api::{CommandMarker, ServiceKey};

pub use githunk_plugin_review_ledger::*;

/// Stable plugin identifier for the built-in Code Review plugin.
pub const REVIEW_PLUGIN_ID: &str = "review";

/// Service registry key exposing the active [`AsyncReviewStore`] provided by
/// the Review plugin (injected by the host composition root).
pub struct ReviewStoreServiceKey;

impl ServiceKey for ReviewStoreServiceKey {
    type Service = dyn AsyncReviewStore;
}

/// Cross-plugin read/navigation facade exposed by the Review plugin for
/// consumers such as Forge (PR comment push) and Activity (historical record
/// inspection).
pub trait ReviewFacade {
    /// Returns comments in the currently active repository's review draft.
    fn active_comments(&self) -> Vec<ReviewComment>;

    /// Returns whether the currently active repository has an unsaved review draft.
    fn has_active_draft(&self) -> bool;

    /// Returns the summary text of the currently active review draft, if any.
    fn active_draft_summary(&self) -> Option<String>;
}

/// Service registry key exposing [`ReviewFacade`] for cross-plugin coordination.
pub struct ReviewFacadeServiceKey;

impl ServiceKey for ReviewFacadeServiceKey {
    type Service = dyn ReviewFacade;
}

/// Strongly-typed command markers owned by the Review plugin.
pub struct ReviewAddCommentCommand;
impl CommandMarker for ReviewAddCommentCommand {
    const ID: &'static str = "review.add_comment";
}

pub struct ReviewStartBranchIncrementalCommand;
impl CommandMarker for ReviewStartBranchIncrementalCommand {
    const ID: &'static str = "review.start_branch_incremental";
}

pub struct ReviewStartBranchBaseCommand;
impl CommandMarker for ReviewStartBranchBaseCommand {
    const ID: &'static str = "review.start_branch_base";
}

pub struct ReviewClearBookmarkCommand;
impl CommandMarker for ReviewClearBookmarkCommand {
    const ID: &'static str = "review.clear_bookmark";
}

pub struct ReviewExportMultiRepoCommand;
impl CommandMarker for ReviewExportMultiRepoCommand {
    const ID: &'static str = "review.export_multi_repo";
}

pub struct ReviewToggleAnnotationsCommand;
impl CommandMarker for ReviewToggleAnnotationsCommand {
    const ID: &'static str = "review.toggle_annotations";
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn command_marker_ids_are_unique_and_prefixed() {
        let ids = [
            ReviewAddCommentCommand::ID,
            ReviewStartBranchIncrementalCommand::ID,
            ReviewStartBranchBaseCommand::ID,
            ReviewClearBookmarkCommand::ID,
            ReviewExportMultiRepoCommand::ID,
            ReviewToggleAnnotationsCommand::ID,
        ];
        let unique: HashSet<&str> = ids.into_iter().collect();
        assert_eq!(unique.len(), ids.len());
        for id in ids {
            assert!(
                id.starts_with(&format!("{REVIEW_PLUGIN_ID}.")),
                "command id {id} must be prefixed with {REVIEW_PLUGIN_ID}."
            );
        }
    }
}
