mod branch_review;
mod builder;
mod comments;
mod multi_repo_export;
mod rendering;
mod runtime_service;
#[cfg(test)]
mod tests;

pub(crate) use builder::*;
pub use builder::{
    BranchReviewMode, export_file_bytes_with_host, export_markdown_bytes_to_downloads,
    extract_code_excerpt_from_diff_files, extract_code_excerpt_from_rows, extract_excerpts_async,
    open_markdown_preview_dialog, smart_default_verdict,
};
pub(crate) use runtime_service::{PluginReviewFacade, PluginReviewRuntimeService};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use githunk_core::{CommitPair, oid_hex};
use githunk_plugin_api::{
    ActiveDiffContext, ActiveDiffTarget, DiffLineSide, PluginCloseGuardReport,
    PluginCloseGuardScope, PluginSettingsScope, ShellNavigator, WorkbenchDiffHost,
};
use githunk_plugin_review_api::{
    ActiveReviewPopover, AsyncReviewStore, ReviewCategory, ReviewCodeSnippet, ReviewComment,
    ReviewCommentFilter, ReviewDraft, ReviewSeverity, ReviewTarget, ReviewVerdict,
    draft_key_for_commit, draft_key_for_range,
};
use gpui_kit::component::diff::DiffSide;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription, Window};

use crate::{SETTING_AUTO_UPDATE_BOOKMARK, SETTING_SHOW_GUTTER_ANNOTATIONS};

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
    pub diff: ActiveDiffContext,
}

#[derive(Clone, Debug)]
pub struct CommentSelection {
    pub path: String,
    pub side: Option<String>,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
}

/// Set when a branch incremental review is opened.
#[derive(Clone, Debug)]
pub struct BranchReviewContext {
    pub common_dir: PathBuf,
    pub branch_ref: String,
    pub branch_name: String,
    pub base_branch: Option<String>,
    pub base_oid: [u8; 20],
    pub target_oid: [u8; 20],
}

/// Snapshot the inspector review bar renders from.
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

