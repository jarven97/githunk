mod branch_review;
mod builder;
mod comments;
mod multi_repo_export;
mod template_editor_dialog;
pub(crate) use builder::*;
pub use builder::{
    BranchReviewMode, export_markdown_bytes_to_downloads, extract_code_excerpt_from_diff_files,
    extract_code_excerpt_from_rows, extract_excerpts_async, open_markdown_preview_dialog,
    smart_default_verdict,
};
pub use template_editor_dialog::{
    ReviewTemplateEditorView, TemplateEditorTab, TemplatePreviewMode,
};
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_core::{
    ChangeKind, CommitPair, FileChange, RepoContext, default_review_base_branch, oid_hex,
};
use githunk_core::{DiffRow, LineKind};
use githunk_plugin_review_api::{
    BranchReviewBookmark, ReviewAuthorRef, ReviewCategory, ReviewCodeSnippet, ReviewComment,
    ReviewDraft, ReviewMarkdownInput, ReviewRecord, ReviewSeverity, ReviewSource, ReviewTarget,
    ReviewVerdict,
    draft_key_for_commit, draft_key_for_range, new_ledger_id,
    suggested_multi_repo_review_markdown_filename, suggested_review_markdown_filename,
};
use gpui_kit::component::diff::{DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Focusable, Subscription, Window};

use super::AppShell;
use crate::shell::ActiveDiff;
use githunk_ui::state::{Comparison, RepoTab};

/// Filter applied to the sidebar review comment navigator.
pub use githunk_plugin_review_api::ReviewCommentFilter;
pub use githunk_ui::review::{ActiveReviewPopover, ReviewPopoverMode};
pub struct ReviewContext {
    pub key: String,
    pub repo_id: String,
    pub submodule_path: Option<String>,
    pub common_dir: PathBuf,
    pub work_dir: PathBuf,
    pub repo_name: String,
    pub target: ReviewTarget,
    pub pair: Option<CommitPair>,
    pub commit_oid: Option<[u8; 20]>,
    pub branch_ref: Option<String>,
    pub base_branch: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CommentSelection {
    pub path: String,
    pub side: Option<String>,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
}

/// Set by the sidebar when a branch incremental review is opened.
#[derive(Clone, Debug)]
pub struct BranchReviewContext {
    pub common_dir: PathBuf,
    pub branch_ref: String,
    pub branch_name: String,
    pub base_branch: Option<String>,
    pub base_oid: [u8; 20],
    pub target_oid: [u8; 20],
}

/// Snapshot the inspector review bar and top banner render from.
pub struct ReviewPanelState {
    pub verdict: ReviewVerdict,
    pub summary_input: Entity<TextareaState>,
    pub blockers: usize,
    pub majors: usize,
    pub suggestions: usize,
    pub notes: usize,
    pub can_advance_bookmark: bool,
    pub bookmark_advance: bool,
    pub bookmark_label: Option<String>,
    pub context_label: Option<String>,
    pub has_content: bool,
    pub finish_popover_open: bool,
    pub comment_filter: ReviewCommentFilter,
    pub annotations_visible: bool,
    pub comments: Vec<ReviewComment>,
}

pub struct ReviewWorkspace {
    pub drafts: HashMap<String, ReviewDraft>,
    pub summary_input: Option<Entity<TextareaState>>,
    pub comment_input: Option<Entity<TextareaState>>,
    pub summary_subscription: Option<Subscription>,
    pub comment_subscription: Option<Subscription>,
    pub active_summary_key: Option<String>,
    pub pending: Option<CommentSelection>,
    pub pending_extra_snippets: Vec<ReviewCodeSnippet>,
    pub appending_snippet_target: Option<String>,
    pub active_popover: Option<ActiveReviewPopover>,
    pub pending_clear_comment_input: bool,
    pub pending_set_comment_input: Option<String>,
    pub pending_jump_popover: Option<ActiveReviewPopover>,
    pub pending_severity: ReviewSeverity,
    pub pending_category: ReviewCategory,
    pub editing_comment_id: Option<String>,
    pub editing_record_id: Option<String>,
    pub editing_record_created_at: Option<i64>,
    pub finish_popover_open: bool,
    pub comment_filter: ReviewCommentFilter,
    pub annotations_visible: bool,
    pub bookmark_advance: bool,
    pub saving_review: bool,
    pub branch_context: Option<BranchReviewContext>,
}

impl ReviewWorkspace {
    pub fn new() -> Self {
        Self {
            drafts: HashMap::new(),
            summary_input: None,
            comment_input: None,
            summary_subscription: None,
            comment_subscription: None,
            active_summary_key: None,
            pending: None,
            pending_extra_snippets: Vec::new(),
            appending_snippet_target: None,
            active_popover: None,
            pending_clear_comment_input: false,
            pending_set_comment_input: None,
            pending_jump_popover: None,
            pending_severity: ReviewSeverity::Suggestion,
            pending_category: ReviewCategory::General,
            editing_comment_id: None,
            editing_record_id: None,
            editing_record_created_at: None,
            finish_popover_open: false,
            comment_filter: ReviewCommentFilter::All,
            annotations_visible: true,
            bookmark_advance: true,
            saving_review: false,
            branch_context: None,
        }
    }
}

impl Default for ReviewWorkspace {
    fn default() -> Self {
        Self::new()
    }
}
pub fn format_review_repo_breadcrumb(root_name: &str, submodule_path: Option<&str>) -> String {
    match submodule_path.map(str::trim).filter(|sub| !sub.is_empty()) {
        Some(sub) => format!("{root_name} / {sub}"),
        None => root_name.to_owned(),
    }
}

pub fn submodule_relative_path(
    root_path: &Path,
    work_dir: &Path,
    has_parent_stack: bool,
) -> Option<String> {
    if !has_parent_stack {
        return None;
    }
    let canonical_root = githunk_platform::normalize_lexical_path(root_path);
    let canonical_work = githunk_platform::normalize_lexical_path(work_dir);
    let rel = canonical_work.strip_prefix(&canonical_root).ok()?;
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    (!rel_str.is_empty()).then_some(rel_str)
}

pub(crate) fn join_safe_submodule_dir(
    root: &Path,
    submodule_path: Option<&str>,
) -> Option<PathBuf> {
    match submodule_path.map(str::trim).filter(|sub| !sub.is_empty()) {
        Some(sub) => {
            let rel = Path::new(sub);
            if rel.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            }) {
                return None;
            }
            Some(root.join(rel))
        }
        None => Some(root.to_path_buf()),
    }
}

