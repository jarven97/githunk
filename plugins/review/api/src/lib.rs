use githunk_plugin_api::{CommandMarker, ServiceKey};

pub use githunk_plugin_review_ledger::*;

/// Stable plugin identifier for the built-in Code Review plugin.
pub const REVIEW_PLUGIN_ID: &str = "review";

/// Settings key for the Markdown export template preset (`standard`, `compact`, `ai_agent`, `custom`).
pub const SETTING_EXPORT_TEMPLATE_PRESET: &str = "export_template_preset";
/// Settings key controlling whether resolved comments are included in exported reports.
pub const SETTING_EXPORT_INCLUDE_RESOLVED: &str = "export_include_resolved";
/// Settings key controlling whether code excerpts are embedded in exported Markdown.
pub const SETTING_EXPORT_INCLUDE_CODE_EXCERPTS: &str = "export_include_code_excerpts";
/// Settings key for the custom report Markdown template.
pub const SETTING_EXPORT_CUSTOM_REPORT_TEMPLATE: &str = "export_custom_report_template";
/// Settings key for the custom per-comment Markdown template.
pub const SETTING_EXPORT_CUSTOM_COMMENT_TEMPLATE: &str = "export_custom_comment_template";

/// Builds [`MarkdownExportOptions`] from the review plugin's persisted
/// [`githunk_plugin_api::PluginSettingsStore`] entries.
pub fn markdown_export_options_from_settings(
    store: &githunk_plugin_api::PluginSettingsStore,
    locale: &str,
) -> MarkdownExportOptions {
    let preset = store
        .get(REVIEW_PLUGIN_ID, SETTING_EXPORT_TEMPLATE_PRESET)
        .and_then(|v| v.as_str().map(MarkdownTemplatePreset::parse))
        .unwrap_or_default();
    let include_resolved = store
        .get(REVIEW_PLUGIN_ID, SETTING_EXPORT_INCLUDE_RESOLVED)
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let include_code_excerpts = store
        .get(REVIEW_PLUGIN_ID, SETTING_EXPORT_INCLUDE_CODE_EXCERPTS)
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let custom_report_template = store
        .get(REVIEW_PLUGIN_ID, SETTING_EXPORT_CUSTOM_REPORT_TEMPLATE)
        .and_then(|v| v.as_str().map(str::to_owned));
    let custom_comment_template = store
        .get(REVIEW_PLUGIN_ID, SETTING_EXPORT_CUSTOM_COMMENT_TEMPLATE)
        .and_then(|v| v.as_str().map(str::to_owned));
    MarkdownExportOptions {
        locale: MarkdownLocale::from_locale(locale),
        preset,
        include_resolved,
        include_code_excerpts,
        custom_report_template,
        custom_comment_template,
    }
}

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
