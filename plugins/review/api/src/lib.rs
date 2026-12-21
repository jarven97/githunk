mod diff_overlay;
mod inspector;
mod monthly_report;
pub use diff_overlay::*;
pub use inspector::*;
pub use monthly_report::*;

use githunk_plugin_api::{CommandMarker, DiffAnchor, ServiceKey};
use gpui_kit::{App, Window};

pub use githunk_plugin_review_ledger::*;

/// Stable plugin identifier for the built-in Code Review plugin.
pub const REVIEW_PLUGIN_ID: &str = "review";

/// Stable view ID for the Code Review inspector section contributed to
/// [`githunk_plugin_api::ViewSlot::InspectorSection`].
pub const REVIEW_INSPECTOR_VIEW_ID: &str = "review.inspector_section";

/// Stable view ID for the Code Review report page contributed to
/// [`githunk_plugin_api::ViewSlot::NavigationPage`].
pub const REVIEW_REPORT_VIEW_ID: &str = "review.monthly_report";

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
/// Settings key storing named custom Markdown template pairs (JSON array of [`NamedMarkdownTemplate`]).
pub const SETTING_EXPORT_CUSTOM_TEMPLATES: &str = "export_custom_templates";
/// Settings key storing the active named custom template id.
pub const SETTING_EXPORT_ACTIVE_CUSTOM_TEMPLATE_ID: &str = "export_active_custom_template_id";

/// Builds [`MarkdownExportOptions`] from the review plugin's persisted
/// scoped settings entries.
pub fn markdown_export_options_from_settings(
    store: &impl githunk_plugin_api::PluginSettingsRead,
    locale: &str,
) -> MarkdownExportOptions {
    let preset = store
        .get(SETTING_EXPORT_TEMPLATE_PRESET)
        .and_then(|v| v.as_str().map(MarkdownTemplatePreset::parse))
        .unwrap_or_default();
    let include_resolved = store
        .get(SETTING_EXPORT_INCLUDE_RESOLVED)
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let include_code_excerpts = store
        .get(SETTING_EXPORT_INCLUDE_CODE_EXCERPTS)
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let named_templates =
        parse_named_templates(store.get(SETTING_EXPORT_CUSTOM_TEMPLATES).as_ref());
    let active_named_id = store
        .get(SETTING_EXPORT_ACTIVE_CUSTOM_TEMPLATE_ID)
        .and_then(|v| v.as_str().map(str::to_owned));
    let active_named = active_named_id
        .as_deref()
        .and_then(|id| named_templates.iter().find(|t| t.id == id));
    let custom_report_template = active_named
        .map(|t| t.report_template.clone())
        .or_else(|| {
            store
                .get(SETTING_EXPORT_CUSTOM_REPORT_TEMPLATE)
                .and_then(|v| v.as_str().map(str::to_owned))
        });
    let custom_comment_template = active_named
        .map(|t| t.comment_template.clone())
        .or_else(|| {
            store
                .get(SETTING_EXPORT_CUSTOM_COMMENT_TEMPLATE)
                .and_then(|v| v.as_str().map(str::to_owned))
        });
    MarkdownExportOptions {
        locale: MarkdownLocale::from_locale(locale),
        preset,
        include_resolved,
        include_code_excerpts,
        custom_report_template,
        custom_comment_template,
    }
}

/// Read-only snapshot of the active diff/blame selection state passed from the
/// workbench shell to [`ReviewWorkbenchBridge`] without triggering GPUI
/// re-entrant entity borrows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewUiSnapshot {
    pub can_review: bool,
    pub can_append_snippet: bool,
    pub range_label: Option<String>,
}

/// Host-provided bridge registered into [`githunk_plugin_api::ServiceRegistry`]
/// by the workbench shell so the Code Review plugin owns its UI contributions,
/// command execution, and deactivation cleanup without circular crate
/// dependencies.
pub trait ReviewWorkbenchBridge {
    /// Returns the latest borrow-safe diff/blame selection snapshot.
    fn ui_snapshot(&self) -> ReviewUiSnapshot;

    /// Takes any one-shot target branch override set by a branch context menu
    /// click (falling back to the active repository's HEAD branch if `None`).
    fn take_target_branch(&self) -> Option<String>;

    /// Opens the inline review comment composer for a diff/blame range.
    fn begin_comment_for_anchor(&self, anchor: &DiffAnchor, window: &mut Window, cx: &mut App);

    /// Appends a selected diff range as a snippet to the active review comment.
    fn append_snippet_for_anchor(&self, anchor: &DiffAnchor, window: &mut Window, cx: &mut App);

    /// Opens a file-level review comment for the currently active code file.
    fn begin_comment_for_active_file(&self, window: &mut Window, cx: &mut App);

    /// Starts a branch review (`compare_base = false` for incremental, `true` for base).
    fn start_branch_review(&self, branch: String, compare_base: bool, cx: &mut App);

    /// Clears the incremental review bookmark for `branch`.
    fn clear_branch_bookmark(&self, branch: String, cx: &mut App);

    /// Opens the multi-repo review Markdown export dialog.
    fn open_multi_repo_export_dialog(&self, window: &mut Window, cx: &mut App);

    /// Toggles visibility of inline diff gutter review annotations.
    fn toggle_annotations_visible(&self, cx: &mut App);

    /// Closes any open review composer/popover overlays when the plugin is
    /// deactivated (preserving saved review records on disk).
    fn on_plugin_deactivated(&self, cx: &mut App);
}

/// Service registry key exposing the workbench-provided [`ReviewWorkbenchBridge`].
pub struct ReviewWorkbenchBridgeKey;

impl ServiceKey for ReviewWorkbenchBridgeKey {
    type Service = dyn ReviewWorkbenchBridge;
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

pub struct ReviewAppendCommentCommand;
impl CommandMarker for ReviewAppendCommentCommand {
    const ID: &'static str = "review.append_comment";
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
            ReviewAppendCommentCommand::ID,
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