impl AppShell {
    pub(crate) fn review_store(
        &self,
    ) -> std::rc::Rc<dyn githunk_plugin_review_api::AsyncReviewStore> {
        self.plugins
            .services()
            .get::<githunk_plugin_review_api::ReviewStoreServiceKey>()
            .unwrap_or_else(|| {
                std::rc::Rc::new(githunk_plugin_review_api::MemoryAsyncReviewStore::default())
            })
    }

    pub(crate) fn resolve_review_root_path(&self, repo_id: &str, cx: &App) -> Option<PathBuf> {
        self.tab_state
            .workspaces
            .repo_path(repo_id)
            .cloned()
            .or_else(|| {
                self.repository_tabs().find_map(|tab| {
                    let t = tab.read(cx);
                    (t.session_id == repo_id).then(|| Self::persisted_tab_path(t))
                })
            })
    }

    pub fn resolve_review_repo_display_name(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
        cx: &App,
    ) -> String {
        let root_name = self
            .resolve_review_root_path(repo_id, cx)
            .map(|path| self.display_name_for_root_path(&path))
            .unwrap_or_else(|| repo_id.to_owned());
        format_review_repo_breadcrumb(&root_name, submodule_path)
    }

    pub(crate) fn resolve_review_repo_display_name_with_fallback(
        &self,
        repo_id: &str,
        root_path: &Path,
        submodule_path: Option<&str>,
    ) -> String {
        let root_name = self
            .tab_state
            .workspaces
            .repo_path(repo_id)
            .map(|path| self.display_name_for_root_path(path))
            .unwrap_or_else(|| self.display_name_for_root_path(root_path));
        format_review_repo_breadcrumb(&root_name, submodule_path)
    }

