mod diff_overlay;
mod inspector;
mod monthly_report;
mod monthly_report_export;
pub use diff_overlay::*;
pub use inspector::*;
pub use monthly_report::*;
pub use monthly_report_export::*;

use githunk_plugin_api::{CommandMarker, ServiceKey};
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

/// Plugin-owned runtime service registered by [`ReviewPlugin`] during
/// `on_activate` (and automatically reclaimed on `on_deactivate`).
///
/// The workbench shell consumes this service strictly as an optional plugin
/// capability without owning any review state, drafts, or host bridge.
pub trait ReviewRuntimeService {
    /// Builds the generic diff gutter/popover overlay layer for the currently
    /// active diff target.
    fn build_diff_overlay(&self, window: &mut Window, cx: &mut App) -> Option<DiffOverlayLayer>;

    /// Renders the Code Review inspector pane `(header, body)` for the active
    /// commit/comparison target.
    fn render_inspector_pane_parts(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<(gpui_kit::AnyElement, gpui_kit::AnyElement)>;

    /// Returns whether the Code Review inspector section is currently collapsed.
    fn is_panel_collapsed(&self, cx: &App) -> bool;

    /// Toggles the Code Review inspector section collapsed state.
    fn toggle_panel_collapsed(&self, cx: &mut App);

    /// Returns the total file count for the currently active reviewable diff, if any.
    fn active_review_total_files(&self, cx: &App) -> Option<u32>;

    /// Returns the comment textarea entity when a review composer is active so
    /// the diff center view can observe input updates.
    fn comment_input_entity(
        &self,
        cx: &App,
    ) -> Option<gpui_kit::Entity<gpui_kit::component::input::TextareaState>>;

    /// Restores a saved [`ReviewRecord`] into the active repository tab.
    fn restore_record(
        &self,
        record: &ReviewRecord,
        first_path: Option<std::path::PathBuf>,
        cx: &mut App,
    );

    /// Returns `true` if the active tab currently has a reviewable commit or
    /// commit-range target.
    fn has_active_context(&self, cx: &App) -> bool;

    /// Returns whether diff gutter annotations are currently visible.
    fn annotations_visible(&self, cx: &App) -> bool;

    /// Returns whether an inline review popover is currently open.
    fn has_active_popover(&self, cx: &App) -> bool;

    /// Returns whether a pending comment selection is currently open.
    fn has_pending_comment(&self, cx: &App) -> bool;

    /// Opens the inline comment composer for the given selection (used by
    /// integration tests and programmatic triggers).
    fn begin_comment(
        &self,
        path: String,
        side: Option<String>,
        start_line: Option<u32>,
        end_line: Option<u32>,
        window: &mut Window,
        cx: &mut App,
    );

    /// Opens a review popover directly at `anchor` in `mode`.
    fn open_popover(
        &self,
        anchor: gpui_kit::component::diff::DiffLinePosition,
        mode: DiffPopoverMode,
        window: &mut Window,
        cx: &mut App,
    );

    /// Closes any active review popover or composer.
    fn close_popover(&self, cx: &mut App);

    /// Sets the comment composer textarea value and saves the comment (helper
    /// for programmatic flows and tests).
    fn save_active_comment(&self, window: &mut Window, cx: &mut App);

    /// Saves the active review draft to the ledger store.
    fn save_review(&self, window: &mut Window, cx: &mut App);

    /// Toggles the active review's verdict.
    fn set_verdict(&self, verdict: ReviewVerdict, cx: &mut App);

    /// Toggles pending comment severity.
    fn set_pending_severity(&self, severity: ReviewSeverity, cx: &mut App);

    /// Toggles pending comment category.
    fn set_pending_category(&self, category: ReviewCategory, cx: &mut App);

    /// Deletes a comment from the active draft by ID.
    fn delete_comment(&self, id: String, cx: &mut App);

    /// Toggles resolved state on a comment in the active draft by ID.
    fn toggle_comment_resolved(&self, id: String, cx: &mut App);

    /// Copies a single comment's Markdown to the clipboard.
    fn copy_comment_markdown(&self, id: String, cx: &mut App);

    /// Copies the full active review's Markdown to the clipboard.
    fn copy_review_markdown(&self, cx: &mut App);

    /// Opens the review Markdown template editor dialog.
    fn open_template_editor(&self, window: &mut Window, cx: &mut App);

    /// Opens the multi-repository review Markdown export dialog.
    fn open_multi_repo_export_dialog(
        &self,
        workspace_id: Option<String>,
        window: &mut Window,
        cx: &mut App,
    );

    /// Returns the number of comments in the active review draft.
    fn active_draft_comments(&self, cx: &App) -> Vec<ReviewComment>;

    /// Returns the currently open active popover, if any.
    fn active_popover(&self, cx: &App) -> Option<ActiveDiffPopover>;
}

/// Service registry key exposing the plugin-owned [`ReviewRuntimeService`].
pub struct ReviewRuntimeServiceKey;

impl ServiceKey for ReviewRuntimeServiceKey {
    type Service = dyn ReviewRuntimeService;
}

/// Service registry key exposing the active [`AsyncReviewStore`] provided by
/// the Review plugin (injected by the host composition root).
pub struct ReviewStoreServiceKey;

impl ServiceKey for ReviewStoreServiceKey {
    type Service = dyn AsyncReviewStore;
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

/// Extracts bounded code excerpts for review comments directly from Git diffs on demand.
pub async fn extract_review_excerpts_async(
    bundle: &githunk_backend::RepoServiceBundle,
    work_dir: Option<&std::path::Path>,
    target: &ReviewTarget,
    comments: &[ReviewComment],
) -> std::collections::HashMap<String, String> {
    use githunk_core::{ChangeKind, CommitPair, DiffRow, FileChange, parse_oid};
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};

