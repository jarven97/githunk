use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::{RepoContext, default_review_base_branch};
use githunk_plugin_review_api::{
    AsyncReviewStore, ReviewAuthorRef, ReviewComment, ReviewDraft, ReviewRecord, ReviewSeverity,
    ReviewSource, ReviewTarget, ReviewVerdict, new_ledger_id,
};
use gpui_kit::{App, Window};

use super::ReviewContext;

pub(crate) enum ReviewTabCoverageInput {
    None,
    Pair {
        repo_context: RepoContext,
        base: [u8; 20],
        target: [u8; 20],
        total_files: u32,
        use_mailmap: bool,
    },
    Commit {
        repo_context: RepoContext,
        oid: [u8; 20],
        total_files: u32,
        author: Option<ReviewAuthorRef>,
    },
}

pub(crate) struct ReviewBuildRequest {
    pub(crate) repo_id: String,
    pub(crate) submodule_path: Option<String>,
    pub(crate) work_dir: Option<PathBuf>,
    pub(crate) target: ReviewTarget,
    pub(crate) draft: ReviewDraft,
    pub(crate) editing_id: Option<(String, i64)>,
    pub(crate) coverage: ReviewTabCoverageInput,
    pub(crate) reviewer_fallback: String,
    pub(crate) use_draft_timestamp: bool,
}

pub(crate) struct MultiRepoReviewCandidateInput {
    pub(crate) request: ReviewBuildRequest,
    pub(crate) bundle: Rc<githunk_backend::RepoServiceBundle>,
    pub(crate) display_name: String,
    pub(crate) work_dir: Option<PathBuf>,
    pub(crate) workspace_id: Option<String>,
    pub(crate) workspace_name: Option<String>,
}

pub(crate) async fn resolve_configured_reviewer(
    bundle: &githunk_backend::RepoServiceBundle,
    repo_ctx: Option<RepoContext>,
    work_dir: Option<&Path>,
    fallback_name: String,
) -> ReviewAuthorRef {
    let ctx = match repo_ctx {
        Some(ctx) => Some(ctx),
        None => match work_dir {
            Some(dir) => bundle.read.open_repo_context(dir.to_path_buf()).await.ok(),
            None => None,
        },
    };
    let (name, email) = match ctx {
        Some(ctx) => bundle
            .read
            .read_git_user_identity(ctx)
            .await
            .unwrap_or((None, None)),
        None => (None, None),
    };
    ReviewAuthorRef {
        name: name.unwrap_or(fallback_name),
        email: email.unwrap_or_default(),
    }
}

pub(crate) async fn build_review_record_async(
    request: ReviewBuildRequest,
    bundle: &githunk_backend::RepoServiceBundle,
    store: &dyn AsyncReviewStore,
) -> ReviewRecord {
    build_review_record_with_cache(request, bundle, store, None).await
}