    pub(crate) fn display_name_for_root_path(&self, path: &Path) -> String {
        self.tab_state
            .workspaces
            .display_name_for_path_with(path, |p| self.host.normalize_path(p))
            .map(str::to_owned)
            .unwrap_or_else(|| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string())
            })
    }

    pub fn resolve_review_work_dir(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
        cx: &App,
    ) -> Option<PathBuf> {
        let root = self.resolve_review_root_path(repo_id, cx)?;
        join_safe_submodule_dir(&root, submodule_path)
    }

    pub fn is_review_plugin_active(&self) -> bool {
        self.plugins
            .services()
            .has::<githunk_plugin_review_api::ReviewStoreServiceKey>()
    }

    pub(crate) fn clear_active_review_overlays(&mut self, cx: &mut Context<Self>) {
        self.review.active_popover = None;
        self.review.pending = None;
        self.review.pending_extra_snippets.clear();
        self.review.appending_snippet_target = None;
        self.review.editing_comment_id = None;
        self.review.finish_popover_open = false;
        self.review.pending_jump_popover = None;
        self.review.pending_clear_comment_input = false;
        self.review.pending_set_comment_input = None;
        cx.notify();
    }

    pub fn review_context(&self, cx: &App) -> Option<ReviewContext> {
        if !self.is_review_plugin_active() {
            return None;
        }
        let tab = self.active_tab()?;
        let branch = self.review.branch_context.as_ref();
        self.review_context_for_tab(&tab, branch, cx)
    }

    pub(crate) fn review_context_for_tab(
        &self,
        tab: &Entity<RepoTab>,
        branch: Option<&BranchReviewContext>,
        cx: &App,
    ) -> Option<ReviewContext> {
        if !self.is_review_plugin_active() {
            return None;
        }
        let tab_ref = tab.read(cx);
        // Working Tree changes are excluded from review & inline annotations.
        if matches!(
            tab_ref.active_diff_target(),
            Some(ActiveDiff::Worktree { .. })
                | Some(ActiveDiff::Comparison {
                    comparison: Comparison::Worktree { .. },
                    ..
                })
        ) {
            return None;
        }
        let snapshot = tab_ref.snapshot.as_ref()?;
        let context = &snapshot.context;
        let common_dir = context.common_dir.clone();
        let work_dir = context.work_dir.clone();
        let root_path = Self::persisted_tab_path(tab_ref);
        let repo_id = self
            .tab_state
            .workspaces
            .repo_id_for_origin_and_path_with(&tab_ref.origin, &root_path, |p| {
                if tab_ref.origin.is_local() {
                    self.host.normalize_path(p)
                } else {
                    githunk_platform::normalize_lexical_path(p)
                }
            })
            .map(str::to_owned)
            .unwrap_or_else(|| tab_ref.session_id.clone());
        let norm_root = self.host.normalize_path(&root_path);
        let norm_work = self.host.normalize_path(&work_dir);
        let submodule_path =
            submodule_relative_path(&norm_root, &norm_work, !tab_ref.parent_stack.is_empty());
        let repo_name = self.resolve_review_repo_display_name_with_fallback(
            &repo_id,
            &root_path,
            submodule_path.as_deref(),
        );

        if let Some(pair) = tab_ref.comparison_pair() {
            let branch_match = branch.filter(|branch| {
                branch.common_dir == common_dir
                    && branch.target_oid == pair.target
                    && branch.base_oid == pair.base
            });
            let key = draft_key_for_range(
                &repo_id,
                submodule_path.as_deref(),
                &oid_hex(&pair.base),
                &oid_hex(&pair.target),
            );
            return Some(ReviewContext {
                key,
                repo_id,
                submodule_path,
                common_dir,
                work_dir,
                repo_name,
                target: ReviewTarget::CommitRange {
                    base_oid: oid_hex(&pair.base),
                    target_oid: oid_hex(&pair.target),
                    branch_name: branch_match.map(|branch| branch.branch_name.clone()),
                },
                pair: Some(pair),
                commit_oid: None,
                branch_ref: branch_match.map(|branch| branch.branch_ref.clone()),
                base_branch: branch_match.and_then(|branch| branch.base_branch.clone()),
            });
        }

        let oid = tab_ref.selected_commit()?;
        let key = draft_key_for_commit(&repo_id, submodule_path.as_deref(), &oid_hex(&oid));
        Some(ReviewContext {
            key,
            repo_id,
            submodule_path,
            common_dir,
            work_dir,
            repo_name,
            target: ReviewTarget::Commit { oid: oid_hex(&oid) },
            pair: None,
            commit_oid: Some(oid),
            branch_ref: None,
            base_branch: None,
        })
    }

    pub(crate) fn review_ensure_draft(&mut self, context: &ReviewContext) -> &mut ReviewDraft {
        self.review
            .drafts
            .entry(context.key.clone())
            .or_insert_with(|| new_draft(context))
    }

    pub fn review_panel_state(&self, cx: &App) -> Option<ReviewPanelState> {
        let context = self.review_context(cx)?;
        let summary_input = self.review.summary_input.clone()?;
        let draft = self.review.drafts.get(&context.key);
        let (blockers, majors, suggestions, notes) = match draft {
            Some(draft) => count_issues(&draft.comments),
            None => (0, 0, 0, 0),
        };
        let (can_advance_bookmark, bookmark_label) = self.review_bookmark_info(&context);
        let context_label = context
            .branch_ref
            .as_ref()
            .map(|branch_ref| {
                let branch = branch_ref
                    .strip_prefix("refs/heads/")
                    .unwrap_or(branch_ref.as_str());
                match context.base_branch.as_deref() {
                    Some(base) => format!("{branch} → {base}"),
                    None => branch.to_string(),
                }
            })
            .or_else(|| match &context.target {
                ReviewTarget::Commit { oid } => Some(oid.chars().take(7).collect()),
                ReviewTarget::CommitRange {
                    base_oid,
                    target_oid,
                    branch_name,
                } => {
                    let b: String = base_oid.chars().take(7).collect();
                    let t: String = target_oid.chars().take(7).collect();
                    Some(match branch_name {
                        Some(branch) => format!("{branch} ({b}..{t})"),
                        None => format!("{b}..{t}"),
                    })
                }
                ReviewTarget::PullRequest { number, title, .. } => {
                    Some(format!("#{number} {title}"))
                }
            });
        let comments = draft
            .map(|draft| draft.comments.clone())
            .unwrap_or_default();
        Some(ReviewPanelState {
            verdict: draft
                .and_then(|draft| draft.verdict)
                .unwrap_or_else(|| smart_default_verdict(&comments)),
            summary_input,
            blockers,
            majors,
            suggestions,
            notes,
            can_advance_bookmark,
            bookmark_advance: self.review.bookmark_advance,
            bookmark_label,
            context_label,
            has_content: draft.is_some_and(|draft| {
                !draft.comments.is_empty() || !draft.summary.trim().is_empty()
            }),
            finish_popover_open: self.review.finish_popover_open,
            comment_filter: self.review.comment_filter,
            annotations_visible: self.review.annotations_visible,
            comments,
        })
    }

    pub fn review_total_files(&self, context: &ReviewContext, cx: &App) -> u32 {
        let Some(tab) = self.active_tab() else {
            return 0;
        };
        Self::review_total_files_for_tab(&tab, context, cx)
    }

    pub(crate) fn review_total_files_for_tab(
        tab: &Entity<RepoTab>,
        context: &ReviewContext,
        cx: &App,
    ) -> u32 {
        let tab_ref = tab.read(cx);
        if let Some(pair) = context.pair {
            tab_ref
                .comparison_files(Comparison::Commits(pair))
                .map(|files| files.len() as u32)
                .unwrap_or_default()
        } else if let Some(oid) = context.commit_oid {
            tab_ref
                .commit_files(oid)
                .map(|files| files.len() as u32)
                .unwrap_or_default()
        } else {
            0
        }
    }

    pub(crate) fn review_bookmark_info(&self, context: &ReviewContext) -> (bool, Option<String>) {
        let Some(branch) = self.review.branch_context.as_ref() else {
            return (false, None);
        };
        if branch.common_dir != context.common_dir {
            return (false, None);
        }
        let matches = context
            .pair
            .is_some_and(|pair| pair.target == branch.target_oid && pair.base == branch.base_oid);
        if !matches {
            return (false, None);
        }
        let short = oid_hex(&branch.target_oid);
        let label = crate::t!(
            "review.bookmark.advance",
            branch = branch.branch_name.clone(),
            oid = short[..7].to_string()
        )
        .to_string();
        (true, Some(label))
    }

    pub(crate) fn ensure_review_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.summary_input.is_none() {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder(crate::t!("review.summary_placeholder").to_string())
                    .soft_wrap(true)
            });
            let subscription = cx.subscribe(&input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    app.on_review_summary_changed(input.read(cx).value().to_string(), cx);
                }
            });
            self.review.summary_input = Some(input);
            self.review.summary_subscription = Some(subscription);
        }
        if self.review.comment_input.is_none() {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder(crate::t!("review.comment_placeholder").to_string())
                    .soft_wrap(true)
            });
            let subscription = cx.subscribe(&input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    app.on_review_comment_input_changed(input.read(cx).value().to_string(), cx);
                }
            });
            self.review.comment_input = Some(input);
            self.review.comment_subscription = Some(subscription);
        }
    }

    pub(crate) fn on_review_comment_input_changed(
        &mut self,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let Some(edit_id) = self.review.editing_comment_id.clone() else {
            return;
        };
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return;
        }
        let Some(context) = self.review_context(cx) else {
            return;
        };
        if let Some(draft) = self.review.drafts.get_mut(&context.key)
            && let Some(comment) = draft.comments.iter_mut().find(|item| item.id == edit_id)
            && comment.body != trimmed
        {
            comment.body = trimmed.to_owned();
            draft.updated_at = now_ts();
            cx.notify();
        }
    }

    pub(crate) fn on_review_summary_changed(&mut self, value: String, cx: &mut Context<Self>) {
        let Some(key) = self.review.active_summary_key.clone() else {
            return;
        };
        if let Some(draft) = self.review.drafts.get_mut(&key)
            && draft.summary != value
        {
            let prev_has_content = !draft.comments.is_empty() || !draft.summary.trim().is_empty();
            draft.summary = value;
            draft.updated_at = now_ts();
            let next_has_content = !draft.comments.is_empty() || !draft.summary.trim().is_empty();
            if next_has_content != prev_has_content {
                cx.notify();
            }
        }
    }

    /// Keeps the summary input bound to the active review target.
    pub fn sync_review_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_review_inputs(window, cx);
        let Some(context) = self.review_context(cx) else {
            self.review.active_summary_key = None;
            return;
        };
        if self.review.active_summary_key.as_deref() == Some(context.key.as_str()) {
            return;
        }
        if let Some(previous) = self.review.active_summary_key.clone()
            && let Some(input) = self.review.summary_input.clone()
        {
            let value = input.read(cx).value().to_string();
            if let Some(draft) = self.review.drafts.get_mut(&previous)
                && draft.summary != value
            {
                draft.summary = value;
                draft.updated_at = now_ts();
            }
        }
        self.review
            .drafts
            .entry(context.key.clone())
            .or_insert_with(|| new_draft(&context));
        let summary = self
            .review
            .drafts
            .get(&context.key)
            .map(|draft| draft.summary.clone())
            .unwrap_or_default();
        if let Some(input) = self.review.summary_input.clone() {
            input.update(cx, |input, cx| input.set_value(summary, window, cx));
        }
        self.review.active_summary_key = Some(context.key);
    }

    pub fn set_review_verdict(&mut self, verdict: ReviewVerdict, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self.review_ensure_draft(&context);
        draft.verdict = Some(verdict);
        draft.updated_at = now_ts();
        cx.notify();
    }

    pub fn set_pending_severity(&mut self, severity: ReviewSeverity, cx: &mut Context<Self>) {
        self.review.pending_severity = severity;
        if let Some(edit_id) = self.review.editing_comment_id.clone()
            && let Some(context) = self.review_context(cx)
            && let Some(draft) = self.review.drafts.get_mut(&context.key)
            && let Some(comment) = draft.comments.iter_mut().find(|item| item.id == edit_id)
        {
            comment.severity = severity;
            draft.updated_at = now_ts();
        }
        cx.notify();
    }

    pub fn set_pending_category(&mut self, category: ReviewCategory, cx: &mut Context<Self>) {
        self.review.pending_category = category;
        if let Some(edit_id) = self.review.editing_comment_id.clone()
            && let Some(context) = self.review_context(cx)
            && let Some(draft) = self.review.drafts.get_mut(&context.key)
            && let Some(comment) = draft.comments.iter_mut().find(|item| item.id == edit_id)
        {
            comment.category = category;
            draft.updated_at = now_ts();
        }
        cx.notify();
    }

    pub fn toggle_bookmark_advance(&mut self, cx: &mut Context<Self>) {
        self.review.bookmark_advance = !self.review.bookmark_advance;
        self.plugins.settings_store().set(
            "review",
            "auto_update_bookmark",
            serde_json::Value::Bool(self.review.bookmark_advance),
        );
        self.settings_form.settings.plugins = self.plugins.settings_store().snapshot();
        self.save_settings();
        cx.notify();
    }

    pub fn set_finish_popover_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.review.finish_popover_open = open;
        cx.notify();
    }

    pub fn set_comment_filter(&mut self, filter: ReviewCommentFilter, cx: &mut Context<Self>) {
        self.review.comment_filter = filter;
        cx.notify();
    }

    pub fn toggle_annotations_visible(&mut self, cx: &mut Context<Self>) {
        self.review.annotations_visible = !self.review.annotations_visible;
        self.plugins.settings_store().set(
            "review",
            "show_gutter_annotations",
            serde_json::Value::Bool(self.review.annotations_visible),
        );
        self.settings_form.settings.plugins = self.plugins.settings_store().snapshot();
        self.save_settings();
        cx.notify();
    }
}
