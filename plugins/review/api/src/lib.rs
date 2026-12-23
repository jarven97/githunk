mod monthly_report;
mod monthly_report_export;
pub use monthly_report::*;
pub use monthly_report_export::*;

use githunk_plugin_core::ServiceKey;

pub use githunk_plugin_review_ledger::*;

/// Stable plugin identifier for the built-in Code Review plugin.
pub const REVIEW_PLUGIN_ID: &str = "review";

/// Stable view ID for the Code Review inspector section contributed to
/// `ViewSlot::InspectorSection`.
pub const REVIEW_INSPECTOR_VIEW_ID: &str = "review.inspector_section";

/// Stable view ID for the Code Review report page contributed to
/// `ViewSlot::NavigationPage`.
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

/// Service registry key exposing the active [`AsyncReviewStore`] provided by
/// the Review plugin (injected by the host composition root).
pub struct ReviewStoreServiceKey;

impl ServiceKey for ReviewStoreServiceKey {
    type Service = dyn AsyncReviewStore;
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
        if let Some(excerpt) = githunk_core::extract_code_excerpt_from_rows(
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