pub(crate) async fn build_review_record_with_cache(
    request: ReviewBuildRequest,
    bundle: &githunk_backend::RepoServiceBundle,
    store: &dyn AsyncReviewStore,
    reviewer_cache: Option<&mut HashMap<Option<PathBuf>, ReviewAuthorRef>>,
) -> ReviewRecord {
    let timestamp = if request.use_draft_timestamp {
        request.draft.updated_at.max(now_ts())
    } else {
        now_ts()
    };
    let (id, created_at) = if let Some(editing) = request.editing_id {
        editing
    } else {
        store
            .find_latest_record_for_target(
                request.repo_id.clone(),
                request.submodule_path.clone(),
                request.target.clone(),
            )
            .await
            .ok()
            .flatten()
            .map(|existing| (existing.id, existing.created_at))
            .unwrap_or_else(|| (new_ledger_id(), timestamp))
    };

    let (
        coverage_ctx,
        reviewees,
        covered_commits,
        covered_insertions,
        covered_deletions,
        total_files,
    ) = match request.coverage {
        ReviewTabCoverageInput::None => (
            None,
            if request.use_draft_timestamp {
                request.draft.selected_reviewees.clone()
            } else {
                Vec::new()
            },
            0,
            0,
            0,
            0,
        ),
        ReviewTabCoverageInput::Pair {
            repo_context,
            base,
            target,
            total_files,
            use_mailmap,
        } => {
            let coverage = match bundle
                .read
                .load_range_author_summary(repo_context.clone(), base, target, use_mailmap)
                .await
            {
                Ok(summary) => {
                    let reviewees = summary
                        .authors
                        .iter()
                        .map(|author| ReviewAuthorRef {
                            name: author.name.clone(),
                            email: author.email.clone(),
                        })
                        .collect();
                    (
                        reviewees,
                        summary.commit_count,
                        summary.insertions,
                        summary.deletions,
                        total_files,
                    )
                }
                Err(error) => {
                    githunk_logger::app_log::warn("review", "range-coverage", error.to_string());
                    (Vec::new(), 0, 0, 0, total_files)
                }
            };
            (
                Some(repo_context),
                coverage.0,
                coverage.1,
                coverage.2,
                coverage.3,
                coverage.4,
            )
        }
        ReviewTabCoverageInput::Commit {
            repo_context,
            oid,
            total_files,
            author,
        } => {
            let reviewees = author.into_iter().collect();
            let (insertions, deletions) = bundle
                .read
                .scan_repo_line_stats_for_oids(repo_context.clone(), vec![oid])
                .await
                .ok()
                .and_then(|mut stats| stats.remove(&oid))
                .map(|stats| (stats.insertions as u64, stats.deletions as u64))
                .unwrap_or((0, 0));
            (
                Some(repo_context),
                reviewees,
                1,
                insertions,
                deletions,
                total_files,
            )
        }
    };

    let reviewer_key = request.work_dir.clone();
    let reviewer = if let Some(cache) = reviewer_cache {
        if let Some(cached) = cache.get(&reviewer_key) {
            cached.clone()
        } else {
            let resolved = if request.work_dir.is_some() || coverage_ctx.is_some() {
                resolve_configured_reviewer(
                    bundle,
                    coverage_ctx,
                    request.work_dir.as_deref(),
                    request.reviewer_fallback,
                )
                .await
            } else {
                ReviewAuthorRef {
                    name: request.reviewer_fallback,
                    email: String::new(),
                }
            };
            cache.insert(reviewer_key, resolved.clone());
            resolved
        }
    } else if request.work_dir.is_some() || coverage_ctx.is_some() {
        resolve_configured_reviewer(
            bundle,
            coverage_ctx,
            request.work_dir.as_deref(),
            request.reviewer_fallback,
        )
        .await
    } else {
        ReviewAuthorRef {
            name: request.reviewer_fallback,
            email: String::new(),
        }
    };

    ReviewRecord {
        id,
        source: ReviewSource::Local,
        repo_id: request.repo_id,
        submodule_path: request.submodule_path,
        target: request.target,
        reviewer,
        reviewees,
        verdict: request
            .draft
            .verdict
            .unwrap_or_else(|| smart_default_verdict(&request.draft.comments)),
        summary: request.draft.summary,
        comments: request.draft.comments,
        total_files,
        covered_commits,
        covered_insertions,
        covered_deletions,
        created_at,
        updated_at: if request.use_draft_timestamp {
            request.draft.updated_at
        } else {
            timestamp
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchReviewMode {
    Incremental,
    Base,
}

pub fn smart_default_verdict(comments: &[ReviewComment]) -> ReviewVerdict {
    if comments
        .iter()
        .any(|comment| !comment.resolved && comment.severity == ReviewSeverity::Blocker)
    {
        ReviewVerdict::ChangesRequested
    } else if comments.is_empty() {
        ReviewVerdict::Approved
    } else {
        ReviewVerdict::Commented
    }
}

pub use githunk_plugin_review_api::extract_review_excerpts_async as extract_excerpts_async;

pub use githunk_plugin_api::{
    extract_code_excerpt_from_full_patch, extract_code_excerpt_from_rows,
    extract_code_excerpt_from_source_lines,
};

pub fn export_file_bytes_with_host(
    log_scope: &'static str,
    filename: String,
    bytes: Vec<u8>,
    host: Arc<dyn githunk_platform::AppHost>,
    cx: &mut App,
) {
    let cb: githunk_plugin_api::ExportResultCallback = Rc::new(move |res| match res {
        Ok(dest) => githunk_logger::app_log::info(log_scope, "export", dest.display().to_string()),
        Err((dest, error)) => {
            githunk_logger::app_log::warn(
                log_scope,
                "export-failed",
                format!("{}: {error}", dest.display()),
            );
        }
    });
    githunk_plugin_api::export_file_bytes_with_host_cb(
        log_scope,
        filename,
        bytes,
        host,
        Some(cb),
        cx,
    );
}

pub fn export_markdown_bytes_to_downloads(
    filename: String,
    bytes: Vec<u8>,
    host: Arc<dyn githunk_platform::AppHost>,
    cx: &mut App,
) {
    export_file_bytes_with_host("review", filename, bytes, host, cx);
}

pub fn open_markdown_preview_dialog(
    title: String,
    filename: String,
    markdown: String,
    host: Arc<dyn githunk_platform::AppHost>,
    window: &mut Window,
    cx: &mut App,
) {
    let labels = githunk_plugin_api::MarkdownPreviewLabels {
        dialog_title: rust_i18n::t!("runtime.preview_title", name = title).into_owned(),
        copy: rust_i18n::t!("runtime.copy_markdown").into_owned(),
        export: rust_i18n::t!("runtime.export_markdown").into_owned(),
        close: rust_i18n::t!("runtime.dismiss").into_owned(),
    };
    githunk_plugin_api::open_markdown_preview_dialog(
        "review", "review", filename, markdown, labels, host, window, cx,
    );
}

pub(crate) fn resolve_default_base<S: AsRef<str>>(
    branches: &[S],
    tips: &[(S, [u8; 20])],
    branch_name: &str,
) -> Option<([u8; 20], Option<String>)> {
    let candidates: Vec<&str> = branches
        .iter()
        .map(AsRef::as_ref)
        .filter(|branch| *branch != branch_name)
        .collect();
    let name = default_review_base_branch(&candidates)?;
    let oid = tips
        .iter()
        .find(|(branch, _)| branch.as_ref() == name)
        .map(|(_, oid)| *oid)?;
    Some((oid, Some(name)))
}

#[cfg(test)]
pub(crate) fn branch_ref_for<S: AsRef<str>>(
    branches: &[S],
    remote_branches: &[S],
    name: &str,
) -> Option<String> {
    if branches.iter().any(|branch| branch.as_ref() == name) {
        Some(format!("refs/heads/{name}"))
    } else if remote_branches.iter().any(|branch| branch.as_ref() == name) {
        Some(format!("refs/remotes/{name}"))
    } else {
        None
    }
}

pub(crate) fn parse_oid_hex(hex: &str) -> Option<[u8; 20]> {
    githunk_core::parse_oid(hex.trim())
}

pub(crate) fn count_issues(comments: &[ReviewComment]) -> (usize, usize, usize, usize) {
    let mut blockers = 0;
    let mut majors = 0;
    let mut suggestions = 0;
    let mut notes = 0;
    for comment in comments {
        match comment.severity {
            ReviewSeverity::Blocker => blockers += 1,
            ReviewSeverity::Major => majors += 1,
            ReviewSeverity::Suggestion => suggestions += 1,
            ReviewSeverity::Note => notes += 1,
        }
    }
    (blockers, majors, suggestions, notes)
}

pub(crate) fn new_draft(context: &ReviewContext) -> ReviewDraft {
    ReviewDraft {
        key: context.key.clone(),
        repo_id: context.repo_id.clone(),
        submodule_path: context.submodule_path.clone(),
        target: context.target.clone(),
        comments: Vec::new(),
        summary: String::new(),
        selected_reviewees: Vec::new(),
        verdict: None,
        updated_at: now_ts(),
    }
}

pub(crate) fn now_ts() -> i64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[derive(Clone, Debug)]
pub(crate) struct MultiRepoReviewCandidate {
    pub(crate) record: ReviewRecord,
    pub(crate) excerpts: HashMap<String, String>,
    pub(crate) display_name: String,
    pub(crate) workspace_id: Option<String>,
    pub(crate) workspace_name: Option<String>,
    pub(crate) selected: bool,
}

pub(crate) fn review_target_dedup_key(target: &ReviewTarget) -> String {
    match target {
        ReviewTarget::Commit { oid } => format!("commit:{oid}"),
        ReviewTarget::CommitRange {
            base_oid,
            target_oid,
            ..
        } => format!("range:{base_oid}..{target_oid}"),
        ReviewTarget::PullRequest {
            number, head_oid, ..
        } => format!("pr:{number}:{head_oid}"),
    }
}

pub(crate) fn finalize_multi_repo_review_candidates(
    raw_candidates: Vec<MultiRepoReviewCandidate>,
    preferred_workspace_id: Option<&str>,
) -> Vec<MultiRepoReviewCandidate> {
    let mut deduped: HashMap<(String, Option<String>, String), MultiRepoReviewCandidate> =
        HashMap::new();

    for candidate in raw_candidates {
        let normalized_submodule = candidate
            .record
            .submodule_path
            .as_deref()
            .map(str::trim)
            .filter(|sub| !sub.is_empty())
            .map(str::to_owned);
        let key = (
            candidate.record.repo_id.clone(),
            normalized_submodule,
            review_target_dedup_key(&candidate.record.target),
        );
        match deduped.get(&key) {
            Some(existing) => {
                if (candidate.record.updated_at, &candidate.record.id)
                    > (existing.record.updated_at, &existing.record.id)
                {
                    deduped.insert(key, candidate);
                }
            }
            None => {
                deduped.insert(key, candidate);
            }
        }
    }

    let mut candidates: Vec<MultiRepoReviewCandidate> = deduped.into_values().collect();
    candidates.sort_by(|a, b| {
        b.record
            .updated_at
            .cmp(&a.record.updated_at)
            .then_with(|| a.display_name.cmp(&b.display_name))
            .then_with(|| a.record.id.cmp(&b.record.id))
    });

    if candidates.is_empty() {
        return candidates;
    }

    let has_preferred = preferred_workspace_id.is_some_and(|ws_id| {
        candidates
            .iter()
            .any(|c| c.workspace_id.as_deref() == Some(ws_id))
    });

    for candidate in &mut candidates {
        candidate.selected = if has_preferred {
            candidate.workspace_id.as_deref() == preferred_workspace_id
        } else {
            true
        };
    }

    candidates
}