/// Plugin-owned runtime controller for Code Review.
///
/// Created in `ReviewPlugin::on_activate` and dropped in `on_deactivate`,
/// owning all drafts, inline popover state, textarea entities, and branch
/// review state without any review fields or bridge in `crates/workbench`.
pub struct ReviewController {
    pub(crate) store: Rc<dyn AsyncReviewStore>,
    pub(crate) diff_host: Option<Rc<dyn WorkbenchDiffHost>>,
    pub(crate) settings: PluginSettingsScope,
    pub(crate) nav: Option<Rc<dyn ShellNavigator>>,
    pub(crate) can_append_flag: Rc<std::cell::Cell<bool>>,
    pub(crate) drafts: HashMap<String, ReviewDraft>,
    pub(crate) summary_input: Option<Entity<TextareaState>>,
    pub(crate) comment_input: Option<Entity<TextareaState>>,
    pub(crate) summary_subscription: Option<Subscription>,
    pub(crate) comment_subscription: Option<Subscription>,
    pub(crate) active_summary_key: Option<String>,
    pub(crate) pending: Option<CommentSelection>,
    pub(crate) pending_extra_snippets: Vec<ReviewCodeSnippet>,
    pub(crate) appending_snippet_target: Option<String>,
    pub(crate) active_popover: Option<ActiveReviewPopover>,
    pub(crate) pending_clear_comment_input: bool,
    pub(crate) pending_set_comment_input: Option<String>,
    pub(crate) pending_jump_popover: Option<ActiveReviewPopover>,
    pub(crate) pending_severity: ReviewSeverity,
    pub(crate) pending_category: ReviewCategory,
    pub(crate) editing_comment_id: Option<String>,
    pub(crate) editing_record_id: Option<String>,
    pub(crate) editing_record_created_at: Option<i64>,
    pub(crate) finish_popover_open: bool,
    pub(crate) comment_filter: ReviewCommentFilter,
    pub(crate) annotations_visible: bool,
    pub(crate) bookmark_advance: bool,
    pub(crate) panel_collapsed: bool,
    pub(crate) saving_review: bool,
    pub(crate) branch_context: Option<BranchReviewContext>,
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

pub fn join_safe_submodule_dir(root: &Path, submodule_path: Option<&str>) -> Option<PathBuf> {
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

pub(crate) fn to_plugin_side(side: DiffSide) -> DiffLineSide {
    match side {
        DiffSide::Original => DiffLineSide::Original,
        DiffSide::Modified => DiffLineSide::Modified,
    }
}

pub(crate) fn from_plugin_side(side: DiffLineSide) -> DiffSide {
    match side {
        DiffLineSide::Original => DiffSide::Original,
        DiffLineSide::Modified => DiffSide::Modified,
    }
}

impl ReviewController {
    pub fn new(
        store: Rc<dyn AsyncReviewStore>,
        diff_host: Option<Rc<dyn WorkbenchDiffHost>>,
        settings: PluginSettingsScope,
        nav: Option<Rc<dyn ShellNavigator>>,
        can_append_flag: Rc<std::cell::Cell<bool>>,
    ) -> Self {
        let annotations_visible = settings
            .get(SETTING_SHOW_GUTTER_ANNOTATIONS)
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let bookmark_advance = settings
            .get(SETTING_AUTO_UPDATE_BOOKMARK)
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        Self {
            store,
            diff_host,
            settings,
            nav,
            can_append_flag,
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
            annotations_visible,
            bookmark_advance,
            panel_collapsed: false,
            saving_review: false,
            branch_context: None,
        }
    }

    pub(crate) fn sync_can_append_flag(&self, cx: &App) {
        self.can_append_flag.set(self.can_append_snippet(cx));
    }

    pub(crate) fn notify_all(&self, cx: &mut Context<Self>) {
        self.sync_can_append_flag(cx);
        cx.notify();
        if let Some(host) = self.diff_host.as_ref() {
            host.notify_shell(cx);
        }
    }

    pub(crate) fn bundle_for_origin(
        &self,
        origin: &githunk_core::RepoOrigin,
    ) -> Option<Rc<githunk_backend::RepoServiceBundle>> {
        let router = self.diff_host.as_ref()?.router();
        router
            .resolve(origin)
            .or_else(|| router.resolve(&router.default_origin()))
    }

    pub fn review_context(&self, cx: &App) -> Option<ReviewContext> {
        let host = self.diff_host.as_ref()?;
        let diff = host.active_diff_context(cx)?;
        self.review_context_from_diff(diff)
    }

    pub(crate) fn review_context_from_diff(&self, diff: ActiveDiffContext) -> Option<ReviewContext> {
        let branch = self.branch_context.as_ref();
        match &diff.target {
            ActiveDiffTarget::CommitRange {
                base_oid: base,
                target_oid: target,
                ..
            } => {
                let base_oid = parse_oid_hex(base)?;
                let target_oid = parse_oid_hex(target)?;
                let pair = CommitPair::new(base_oid, target_oid);
                let branch_match = branch.filter(|b| {
                    b.common_dir == diff.common_dir
                        && b.target_oid == pair.target
                        && b.base_oid == pair.base
                });
                let key = draft_key_for_range(
                    &diff.repo_id,
                    diff.submodule_path.as_deref(),
                    base,
                    target,
                );
                Some(ReviewContext {
                    key,
                    repo_id: diff.repo_id.clone(),
                    submodule_path: diff.submodule_path.clone(),
                    common_dir: diff.common_dir.clone(),
                    work_dir: diff.work_dir.clone(),
                    repo_name: diff.repo_name.clone(),
                    target: ReviewTarget::CommitRange {
                        base_oid: base.clone(),
                        target_oid: target.clone(),
                        branch_name: branch_match.map(|b| b.branch_name.clone()),
                    },
                    pair: Some(pair),
                    commit_oid: None,
                    branch_ref: branch_match.map(|b| b.branch_ref.clone()),
                    base_branch: branch_match.and_then(|b| b.base_branch.clone()),
                    diff,
                })
            }
            ActiveDiffTarget::Commit { oid } => {
                let parsed = parse_oid_hex(oid)?;
                let key = draft_key_for_commit(&diff.repo_id, diff.submodule_path.as_deref(), oid);
                Some(ReviewContext {
                    key,
                    repo_id: diff.repo_id.clone(),
                    submodule_path: diff.submodule_path.clone(),
                    common_dir: diff.common_dir.clone(),
                    work_dir: diff.work_dir.clone(),
                    repo_name: diff.repo_name.clone(),
                    target: ReviewTarget::Commit { oid: oid.clone() },
                    pair: None,
                    commit_oid: Some(parsed),
                    branch_ref: None,
                    base_branch: None,
                    diff,
                })
            }
            _ => None,
        }
    }

    pub(crate) fn ensure_draft(&mut self, context: &ReviewContext) -> &mut ReviewDraft {
        self.drafts
            .entry(context.key.clone())
            .or_insert_with(|| new_draft(context))
    }

    pub fn clear_overlays(&mut self, cx: &mut Context<Self>) {
        self.active_popover = None;
        self.pending = None;
        self.pending_extra_snippets.clear();
        self.appending_snippet_target = None;
        self.editing_comment_id = None;
        self.finish_popover_open = false;
        self.pending_jump_popover = None;
        self.pending_clear_comment_input = false;
        self.pending_set_comment_input = None;
        self.notify_all(cx);
    }

    pub fn on_diff_view_cleared(&mut self, cx: &mut Context<Self>) {
        if self.active_popover.is_some() || self.pending_jump_popover.is_some() {
            self.active_popover = None;
            self.pending_jump_popover = None;
            self.notify_all(cx);
        }
    }

    pub fn on_setting_changed(
        &mut self,
        key: &str,
        value: &serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        match key {
            SETTING_SHOW_GUTTER_ANNOTATIONS => {
                if let Some(visible) = value.as_bool() {
                    self.annotations_visible = visible;
                    self.notify_all(cx);
                }
            }
            SETTING_AUTO_UPDATE_BOOKMARK => {
                if let Some(advance) = value.as_bool() {
                    self.bookmark_advance = advance;
                    self.notify_all(cx);
                }
            }
            _ => {}
        }
    }

    pub fn can_append_snippet(&self, cx: &App) -> bool {
        let Some(context) = self.review_context(cx) else {
            return false;
        };
        self.appending_snippet_target.is_some()
            || self.pending.is_some()
            || self.editing_comment_id.is_some()
            || self
                .drafts
                .get(&context.key)
                .is_some_and(|d| !d.comments.is_empty())
    }

    pub fn check_close_guard(
        &self,
        scope: &PluginCloseGuardScope,
        cx: &App,
    ) -> PluginCloseGuardReport {
        let active_key = self.review_context(cx).map(|c| c.key);
        let mut unsaved_draft_count = 0usize;
        let mut unsaved_item_count = 0usize;
        let mut matched_active_key = false;

        for (key, draft) in &self.drafts {
            let has_content = !draft.comments.is_empty() || !draft.summary.trim().is_empty();
            if !has_content {
                continue;
            }
            let affected = if scope.closing_all {
                true
            } else {
                scope.closing_repo_ids.iter().any(|id| id == &draft.repo_id)
            };
            if affected {
                unsaved_item_count += draft.comments.len();
                unsaved_draft_count += 1;
                if active_key.as_deref() == Some(key.as_str()) {
                    matched_active_key = true;
                }
            }
        }

        // Also count an uncommitted new comment typed in the popover.
        if (scope.closing_all || scope.closing_active_tab)
            && self.pending.is_some()
            && self.editing_comment_id.is_none()
            && let Some(input) = self.comment_input.as_ref()
            && !input.read(cx).value().trim().is_empty()
        {
            unsaved_item_count += 1;
            if !matched_active_key {
                unsaved_draft_count += 1;
            }
        }

        PluginCloseGuardReport {
            unsaved_draft_count,
            unsaved_item_count,
        }
    }

    pub fn on_close_guard_discarded(
        &mut self,
        scope: &PluginCloseGuardScope,
        cx: &mut Context<Self>,
    ) {
        if scope.closing_all {
            self.drafts.clear();
            self.active_summary_key = None;
            self.clear_overlays(cx);
            return;
        }
        self.drafts
            .retain(|_, draft| !scope.closing_repo_ids.iter().any(|id| id == &draft.repo_id));
        if self
            .active_summary_key
            .as_deref()
            .is_some_and(|key| !self.drafts.contains_key(key))
        {
            self.active_summary_key = None;
        }
        if scope.closing_active_tab {
            self.clear_overlays(cx);
        } else {
            self.notify_all(cx);
        }
    }

    pub fn panel_state(&self, cx: &App) -> Option<ReviewPanelState> {
        let context = self.review_context(cx)?;
        let summary_input = self.summary_input.clone()?;
        let draft = self.drafts.get(&context.key);
        let (blockers, majors, suggestions, notes) = match draft {
            Some(draft) => count_issues(&draft.comments),
            None => (0, 0, 0, 0),
        };
        let (can_advance_bookmark, bookmark_label) = self.bookmark_info(&context);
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
            bookmark_advance: self.bookmark_advance,
            bookmark_label,
            context_label,
            has_content: draft.is_some_and(|draft| {
                !draft.comments.is_empty() || !draft.summary.trim().is_empty()
            }),
            finish_popover_open: self.finish_popover_open,
            comment_filter: self.comment_filter,
            annotations_visible: self.annotations_visible,
            comments,
        })
    }

