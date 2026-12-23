//! GPUI runtime service, command markers, and settings helpers for the Code Review UI plugin.

use githunk_plugin_api::{CommandMarker, DiffOverlayLayer, ServiceKey};
use githunk_plugin_review_api::{
    MarkdownExportOptions, MarkdownLocale, MarkdownTemplatePreset, ReviewComment, ReviewRecord,
    ReviewVerdict, SETTING_EXPORT_ACTIVE_CUSTOM_TEMPLATE_ID,
    SETTING_EXPORT_CUSTOM_COMMENT_TEMPLATE, SETTING_EXPORT_CUSTOM_REPORT_TEMPLATE,
    SETTING_EXPORT_CUSTOM_TEMPLATES, SETTING_EXPORT_INCLUDE_CODE_EXCERPTS,
    SETTING_EXPORT_INCLUDE_RESOLVED, SETTING_EXPORT_TEMPLATE_PRESET, parse_named_templates,
};
use gpui_kit::{App, Window};

use crate::{ActiveDiffPopover, DiffPopoverMode};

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
    let custom_report_template = active_named.map(|t| t.report_template.clone()).or_else(|| {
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

/// Plugin-owned runtime service registered by [`crate::ReviewPlugin`] during
/// `on_activate` (and automatically reclaimed on `on_deactivate`).
pub trait ReviewRuntimeService {
    fn build_diff_overlay(&self, window: &mut Window, cx: &mut App) -> Option<DiffOverlayLayer>;

    fn render_inspector_pane_parts(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<(gpui_kit::AnyElement, gpui_kit::AnyElement)>;

    fn is_panel_collapsed(&self, cx: &App) -> bool;

    fn toggle_panel_collapsed(&self, cx: &mut App);

    fn active_review_total_files(&self, cx: &App) -> Option<u32>;

    fn comment_input_entity(
        &self,
        cx: &App,
    ) -> Option<gpui_kit::Entity<gpui_kit::component::input::TextareaState>>;

    fn restore_record(
        &self,
        record: &ReviewRecord,
        first_path: Option<std::path::PathBuf>,
        cx: &mut App,
    );

    fn has_active_context(&self, cx: &App) -> bool;

    fn annotations_visible(&self, cx: &App) -> bool;

    fn has_active_popover(&self, cx: &App) -> bool;

    fn has_pending_comment(&self, cx: &App) -> bool;

    fn begin_comment(
        &self,
        path: String,
        side: Option<String>,
        start_line: Option<u32>,
        end_line: Option<u32>,
        window: &mut Window,
        cx: &mut App,
    );

    fn open_popover(
        &self,
        anchor: githunk_plugin_api::DiffLinePosition,
        mode: DiffPopoverMode,
        window: &mut Window,
        cx: &mut App,
    );

    fn close_popover(&self, cx: &mut App);

    fn save_active_comment(&self, window: &mut Window, cx: &mut App);

    fn save_review(&self, window: &mut Window, cx: &mut App);

    fn set_verdict(&self, verdict: ReviewVerdict, cx: &mut App);

    fn delete_comment(&self, id: String, cx: &mut App);

    fn toggle_comment_resolved(&self, id: String, cx: &mut App);

    fn copy_comment_markdown(&self, id: String, cx: &mut App);

    fn copy_review_markdown(&self, cx: &mut App);

    fn open_template_editor(&self, window: &mut Window, cx: &mut App);

    fn open_multi_repo_export_dialog(
        &self,
        workspace_id: Option<String>,
        window: &mut Window,
        cx: &mut App,
    );

    fn active_draft_comments(&self, cx: &App) -> Vec<ReviewComment>;

    fn active_popover(&self, cx: &App) -> Option<ActiveDiffPopover>;
}

/// Service registry key exposing the plugin-owned [`ReviewRuntimeService`].
pub struct ReviewRuntimeServiceKey;

impl ServiceKey for ReviewRuntimeServiceKey {
    type Service = dyn ReviewRuntimeService;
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
    use githunk_plugin_review_api::REVIEW_PLUGIN_ID;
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