    let mut excerpts = HashMap::new();
    if comments.is_empty() {
        return excerpts;
    }

    for comment in comments {
        if let Some(saved) = comment
            .code_excerpt
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            excerpts.insert(comment.id.clone(), saved.to_owned());
        }
    }

    let Some(work_dir) = work_dir else {
        return excerpts;
    };

    let mut seen_paths = HashSet::new();
    let mut changes = Vec::new();
    for comment in comments {
        if !excerpts.contains_key(&comment.id)
            && comment.start_line.is_some()
            && seen_paths.insert(comment.path.clone())
        {
            changes.push(FileChange {
                path: PathBuf::from(&comment.path),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            });
        }
    }
    if changes.is_empty() {
        return excerpts;
    }

    let Ok(repo_ctx) = bundle.read.open_repo_context(work_dir.to_path_buf()).await else {
        return excerpts;
    };
    let diffs = match target {
        ReviewTarget::Commit { oid } => {
            let Some(oid) = parse_oid(oid.trim()) else {
                return excerpts;
            };
            bundle
                .read
                .load_commit_file_diffs(repo_ctx, oid, changes)
                .await
        }
        ReviewTarget::CommitRange {
            base_oid,
            target_oid,
            ..
        } => {
            let (Some(base), Some(target)) =
                (parse_oid(base_oid.trim()), parse_oid(target_oid.trim()))
            else {
                return excerpts;
            };
            bundle
                .read
                .load_commit_pair_file_diffs(repo_ctx, CommitPair::new(base, target), changes)
                .await
        }
        ReviewTarget::PullRequest { head_oid, .. } => {
            let Some(oid) = parse_oid(head_oid.trim()) else {
                return excerpts;
            };
            bundle
                .read
                .load_commit_file_diffs(repo_ctx, oid, changes)
                .await
        }
    };
    let Ok(diffs) = diffs else {
        return excerpts;
    };

    let diffs_by_path: HashMap<&Path, &[DiffRow]> = diffs
        .iter()
        .map(|diff| (diff.path.as_path(), diff.rows.as_slice()))
        .collect();

    for comment in comments {
        let Some(rows) = diffs_by_path.get(Path::new(&comment.path)) else {
            continue;
        };
        if let Some(excerpt) = githunk_plugin_api::extract_code_excerpt_from_rows(
            rows,
            comment.side.as_deref(),
            comment.start_line,
            comment.end_line,
        ) {
            excerpts.insert(comment.id.clone(), excerpt);
        }
    }

    excerpts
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