    pub(crate) fn bookmark_info(&self, context: &ReviewContext) -> (bool, Option<String>) {
        let Some(branch) = self.branch_context.as_ref() else {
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
        let label = rust_i18n::t!(
            "runtime.bookmark_advance",
            branch = branch.branch_name.clone(),
            oid = short[..7].to_string()
        )
        .into_owned();
        (true, Some(label))
    }

    pub(crate) fn ensure_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.summary_input.is_none() {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder(rust_i18n::t!("runtime.summary_placeholder").into_owned())
                    .soft_wrap(true)
            });
            let subscription = cx.subscribe(&input, |this, input, event, cx| {
                if let InputEvent::Change = event {
                    this.on_summary_changed(input.read(cx).value().to_string(), cx);
                }
            });
            self.summary_input = Some(input);
            self.summary_subscription = Some(subscription);
        }
        if self.comment_input.is_none() {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder(rust_i18n::t!("runtime.comment_placeholder").into_owned())
                    .soft_wrap(true)
            });
            let subscription = cx.subscribe(&input, |this, input, event, cx| {
                if let InputEvent::Change = event {
                    this.on_comment_input_changed(input.read(cx).value().to_string(), cx);
                }
            });
            self.comment_input = Some(input);
            self.comment_subscription = Some(subscription);
        }
    }

    pub(crate) fn on_comment_input_changed(&mut self, value: String, cx: &mut Context<Self>) {
        let Some(edit_id) = self.editing_comment_id.clone() else {
            return;
        };
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return;
        }
        let Some(context) = self.review_context(cx) else {
            return;
        };
        if let Some(draft) = self.drafts.get_mut(&context.key)
            && let Some(comment) = draft.comments.iter_mut().find(|item| item.id == edit_id)
            && comment.body != trimmed
        {
            comment.body = trimmed.to_owned();
            draft.updated_at = now_ts();
            self.notify_all(cx);
        }
    }

    pub(crate) fn on_summary_changed(&mut self, value: String, cx: &mut Context<Self>) {
        let Some(key) = self.active_summary_key.clone() else {
            return;
        };
        if let Some(draft) = self.drafts.get_mut(&key)
            && draft.summary != value
        {
            let prev_has_content = !draft.comments.is_empty() || !draft.summary.trim().is_empty();
            draft.summary = value;
            draft.updated_at = now_ts();
            let next_has_content = !draft.comments.is_empty() || !draft.summary.trim().is_empty();
            if next_has_content != prev_has_content {
                self.notify_all(cx);
            }
        }
    }

    pub fn sync_render_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_summary(window, cx);
        self.sync_pending_popover(window, cx);
        self.sync_can_append_flag(cx);
    }

    pub fn sync_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_inputs(window, cx);
        let Some(context) = self.review_context(cx) else {
            self.active_summary_key = None;
            return;
        };
        if self.active_summary_key.as_deref() == Some(context.key.as_str()) {
            return;
        }
        if let Some(previous) = self.active_summary_key.clone()
            && let Some(input) = self.summary_input.clone()
        {
            let value = input.read(cx).value().to_string();
            if let Some(draft) = self.drafts.get_mut(&previous)
                && draft.summary != value
            {
                draft.summary = value;
                draft.updated_at = now_ts();
            }
        }
        self.drafts
            .entry(context.key.clone())
            .or_insert_with(|| new_draft(&context));
        let summary = self
            .drafts
            .get(&context.key)
            .map(|draft| draft.summary.clone())
            .unwrap_or_default();
        if let Some(input) = self.summary_input.clone() {
            input.update(cx, |input, cx| input.set_value(summary, window, cx));
        }
        self.active_summary_key = Some(context.key);
    }

    pub fn set_verdict(&mut self, verdict: ReviewVerdict, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self.ensure_draft(&context);
        draft.verdict = Some(verdict);
        draft.updated_at = now_ts();
        self.notify_all(cx);
    }

    pub fn set_pending_severity(&mut self, severity: ReviewSeverity, cx: &mut Context<Self>) {
        self.pending_severity = severity;
        if let Some(edit_id) = self.editing_comment_id.clone()
            && let Some(context) = self.review_context(cx)
            && let Some(draft) = self.drafts.get_mut(&context.key)
            && let Some(comment) = draft.comments.iter_mut().find(|item| item.id == edit_id)
        {
            comment.severity = severity;
            draft.updated_at = now_ts();
        }
        self.notify_all(cx);
    }

    pub fn set_pending_category(&mut self, category: ReviewCategory, cx: &mut Context<Self>) {
        self.pending_category = category;
        if let Some(edit_id) = self.editing_comment_id.clone()
            && let Some(context) = self.review_context(cx)
            && let Some(draft) = self.drafts.get_mut(&context.key)
            && let Some(comment) = draft.comments.iter_mut().find(|item| item.id == edit_id)
        {
            comment.category = category;
            draft.updated_at = now_ts();
        }
        self.notify_all(cx);
    }

    pub fn toggle_bookmark_advance(&mut self, cx: &mut Context<Self>) {
        self.bookmark_advance = !self.bookmark_advance;
        self.settings.set(
            SETTING_AUTO_UPDATE_BOOKMARK,
            serde_json::Value::Bool(self.bookmark_advance),
        );
        if let Some(nav) = self.nav.as_ref() {
            nav.persist_plugin_settings(cx);
        }
        self.notify_all(cx);
    }

    pub fn set_finish_popover_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.finish_popover_open = open;
        self.notify_all(cx);
    }

    pub fn set_comment_filter(&mut self, filter: ReviewCommentFilter, cx: &mut Context<Self>) {
        self.comment_filter = filter;
        self.notify_all(cx);
    }

    pub fn toggle_annotations_visible(&mut self, cx: &mut Context<Self>) {
        self.annotations_visible = !self.annotations_visible;
        self.settings.set(
            SETTING_SHOW_GUTTER_ANNOTATIONS,
            serde_json::Value::Bool(self.annotations_visible),
        );
        if let Some(nav) = self.nav.as_ref() {
            nav.persist_plugin_settings(cx);
        }
        self.notify_all(cx);
    }

    pub fn toggle_panel_collapsed(&mut self, cx: &mut Context<Self>) {
        self.panel_collapsed = !self.panel_collapsed;
        self.notify_all(cx);
    }
}
