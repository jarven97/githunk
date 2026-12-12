use std::collections::HashMap;
use std::path::{Path, PathBuf};

use githunk_git_core::{
    CommitPair, default_review_base_branch, is_ancestor_oid, load_range_author_summary,
    merge_base_oid, oid_hex, scan_repo_line_stats_for_oids,
};
use githunk_review_ledger::{
    BranchReviewBookmark, LocalReviewStore, ReviewAuthorRef, ReviewCategory, ReviewComment,
    ReviewDraft, ReviewRecord, ReviewSeverity, ReviewSource, ReviewTarget, ReviewVerdict,
    draft_key_for_commit, draft_key_for_range, format_review_markdown, new_ledger_id,
    suggested_review_markdown_filename,
};
use githunk_review_model::{DiffRow, LineKind};
use gpui_kit::component::diff::{DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Focusable, Subscription, Window};

use super::GitHunk;
use crate::state::{Comparison, RepoTab};

/// Filter applied to the sidebar review comment navigator.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ReviewCommentFilter {
    #[default]
    All,
    Unresolved,
    Blockers,
    Majors,
}

/// The review target implied by the active tab selection.
#[derive(Clone, Debug)]
pub(crate) struct ReviewContext {
    pub(crate) key: String,
    pub(crate) common_dir: PathBuf,
    pub(crate) work_dir: PathBuf,
    pub(crate) repo_name: String,
    pub(crate) target: ReviewTarget,
    pub(crate) pair: Option<CommitPair>,
    pub(crate) commit_oid: Option<[u8; 20]>,
    pub(crate) branch_ref: Option<String>,
    pub(crate) base_branch: Option<String>,
}

/// Which view is currently open in a floating review gutter popover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReviewPopoverMode {
    View,
    Compose,
}

/// Active floating review popover anchored to a specific source line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveReviewPopover {
    pub(crate) anchor: DiffLinePosition,
    pub(crate) mode: ReviewPopoverMode,
}

/// A diff selection the user triggered a comment on.
#[derive(Clone, Debug)]
pub(crate) struct CommentSelection {
    pub(crate) path: String,
    pub(crate) side: Option<String>,
    pub(crate) start_line: Option<u32>,
    pub(crate) end_line: Option<u32>,
}

/// Set by the sidebar when a branch incremental review is opened.
#[derive(Clone, Debug)]
pub(crate) struct BranchReviewContext {
    pub(crate) common_dir: PathBuf,
    pub(crate) branch_ref: String,
    pub(crate) branch_name: String,
    pub(crate) base_branch: Option<String>,
    pub(crate) base_oid: [u8; 20],
    pub(crate) target_oid: [u8; 20],
}

/// Snapshot the inspector review bar and top banner render from.
#[allow(dead_code)]
pub(crate) struct ReviewPanelState {
    pub(crate) verdict: ReviewVerdict,
    pub(crate) summary_input: Entity<TextareaState>,
    pub(crate) comment_input: Entity<TextareaState>,
    pub(crate) pending_label: Option<String>,
    pub(crate) pending_in_popover: bool,
    pub(crate) add_target_label: Option<String>,
    pub(crate) pending_severity: ReviewSeverity,
    pub(crate) pending_category: ReviewCategory,
    pub(crate) blockers: usize,
    pub(crate) majors: usize,
    pub(crate) suggestions: usize,
    pub(crate) notes: usize,
    pub(crate) reviewed_files: u32,
    pub(crate) total_files: u32,
    pub(crate) can_advance_bookmark: bool,
    pub(crate) bookmark_advance: bool,
    pub(crate) bookmark_label: Option<String>,
    pub(crate) context_label: Option<String>,
    pub(crate) has_content: bool,
    pub(crate) is_editing_record: bool,
    pub(crate) update_existing_record: bool,
    pub(crate) is_editing_comment: bool,
    pub(crate) finish_popover_open: bool,
    pub(crate) comment_filter: ReviewCommentFilter,
    pub(crate) annotations_visible: bool,
    pub(crate) comments: Vec<ReviewComment>,
}

pub(crate) struct ReviewWorkspace {
    pub(crate) store: LocalReviewStore,
    pub(crate) drafts: HashMap<String, ReviewDraft>,
    pub(crate) summary_input: Option<Entity<TextareaState>>,
    pub(crate) comment_input: Option<Entity<TextareaState>>,
    pub(crate) summary_subscription: Option<Subscription>,
    pub(crate) active_summary_key: Option<String>,
    pub(crate) pending: Option<CommentSelection>,
    pub(crate) active_popover: Option<ActiveReviewPopover>,
    pub(crate) pending_clear_comment_input: bool,
    pub(crate) pending_set_comment_input: Option<String>,
    pub(crate) pending_jump_popover: Option<ActiveReviewPopover>,
    pub(crate) pending_severity: ReviewSeverity,
    pub(crate) pending_category: ReviewCategory,
    pub(crate) editing_comment_id: Option<String>,
    pub(crate) editing_record_id: Option<String>,
    pub(crate) editing_record_created_at: Option<i64>,
    pub(crate) update_existing_record: bool,
    pub(crate) finish_popover_open: bool,
    pub(crate) comment_filter: ReviewCommentFilter,
    pub(crate) annotations_visible: bool,
    pub(crate) bookmark_advance: bool,
    pub(crate) branch_context: Option<BranchReviewContext>,
}

impl ReviewWorkspace {
    pub(crate) fn new(reviews_dir: PathBuf) -> Self {
        Self {
            store: LocalReviewStore::new(reviews_dir),
            drafts: HashMap::new(),
            summary_input: None,
            comment_input: None,
            summary_subscription: None,
            active_summary_key: None,
            pending: None,
            active_popover: None,
            pending_clear_comment_input: false,
            pending_set_comment_input: None,
            pending_jump_popover: None,
            pending_severity: ReviewSeverity::Suggestion,
            pending_category: ReviewCategory::General,
            editing_comment_id: None,
            editing_record_id: None,
            editing_record_created_at: None,
            update_existing_record: true,
            finish_popover_open: false,
            comment_filter: ReviewCommentFilter::All,
            annotations_visible: true,
            bookmark_advance: true,
            branch_context: None,
        }
    }
}

pub(crate) fn verdict_label(verdict: ReviewVerdict) -> String {
    match verdict {
        ReviewVerdict::Approved => crate::t!("review.verdict.approved").to_string(),
        ReviewVerdict::Commented => crate::t!("review.verdict.commented").to_string(),
        ReviewVerdict::ChangesRequested => {
            crate::t!("review.verdict.changes_requested").to_string()
        }
    }
}

pub(crate) fn severity_label(severity: ReviewSeverity) -> String {
    match severity {
        ReviewSeverity::Blocker => crate::t!("review.severity.blocker").to_string(),
        ReviewSeverity::Major => crate::t!("review.severity.major").to_string(),
        ReviewSeverity::Suggestion => crate::t!("review.severity.suggestion").to_string(),
        ReviewSeverity::Note => crate::t!("review.severity.note").to_string(),
    }
}

pub(crate) fn category_label(category: ReviewCategory) -> String {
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

impl GitHunk {
    pub(crate) fn review_context(&self, cx: &App) -> Option<ReviewContext> {
        let tab = self.active_tab()?;
        let branch = self.review.branch_context.as_ref();
        Self::review_context_for_tab(&tab, branch, cx)
    }

    fn review_context_for_tab(
        tab: &Entity<RepoTab>,
        branch: Option<&BranchReviewContext>,
        cx: &App,
    ) -> Option<ReviewContext> {
        let tab_ref = tab.read(cx);
        let snapshot = tab_ref.snapshot.as_ref()?;
        let context = &snapshot.context;
        let common_dir = context.common_dir.clone();
        let work_dir = context.work_dir.clone();
        let repo_name = work_dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| work_dir.display().to_string());

        if let Some(pair) = tab_ref.comparison_pair() {
            let branch_match = branch.filter(|branch| {
                branch.common_dir == common_dir
                    && branch.target_oid == pair.target
                    && branch.base_oid == pair.base
            });
            let key =
                draft_key_for_range(&common_dir, &oid_hex(&pair.base), &oid_hex(&pair.target));
            return Some(ReviewContext {
                key,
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
        let key = draft_key_for_commit(&common_dir, &oid_hex(&oid));
        Some(ReviewContext {
            key,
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

    fn review_ensure_draft(&mut self, context: &ReviewContext) -> &mut ReviewDraft {
        if !self.review.drafts.contains_key(&context.key) {
            let draft = self
                .review
                .store
                .load_draft(&context.key)
                .ok()
                .flatten()
                .unwrap_or_else(|| new_draft(context));
            self.review.drafts.insert(context.key.clone(), draft);
        }
        self.review.drafts.get_mut(&context.key).expect("draft")
    }

    pub(crate) fn review_panel_state(&self, cx: &App) -> Option<ReviewPanelState> {
        let context = self.review_context(cx)?;
        let summary_input = self.review.summary_input.clone()?;
        let comment_input = self.review.comment_input.clone()?;
        let draft = self.review.drafts.get(&context.key);
        let (blockers, majors, suggestions, notes) = match draft {
            Some(draft) => count_issues(&draft.comments),
            None => (0, 0, 0, 0),
        };
        let (reviewed_files, total_files) = self.review_progress(&context, cx);
        let pending_label = self.review.pending.as_ref().map(|pending| {
            let range = match (pending.start_line, pending.end_line) {
                (Some(start), Some(end)) if end > start => format!("L{start}–L{end}"),
                (Some(start), _) => format!("L{start}"),
                _ => crate::t!("review.comment_file_level").to_string(),
            };
            format!("{} · {range}", pending.path)
        });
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
                ReviewTarget::PullRequest { number, title, .. } => Some(format!("#{number} {title}")),
            });
        let comments = draft
            .map(|draft| draft.comments.clone())
            .unwrap_or_default();
        Some(ReviewPanelState {
            verdict: draft
                .and_then(|draft| draft.verdict)
                .unwrap_or_else(|| smart_default_verdict(&comments)),
            summary_input,
            comment_input,
            pending_label,
            pending_in_popover: self.review.active_popover.is_some(),
            add_target_label: self.review_add_target_label(cx),
            pending_severity: self.review.pending_severity,
            pending_category: self.review.pending_category,
            blockers,
            majors,
            suggestions,
            notes,
            reviewed_files,
            total_files,
            can_advance_bookmark,
            bookmark_advance: self.review.bookmark_advance,
            bookmark_label,
            context_label,
            has_content: draft.is_some_and(|draft| {
                !draft.comments.is_empty() || !draft.summary.trim().is_empty()
            }),
            is_editing_record: self.review.editing_record_id.is_some(),
            update_existing_record: self.review.update_existing_record,
            is_editing_comment: self.review.editing_comment_id.is_some(),
            finish_popover_open: self.review.finish_popover_open,
            comment_filter: self.review.comment_filter,
            annotations_visible: self.review.annotations_visible,
            comments,
        })
    }

    fn review_progress(&self, context: &ReviewContext, cx: &App) -> (u32, u32) {
        let Some(tab) = self.active_tab() else {
            return (0, 0);
        };
        let tab_ref = tab.read(cx);
        let files: Vec<PathBuf> = if let Some(pair) = context.pair {
            tab_ref
                .comparison_files(Comparison::Commits(pair))
                .map(|files| files.iter().map(|file| file.path.clone()).collect())
                .unwrap_or_default()
        } else if let Some(oid) = context.commit_oid {
            tab_ref
                .commit_files(oid)
                .map(|files| files.iter().map(|file| file.path.clone()).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let total = files.len() as u32;
        let reviewed = files.iter().filter(|path| tab_ref.is_viewed(path)).count() as u32;
        (reviewed, total)
    }

    fn review_bookmark_info(&self, context: &ReviewContext) -> (bool, Option<String>) {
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

    fn ensure_review_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            self.review.comment_input = Some(input);
        }
    }

    fn on_review_summary_changed(&mut self, value: String, cx: &mut Context<Self>) {
        let Some(key) = self.review.active_summary_key.clone() else {
            return;
        };
        if let Some(draft) = self.review.drafts.get_mut(&key)
            && draft.summary != value
        {
            draft.summary = value;
            draft.updated_at = now_ts();
            cx.notify();
        }
    }

    /// Keeps the summary input bound to the active review target.
    pub(crate) fn sync_review_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        if !self.review.drafts.contains_key(&context.key) {
            let draft = self
                .review
                .store
                .load_draft(&context.key)
                .ok()
                .flatten()
                .unwrap_or_else(|| new_draft(&context));
            self.review.drafts.insert(context.key.clone(), draft);
        }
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

    pub(crate) fn set_review_verdict(&mut self, verdict: ReviewVerdict, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self.review_ensure_draft(&context);
        draft.verdict = Some(verdict);
        draft.updated_at = now_ts();
        self.persist_active_draft(cx);
        cx.notify();
    }

    pub(crate) fn set_pending_severity(
        &mut self,
        severity: ReviewSeverity,
        cx: &mut Context<Self>,
    ) {
        self.review.pending_severity = severity;
        cx.notify();
    }

    pub(crate) fn set_pending_category(
        &mut self,
        category: ReviewCategory,
        cx: &mut Context<Self>,
    ) {
        self.review.pending_category = category;
        cx.notify();
    }

    pub(crate) fn toggle_bookmark_advance(&mut self, cx: &mut Context<Self>) {
        self.review.bookmark_advance = !self.review.bookmark_advance;
        cx.notify();
    }

    #[allow(dead_code)]
    pub(crate) fn toggle_update_existing_record(&mut self, cx: &mut Context<Self>) {
        self.review.update_existing_record = !self.review.update_existing_record;
        cx.notify();
    }

    #[allow(dead_code)]
    pub(crate) fn set_finish_popover_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.review.finish_popover_open = open;
        cx.notify();
    }

    #[allow(dead_code)]
    pub(crate) fn set_comment_filter(
        &mut self,
        filter: ReviewCommentFilter,
        cx: &mut Context<Self>,
    ) {
        self.review.comment_filter = filter;
        cx.notify();
    }

    pub(crate) fn toggle_annotations_visible(&mut self, cx: &mut Context<Self>) {
        self.review.annotations_visible = !self.review.annotations_visible;
        cx.notify();
    }

    pub(crate) fn review_add_target_label(&self, cx: &App) -> Option<String> {
        let active_path = self.active_code_file_path(cx)?;
        if !self.file_tree_diff.diff_blame_enabled
            && let Some(diff_state) = self.peek_active_diff_state(cx)
            && let Some(range) = diff_state.read(cx).selected_lines()
            && range.path().as_str() == active_path
        {
            let start = range.start().min(range.end());
            let end = range.start().max(range.end());
            return Some(if end > start {
                format!("L{start}–L{end}")
            } else {
                format!("L{start}")
            });
        }
        self.active_code_cursor(cx)
            .filter(|cursor| cursor.path().as_str() == active_path)
            .map(|cursor| format!("L{}", cursor.line()))
    }

    pub(crate) fn sync_pending_review_popover(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review.active_popover.is_some() || self.review.pending.is_some() {
            self.ensure_review_inputs(window, cx);
            if std::mem::take(&mut self.review.pending_clear_comment_input)
                && let Some(input) = self.review.comment_input.clone()
            {
                input.update(cx, |input, cx| input.set_value("", window, cx));
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
            if let Some(text) = self.review.pending_set_comment_input.take()
                && let Some(input) = self.review.comment_input.clone()
            {
                input.update(cx, |input, cx| input.set_value(text, window, cx));
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
        } else {
            self.review.pending_clear_comment_input = false;
            self.review.pending_set_comment_input = None;
        }

        if let Some(jump) = self.review.pending_jump_popover.clone()
            && self.active_code_file_path(cx).as_deref() == Some(jump.anchor.path().as_str())
        {
            if self.file_tree_diff.diff_blame_enabled {
                if let Some(key) = self.active_blame_key(cx)
                    && let Some(super::BlameCacheEntry::Loaded(file_blame)) =
                        self.file_tree_diff.blame_cache.peek(&key).cloned()
                    && !file_blame.is_empty()
                {
                    let line_ix = jump
                        .anchor
                        .line()
                        .saturating_sub(1)
                        .min(file_blame.lines.len() - 1);
                    self.file_tree_diff
                        .blame_scroll
                        .scroll_to_item(line_ix, gpui_kit::ScrollStrategy::Center);
                    self.set_code_cursor(jump.anchor.clone(), cx);
                    self.review.active_popover = Some(jump);
                    self.review.pending_jump_popover = None;
                }
            } else if let Some(diff_state) = self.peek_active_diff_state(cx)
                && diff_state.read(cx).has_line(&jump.anchor)
            {
                let anchor = jump.anchor.clone();
                diff_state.update(cx, |state, cx| state.scroll_to_line(anchor, cx));
                self.set_code_cursor(jump.anchor.clone(), cx);
                self.review.active_popover = Some(jump);
                self.review.pending_jump_popover = None;
            }
        }
    }

    pub(crate) fn open_review_popover(
        &mut self,
        anchor: DiffLinePosition,
        mode: ReviewPopoverMode,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if mode == ReviewPopoverMode::View {
            self.review.pending = None;
            self.review.editing_comment_id = None;
        }
        self.review.active_popover = Some(ActiveReviewPopover { anchor, mode });
        cx.notify();
    }

    pub(crate) fn close_review_popover(&mut self, cx: &mut Context<Self>) {
        self.review.active_popover = None;
        self.review.pending = None;
        self.review.editing_comment_id = None;
        self.review.pending_clear_comment_input = false;
        self.review.pending_set_comment_input = None;
        self.review.pending_jump_popover = None;
        if let Some(diff_state) = self.peek_active_diff_state(cx) {
            diff_state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        }
        cx.notify();
    }

    pub(crate) fn toggle_review_gutter_popover(
        &mut self,
        pos: DiffLinePosition,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.set_code_cursor(pos.clone(), cx);
            self.open_review_popover(pos, ReviewPopoverMode::View, window, cx);
        } else if self
            .review
            .active_popover
            .as_ref()
            .is_some_and(|active| active.anchor == pos)
        {
            self.close_review_popover(cx);
        }
    }

    pub(crate) fn begin_review_comment_from_drag(
        &mut self,
        range: &DiffLineRange,
        cx: &mut Context<Self>,
    ) {
        if self.review_context(cx).is_none() {
            return;
        }
        let path = range.path().to_string();
        let (side, start, end) = if range.side() == range.end_side() {
            let start = range.start().min(range.end()).max(1);
            let end = range.start().max(range.end()).max(start);
            (range.side(), start, end)
        } else {
            let end = range.end().max(1);
            let end_side = range.end_side();
            let (mut min_line, mut max_line) = (end, end);
            if let Some(diff_state) = self.peek_active_diff_state(cx)
                && let Some(file) = diff_state.read(cx).files().iter().find(|f| f.path() == range.path())
            {
                let mut inside = false;
                for (pos, _) in file.source_lines() {
                    let is_start = pos.side() == range.side() && pos.line() == range.start();
                    let is_end = pos.side() == end_side && pos.line() == end;
                    if is_start || is_end {
                        inside = !inside;
                        if pos.side() == end_side {
                            min_line = min_line.min(pos.line());
                            max_line = max_line.max(pos.line());
                        }
                        if !inside {
                            break;
                        }
                    } else if inside && pos.side() == end_side {
                        min_line = min_line.min(pos.line());
                        max_line = max_line.max(pos.line());
                    }
                }
            }
            (end_side, min_line, max_line.max(min_line))
        };
        let side_str = match side {
            DiffSide::Original => "original",
            DiffSide::Modified => "modified",
        };
        self.review.pending = Some(CommentSelection {
            path: path.clone(),
            side: Some(side_str.to_string()),
            start_line: Some(start as u32),
            end_line: Some(end as u32),
        });
        self.review.editing_comment_id = None;
        self.review.pending_severity = ReviewSeverity::Suggestion;
        self.review.pending_category = ReviewCategory::General;
        let anchor = DiffLinePosition::new(path, side, end);
        self.set_code_cursor(anchor.clone(), cx);
        self.review.active_popover = Some(ActiveReviewPopover {
            anchor,
            mode: ReviewPopoverMode::Compose,
        });
        self.review.pending_clear_comment_input = true;
        self.review.pending_set_comment_input = None;
        cx.notify();
    }

    pub(crate) fn begin_review_comment_from_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        if let Some(active_path) = self.active_code_file_path(cx) {
            if !self.file_tree_diff.diff_blame_enabled
                && let Some(diff_state) = self.peek_active_diff_state(cx)
                && let Some(range) = diff_state.read(cx).selected_lines()
                && range.path().as_str() == active_path
            {
                self.begin_review_comment_from_drag(&range, cx);
                self.sync_pending_review_popover(window, cx);
                return;
            }
            if let Some(cursor) = self
                .active_code_cursor(cx)
                .filter(|cursor| cursor.path().as_str() == active_path)
            {
                let side_str = match cursor.side() {
                    DiffSide::Original => "original",
                    DiffSide::Modified => "modified",
                };
                self.begin_review_comment(
                    CommentSelection {
                        path: cursor.path().to_string(),
                        side: Some(side_str.to_string()),
                        start_line: Some(cursor.line() as u32),
                        end_line: Some(cursor.line() as u32),
                    },
                    window,
                    cx,
                );
                return;
            }
            if self.file_tree_diff.diff_blame_enabled {
                let first_pos = DiffLinePosition::new(active_path.clone(), DiffSide::Modified, 1);
                self.set_code_cursor(first_pos, cx);
                self.begin_review_comment(
                    CommentSelection {
                        path: active_path,
                        side: Some("modified".to_string()),
                        start_line: Some(1),
                        end_line: Some(1),
                    },
                    window,
                    cx,
                );
                return;
            }
            if let Some(diff_state) = self.peek_active_diff_state(cx)
                && let Some(first_pos) = diff_state
                    .read(cx)
                    .files()
                    .iter()
                    .find(|f| f.path().as_str() == active_path)
                    .and_then(|f| f.source_lines().next().map(|(pos, _)| pos))
            {
                let side_str = match first_pos.side() {
                    DiffSide::Original => "original",
                    DiffSide::Modified => "modified",
                };
                self.set_code_cursor(first_pos.clone(), cx);
                self.begin_review_comment(
                    CommentSelection {
                        path: active_path,
                        side: Some(side_str.to_string()),
                        start_line: Some(first_pos.line() as u32),
                        end_line: Some(first_pos.line() as u32),
                    },
                    window,
                    cx,
                );
                return;
            }
        }
        let fallback_path = self.active_tab().and_then(|tab| {
            let tab_ref = tab.read(cx);
            tab_ref
                .active_diff_target()
                .map(|t| t.path().display().to_string())
                .or_else(|| {
                    if context.pair.is_some() {
                        tab_ref
                            .comparison_target()
                            .and_then(|target| tab_ref.comparison_files(target))
                            .and_then(|files| files.first())
                            .map(|f| f.path.display().to_string())
                    } else if let Some(oid) = context.commit_oid {
                        tab_ref
                            .commit_files(oid)
                            .and_then(|files| files.first())
                            .map(|f| f.path.display().to_string())
                    } else {
                        None
                    }
                })
        });
        let Some(path) = fallback_path else {
            return;
        };
        self.begin_review_comment(
            CommentSelection {
                path,
                side: None,
                start_line: None,
                end_line: None,
            },
            window,
            cx,
        );
    }

    pub(crate) fn jump_to_review_comment(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let Some(comment) = self
            .review
            .drafts
            .get(&context.key)
            .and_then(|draft| draft.comments.iter().find(|item| item.id == id))
            .cloned()
        else {
            return;
        };
        let target = PathBuf::from(&comment.path);
        if self.active_code_file_path(cx).as_deref() != Some(comment.path.as_str()) {
            if context.pair.is_some() {
                self.select_comparison_path(target, cx);
            } else {
                self.select_commit_path(target, cx);
            }
        }
        if let Some(start_line) = comment.start_line {
            let side = match comment.side.as_deref() {
                Some("original") => DiffSide::Original,
                _ => DiffSide::Modified,
            };
            let anchor = DiffLinePosition::new(comment.path, side, start_line.max(1) as usize);
            self.review.pending = None;
            self.review.editing_comment_id = None;
            self.review.pending_jump_popover = Some(ActiveReviewPopover {
                anchor,
                mode: ReviewPopoverMode::View,
            });
            self.sync_pending_review_popover(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn begin_review_comment(
        &mut self,
        selection: CommentSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review_context(cx).is_none() {
            return;
        }
        self.ensure_review_inputs(window, cx);
        let popover = selection.start_line.map(|start| {
            let side = match selection.side.as_deref() {
                Some("original") => DiffSide::Original,
                _ => DiffSide::Modified,
            };
            let end = selection.end_line.unwrap_or(start).max(start).max(1) as usize;
            ActiveReviewPopover {
                anchor: DiffLinePosition::new(selection.path.clone(), side, end),
                mode: ReviewPopoverMode::Compose,
            }
        });
        self.review.pending = Some(selection);
        self.review.editing_comment_id = None;
        self.review.pending_severity = ReviewSeverity::Suggestion;
        self.review.pending_category = ReviewCategory::General;
        self.review.active_popover = popover.clone();
        self.review.pending_clear_comment_input = false;
        self.review.pending_set_comment_input = None;
        if let Some(pop) = popover {
            self.set_code_cursor(pop.anchor, cx);
        }
        if let Some(input) = self.review.comment_input.clone() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
            input.read(cx).focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    #[allow(dead_code)]
    pub(crate) fn begin_edit_review_comment(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let Some(existing) = self
            .review
            .drafts
            .get(&context.key)
            .and_then(|draft| draft.comments.iter().find(|comment| comment.id == id))
            .cloned()
        else {
            return;
        };
        let switched_file =
            self.active_code_file_path(cx).as_deref() != Some(existing.path.as_str());
        if switched_file && existing.start_line.is_some() {
            let target = PathBuf::from(&existing.path);
            if context.pair.is_some() {
                self.select_comparison_path(target, cx);
            } else {
                self.select_commit_path(target, cx);
            }
        }
        self.ensure_review_inputs(window, cx);
        self.review.pending = Some(CommentSelection {
            path: existing.path.clone(),
            side: existing.side.clone(),
            start_line: existing.start_line,
            end_line: existing.end_line,
        });
        self.review.editing_comment_id = Some(existing.id);
        self.review.pending_severity = existing.severity;
        self.review.pending_category = existing.category;
        if let Some(start) = existing.start_line {
            let side = match existing.side.as_deref() {
                Some("original") => DiffSide::Original,
                _ => DiffSide::Modified,
            };
            let end = existing.end_line.unwrap_or(start).max(start).max(1) as usize;
            let anchor = DiffLinePosition::new(existing.path, side, end);
            let popover = ActiveReviewPopover {
                anchor,
                mode: ReviewPopoverMode::Compose,
            };
            if switched_file {
                self.review.pending_jump_popover = Some(popover);
            } else {
                self.review.active_popover = Some(popover);
            }
            self.review.pending_set_comment_input = Some(existing.body);
            self.review.pending_clear_comment_input = false;
            self.sync_pending_review_popover(window, cx);
        } else {
            self.review.active_popover = None;
            if let Some(input) = self.review.comment_input.clone() {
                input.update(cx, |input, cx| input.set_value(existing.body, window, cx));
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn cancel_review_comment(&mut self, cx: &mut Context<Self>) {
        self.review.pending = None;
        self.review.editing_comment_id = None;
        self.review.active_popover = None;
        self.review.pending_clear_comment_input = false;
        self.review.pending_set_comment_input = None;
        if let Some(diff_state) = self.peek_active_diff_state(cx) {
            diff_state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        }
        cx.notify();
    }

    pub(crate) fn save_review_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.review.pending.clone() else {
            return;
        };
        let body = self
            .review
            .comment_input
            .clone()
            .map(|input| input.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if body.is_empty() {
            if let Some(input) = self.review.comment_input.clone() {
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
            return;
        }
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let severity = self.review.pending_severity;
        let category = self.review.pending_category;
        if let Some(edit_id) = self.review.editing_comment_id.take() {
            let draft = self.review_ensure_draft(&context);
            if let Some(comment) = draft.comments.iter_mut().find(|item| item.id == edit_id) {
                comment.body = body;
                comment.severity = severity;
                comment.category = category;
            }
            draft.updated_at = now_ts();
        } else {
            let code_excerpt = self.capture_code_excerpt(&pending, cx);
            let target_author = self.resolve_comment_target_author(&context, cx);
            let comment = ReviewComment {
                id: new_ledger_id(),
                path: pending.path,
                side: pending.side,
                start_line: pending.start_line,
                end_line: pending.end_line,
                severity,
                category,
                body,
                code_excerpt,
                target_author,
                resolved: false,
                created_at: now_ts(),
            };
            let draft = self.review_ensure_draft(&context);
            draft.comments.push(comment);
            draft.updated_at = now_ts();
        }
        self.review.pending = None;
        self.review.active_popover = None;
        self.review.pending_clear_comment_input = false;
        self.review.pending_set_comment_input = None;
        self.review.annotations_visible = true;
        if let Some(diff_state) = self.peek_active_diff_state(cx) {
            diff_state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        }
        if let Some(input) = self.review.comment_input.clone() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.persist_active_draft(cx);
        cx.notify();
    }

    #[allow(dead_code)]
    pub(crate) fn toggle_review_comment_resolved(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        if let Some(draft) = self.review.drafts.get_mut(&context.key)
            && let Some(comment) = draft.comments.iter_mut().find(|item| item.id == id)
        {
            comment.resolved = !comment.resolved;
            draft.updated_at = now_ts();
        }
        self.persist_active_draft(cx);
        cx.notify();
    }

    pub(crate) fn delete_review_comment(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        if self.review.editing_comment_id.as_deref() == Some(id.as_str()) {
            self.review.editing_comment_id = None;
            self.review.pending = None;
            self.review.active_popover = None;
        }
        if let Some(draft) = self.review.drafts.get_mut(&context.key) {
            draft.comments.retain(|comment| comment.id != id);
            draft.updated_at = now_ts();
            if let Some(active) = self.review.active_popover.as_ref()
                && active.mode == ReviewPopoverMode::View
            {
                let anchor_side = match active.anchor.side() {
                    DiffSide::Original => "original",
                    DiffSide::Modified => "modified",
                };
                let anchor_line = active.anchor.line() as u32;
                let still_covered = draft.comments.iter().any(|c| {
                    if c.path != active.anchor.path().as_str() {
                        return false;
                    }
                    let c_side = match c.side.as_deref() {
                        Some("original") => "original",
                        _ => "modified",
                    };
                    if c_side != anchor_side {
                        return false;
                    }
                    let Some(start) = c.start_line else {
                        return false;
                    };
                    let end = c.end_line.unwrap_or(start).max(start);
                    anchor_line >= start && anchor_line <= end
                });
                if !still_covered {
                    self.review.active_popover = None;
                }
            }
        }
        self.persist_active_draft(cx);
        cx.notify();
    }

    fn capture_code_excerpt(&self, selection: &CommentSelection, cx: &App) -> Option<String> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let diff = tab_ref
            .comparison_diff()
            .filter(|diff| diff.path == Path::new(&selection.path))
            .or_else(|| {
                tab_ref
                    .diff()
                    .filter(|diff| diff.path == Path::new(&selection.path))
            })?;
        extract_code_excerpt_from_rows(
            &diff.rows,
            selection.side.as_deref(),
            selection.start_line,
            selection.end_line,
        )
    }

    fn resolve_comment_target_author(
        &self,
        context: &ReviewContext,
        cx: &App,
    ) -> Option<ReviewAuthorRef> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let oid = context
            .commit_oid
            .or_else(|| context.pair.map(|pair| pair.target))?;
        tab_ref.commit_by_oid(oid).map(|commit| ReviewAuthorRef {
            name: commit.author_name.to_string(),
            email: commit.author_email.to_string(),
        })
    }

    fn persist_active_draft(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.review.active_summary_key.clone() else {
            return;
        };
        if let Some(input) = self.review.summary_input.clone()
            && let Some(draft) = self.review.drafts.get_mut(&key)
        {
            let value = input.read(cx).value().to_string();
            if draft.summary != value {
                draft.summary = value;
                draft.updated_at = now_ts();
            }
        }
        if let Some(draft) = self.review.drafts.get(&key).cloned()
            && let Err(error) = self.review.store.save_draft(&draft)
        {
            crate::app_log::warn("review", "save-draft", error.to_string());
        }
    }

    pub(crate) fn copy_review_markdown(&mut self, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let record = self.build_record(&context, &draft, cx);
        let markdown = format_review_markdown(&record);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(markdown));
        crate::app_log::info("review", "copy-markdown", record.repo_name);
    }

    pub(crate) fn preview_review_markdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let record = self.build_record(&context, &draft, cx);
        let markdown = format_review_markdown(&record);
        let filename = suggested_review_markdown_filename(&record);
        open_markdown_preview_dialog(record.repo_name, filename, markdown, window, cx);
    }

    pub(crate) fn export_review_markdown_file(&mut self, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let record = self.build_record(&context, &draft, cx);
        let markdown = format_review_markdown(&record);
        let filename = suggested_review_markdown_filename(&record);
        export_markdown_bytes_to_downloads(filename, markdown.into_bytes(), cx);
    }

    pub(crate) fn restore_review_record(
        &mut self,
        record: &ReviewRecord,
        first_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let common_dir = match tab.read(cx).snapshot.as_ref() {
            Some(snapshot) => snapshot.context.common_dir.clone(),
            None => record.repo_common_dir.clone(),
        };

        tab.update(cx, |tab, cx| {
            tab.clear_commit_selection();
            if !record.viewed_files.is_empty() {
                tab.set_viewed_paths(record.viewed_files.iter().map(PathBuf::from));
            }
            cx.notify();
        });

        let mut is_range = false;
        match &record.target {
            ReviewTarget::Commit { oid } => {
                self.review.branch_context = None;
                if let Some(parsed) = parse_oid_hex(oid) {
                    self.select_commit_for_comparison(parsed, cx);
                }
            }
            ReviewTarget::CommitRange {
                base_oid,
                target_oid,
                branch_name,
            } => {
                if let (Some(base), Some(target)) =
                    (parse_oid_hex(base_oid), parse_oid_hex(target_oid))
                {
                    is_range = true;
                    self.review.branch_context = branch_name.as_ref().map(|branch| {
                        BranchReviewContext {
                            common_dir: common_dir.clone(),
                            branch_ref: format!("refs/heads/{branch}"),
                            branch_name: branch.clone(),
                            base_branch: None,
                            base_oid: base,
                            target_oid: target,
                        }
                    });
                    self.select_commit_for_comparison(base, cx);
                    self.select_commit_for_comparison(target, cx);
                }
            }
            ReviewTarget::PullRequest { head_oid, .. } => {
                self.review.branch_context = None;
                if let Some(parsed) = parse_oid_hex(head_oid) {
                    self.select_commit_for_comparison(parsed, cx);
                }
            }
        }

        let Some(context) = self.review_context(cx) else {
            return;
        };
        let viewed_files: HashMap<String, String> = record
            .viewed_files
            .iter()
            .map(|path| (path.clone(), String::new()))
            .collect();
        let restored_draft = ReviewDraft {
            key: context.key.clone(),
            repo_common_dir: context.common_dir.clone(),
            repo_name: context.repo_name.clone(),
            target: context.target.clone(),
            viewed_files,
            comments: record.comments.clone(),
            summary: record.summary.clone(),
            selected_reviewees: record.reviewees.clone(),
            verdict: Some(record.verdict),
            updated_at: record.updated_at,
        };
        self.review.drafts.insert(context.key.clone(), restored_draft);
        self.review.editing_record_id = Some(record.id.clone());
        self.review.editing_record_created_at = Some(record.created_at);
        self.review.update_existing_record = true;
        self.review.active_summary_key = None;
        self.review.pending = None;
        self.review.editing_comment_id = None;
        self.commit_box_collapsed = false;

        let target_file = first_path
            .or_else(|| record.comments.first().map(|comment| PathBuf::from(&comment.path)));
        if let Some(path) = target_file {
            if is_range {
                self.select_comparison_path(path, cx);
            } else {
                self.select_commit_path(path, cx);
            }
        }

        crate::app_log::info(
            "review",
            "restore-record",
            format!("{} ({} comments)", record.id, record.comments.len()),
        );
        cx.notify();
    }

    pub(crate) fn save_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let record = self.build_record(&context, &draft, cx);
        if let Err(error) = self.review.store.save_record(&record) {
            crate::app_log::warn("review", "save-record", error.to_string());
            self.notify_review_toast(
                crate::t!("review.save_failed", error = error.to_string()).to_string(),
                cx,
            );
            return;
        }
        let _ = self.review.store.remove_draft(&context.key);
        if self.review.bookmark_advance
            && let Some(branch) = self.review.branch_context.clone()
            && branch.common_dir == context.common_dir
            && context.pair.is_some_and(|pair| {
                pair.target == branch.target_oid && pair.base == branch.base_oid
            })
        {
            let bookmark = BranchReviewBookmark {
                repo_common_dir: branch.common_dir.clone(),
                branch_ref: branch.branch_ref.clone(),
                last_reviewed_oid: oid_hex(&branch.target_oid),
                base_branch: branch.base_branch.clone(),
                last_review_id: record.id.clone(),
                updated_at: now_ts(),
            };
            if let Err(error) = self.review.store.upsert_bookmark(bookmark) {
                crate::app_log::warn("review", "save-bookmark", error.to_string());
            }
        }
        crate::app_log::info(
            "review",
            "save-record",
            format!(
                "{} ({}, {} comments)",
                record.id,
                record.repo_name,
                record.comments.len()
            ),
        );
        self.review.drafts.remove(&context.key);
        self.review.editing_record_id = None;
        self.review.editing_record_created_at = None;
        self.review.finish_popover_open = false;
        if self.review.active_summary_key.as_deref() == Some(context.key.as_str())
            && let Some(input) = self.review.summary_input.clone()
        {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        if let Some(view) = self.activity_view.clone() {
            view.update(cx, |view, cx| view.notify_review_saved(cx));
        }
        self.notify_review_toast(crate::t!("review.saved").to_string(), cx);
        cx.notify();
    }

    fn build_record(&self, context: &ReviewContext, draft: &ReviewDraft, cx: &App) -> ReviewRecord {
        let timestamp = now_ts();
        let (reviewees, covered_commits, insertions, deletions, total_files) =
            self.review_coverage(context, cx);
        let (reviewed_files, _) = self.review_progress(context, cx);
        let mut viewed_files: Vec<String> = self
            .active_tab()
            .map(|tab| {
                tab.read(cx)
                    .viewed_paths()
                    .iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        viewed_files.sort();
        let (id, created_at) = if self.review.update_existing_record
            && let Some(existing_id) = self.review.editing_record_id.clone()
        {
            (
                existing_id,
                self.review.editing_record_created_at.unwrap_or(timestamp),
            )
        } else {
            (new_ledger_id(), timestamp)
        };
        ReviewRecord {
            id,
            source: ReviewSource::Local,
            repo_common_dir: context.common_dir.clone(),
            repo_name: context.repo_name.clone(),
            target: context.target.clone(),
            reviewer: self.configured_reviewer(&context.work_dir),
            reviewees,
            verdict: draft
                .verdict
                .unwrap_or_else(|| smart_default_verdict(&draft.comments)),
            summary: draft.summary.clone(),
            comments: draft.comments.clone(),
            viewed_files,
            reviewed_files,
            total_files: total_files.max(draft.viewed_files.len() as u32),
            covered_commits,
            covered_insertions: insertions,
            covered_deletions: deletions,
            created_at,
            updated_at: timestamp,
        }
    }

    fn review_coverage(
        &self,
        context: &ReviewContext,
        cx: &App,
    ) -> (Vec<ReviewAuthorRef>, u32, u64, u64, u32) {
        let Some(tab) = self.active_tab() else {
            return (Vec::new(), 0, 0, 0, 0);
        };
        let tab_ref = tab.read(cx);
        let Some(snapshot) = tab_ref.snapshot.as_ref() else {
            return (Vec::new(), 0, 0, 0, 0);
        };
        let repo_context = &snapshot.context;
        if let Some(pair) = context.pair {
            let total_files = tab_ref
                .comparison_files(Comparison::Commits(pair))
                .map(|files| files.len() as u32)
                .unwrap_or_default();
            let use_mailmap = self.settings_form.settings.activity.use_mailmap;
            match load_range_author_summary(
                repo_context,
                &self.cli,
                pair.base,
                pair.target,
                use_mailmap,
            ) {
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
                    crate::app_log::warn("review", "range-coverage", error.to_string());
                    (Vec::new(), 0, 0, 0, total_files)
                }
            }
        } else if let Some(oid) = context.commit_oid {
            let total_files = tab_ref
                .commit_files(oid)
                .map(|files| files.len() as u32)
                .unwrap_or_default();
            let reviewees = tab_ref
                .commit_by_oid(oid)
                .map(|commit| {
                    vec![ReviewAuthorRef {
                        name: commit.author_name.to_string(),
                        email: commit.author_email.to_string(),
                    }]
                })
                .unwrap_or_default();
            let (insertions, deletions) =
                scan_repo_line_stats_for_oids(repo_context, &self.cli, &[oid])
                    .ok()
                    .and_then(|mut stats| stats.remove(&oid))
                    .map(|stats| (stats.insertions as u64, stats.deletions as u64))
                    .unwrap_or((0, 0));
            (reviewees, 1, insertions, deletions, total_files)
        } else {
            (Vec::new(), 0, 0, 0, 0)
        }
    }

    fn configured_reviewer(&self, work_dir: &Path) -> ReviewAuthorRef {
        let name = self
            .cli
            .output_unchecked(work_dir, &["config", "--get", "user.name"], None)
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| crate::t!("review.reviewer_me").to_string());
        let email = self
            .cli
            .output_unchecked(work_dir, &["config", "--get", "user.email"], None)
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .unwrap_or_default();
        ReviewAuthorRef { name, email }
    }

    fn notify_review_toast(&mut self, message: String, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.notice = Some(message);
                cx.notify();
            });
        }
    }

    pub(crate) fn start_branch_review(
        &mut self,
        branch_name: String,
        mode: BranchReviewMode,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((context, branches, tips, tip, branch_ref)) =
            tab.read(cx).snapshot.as_ref().and_then(|snapshot| {
                let tip = snapshot.ref_tip(&branch_name)?;
                let branch_ref = branch_ref_for(
                    snapshot.branches.as_slice(),
                    &snapshot.remote_branches,
                    &branch_name,
                )?;
                Some((
                    snapshot.context.clone(),
                    snapshot.branches.clone(),
                    snapshot.branch_tips.clone(),
                    tip,
                    branch_ref,
                ))
            })
        else {
            self.notify_review_toast(
                crate::t!("review.branch_missing", branch = branch_name.clone()).to_string(),
                cx,
            );
            return;
        };
        let bookmark = self
            .review
            .store
            .bookmark_for(&context.common_dir, &branch_ref)
            .ok()
            .flatten();
        let default_base = resolve_default_base(&branches, &tips, &branch_name);
        let mut notice: Option<String> = None;

        let resolved = match mode {
            BranchReviewMode::Base => default_base.clone(),
            BranchReviewMode::Incremental => {
                let from_bookmark = bookmark.as_ref().and_then(|bookmark| {
                    let last = parse_oid_hex(&bookmark.last_reviewed_oid)?;
                    match is_ancestor_oid(&context, &self.cli, last, tip) {
                        Ok(true) => Some((last, bookmark.base_branch.clone())),
                        Ok(false) => {
                            let fallback_base = bookmark
                                .base_branch
                                .clone()
                                .unwrap_or_else(|| "merge-base".to_string());
                            notice = Some(
                                crate::t!("review.bookmark.rebased_fallback", base = fallback_base)
                                    .to_string(),
                            );
                            merge_base_oid(&context, &self.cli, &oid_hex(&last), &oid_hex(&tip))
                                .ok()
                                .flatten()
                                .map(|base| (base, bookmark.base_branch.clone()))
                        }
                        Err(_) => None,
                    }
                });
                from_bookmark.or(default_base)
            }
        };

        let Some((base_oid, base_branch)) = resolved else {
            self.notify_review_toast(crate::t!("review.no_base_branch").to_string(), cx);
            return;
        };
        if base_oid == tip {
            self.notify_review_toast(crate::t!("review.nothing_to_review").to_string(), cx);
            return;
        }

        tab.update(cx, |tab, cx| {
            tab.clear_commit_selection();
            cx.notify();
        });
        self.review.editing_record_id = None;
        self.review.editing_record_created_at = None;
        self.review.branch_context = Some(BranchReviewContext {
            common_dir: context.common_dir.clone(),
            branch_ref,
            branch_name,
            base_branch,
            base_oid,
            target_oid: tip,
        });
        self.select_commit_for_comparison(base_oid, cx);
        self.select_commit_for_comparison(tip, cx);
        if let Some(notice) = notice {
            self.notify_review_toast(notice, cx);
        }
        cx.notify();
    }

    pub(crate) fn clear_branch_bookmark(&mut self, branch_name: String, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let snapshot = tab.read(cx).snapshot.clone();
        let Some(snapshot) = snapshot else {
            return;
        };
        let common_dir = snapshot.context.common_dir.clone();
        let Some(branch_ref) =
            branch_ref_for(&snapshot.branches, &snapshot.remote_branches, &branch_name)
        else {
            self.notify_review_toast(
                crate::t!("review.branch_missing", branch = branch_name.clone()).to_string(),
                cx,
            );
            return;
        };
        match self.review.store.remove_bookmark(&common_dir, &branch_ref) {
            Ok(_) => {
                if self
                    .review
                    .branch_context
                    .as_ref()
                    .is_some_and(|branch| branch.branch_ref == branch_ref)
                {
                    self.review.branch_context = None;
                }
                self.notify_review_toast(crate::t!("review.bookmark.cleared").to_string(), cx);
            }
            Err(error) => crate::app_log::warn("review", "clear-bookmark", error.to_string()),
        }
        cx.notify();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BranchReviewMode {
    Incremental,
    Base,
}

pub(crate) fn smart_default_verdict(comments: &[ReviewComment]) -> ReviewVerdict {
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

pub(crate) fn extract_code_excerpt_from_rows(
    rows: &[DiffRow],
    side: Option<&str>,
    start_line: Option<u32>,
    end_line: Option<u32>,
) -> Option<String> {
    const CONTEXT_PADDING: usize = 2;
    const MAX_EXCERPT_LINES: usize = 24;

    let start = start_line?;
    let end = end_line.unwrap_or(start).max(start);

    let code_lines: Vec<(Option<u32>, Option<u32>, LineKind, &str)> = rows
        .iter()
        .filter_map(|row| match row {
            DiffRow::CodeLine {
                old_line,
                new_line,
                kind,
                content,
                ..
            } => Some((*old_line, *new_line, *kind, content.as_ref())),
            _ => None,
        })
        .collect();
    if code_lines.is_empty() {
        return None;
    }

    let mut first_match = None;
    let mut last_match = None;
    for (idx, (old_line, new_line, _, _)) in code_lines.iter().enumerate() {
        let matched = match side {
            Some("original") => old_line.is_some_and(|line| line >= start && line <= end),
            Some("modified") => new_line.is_some_and(|line| line >= start && line <= end),
            _ => {
                new_line.is_some_and(|line| line >= start && line <= end)
                    || old_line.is_some_and(|line| line >= start && line <= end)
            }
        };
        if matched {
            first_match.get_or_insert(idx);
            last_match = Some(idx);
        }
    }

    let first = first_match?;
    let last = last_match?;
    let window_start = first.saturating_sub(CONTEXT_PADDING);
    let mut window_end = (last + CONTEXT_PADDING + 1).min(code_lines.len());
    if window_end.saturating_sub(window_start) > MAX_EXCERPT_LINES {
        window_end = (window_start + MAX_EXCERPT_LINES).min(code_lines.len());
    }

    let slice = &code_lines[window_start..window_end];
    let lines: Vec<String> = slice
        .iter()
        .map(|(_, _, _, content)| content.trim_end_matches(['\r', '\n']).to_owned())
        .collect();

    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

pub(crate) fn export_markdown_bytes_to_downloads(
    filename: String,
    bytes: Vec<u8>,
    cx: &mut App,
) {
    let initial_dir = default_export_directory();
    let receiver = cx.prompt_for_new_path(&initial_dir, Some(&filename));
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(dest))) = receiver.await else {
            return;
        };
        let write_path = dest.clone();
        let result = cx
            .background_executor()
            .spawn(async move { std::fs::write(&write_path, bytes) })
            .await;
        match result {
            Ok(()) => {
                crate::app_log::info("review", "export-markdown", dest.display().to_string());
            }
            Err(error) => {
                crate::app_log::warn(
                    "review",
                    "export-markdown-failed",
                    format!("{}: {error}", dest.display()),
                );
            }
        }
    })
    .detach();
}

pub(crate) fn open_markdown_preview_dialog(
    title: String,
    filename: String,
    markdown: String,
    window: &mut Window,
    cx: &mut App,
) {
    use gpui_kit::assets::IconName as AssetIconName;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::scroll::ScrollableElement as _;
    use gpui_kit::component::text::TextView;
    use gpui_kit::component::{ActiveTheme as _, Icon};
    use gpui_kit::{ClipboardItem, SharedString, div, px};

    let md_shared: SharedString = markdown.clone().into();
    let dialog_title = crate::t!("review.preview_title", name = title).to_string();
    window.open_dialog(cx, move |dialog, _window, cx| {
        let colors = cx.theme().colors;
        let md_for_copy = markdown.clone();
        let md_for_export = markdown.clone();
        let file_for_export = filename.clone();
        dialog
            .title(dialog_title.clone())
            .w(px(760.0))
            .child(
                div()
                    .w_full()
                    .max_h(gpui_kit::rems(32.5))
                    .overflow_y_scrollbar()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.background)
                    .child(
                        TextView::markdown("review-markdown-preview-body", md_shared.clone())
                            .selectable(true),
                    ),
            )
            .footer(
                div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("review-preview-copy")
                            .icon(Icon::new(AssetIconName::Copy))
                            .label(crate::t!("review.copy_markdown").to_string())
                            .ghost()
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    md_for_copy.clone(),
                                ));
                            }),
                    )
                    .child(
                        Button::new("review-preview-export")
                            .icon(Icon::new(AssetIconName::Download))
                            .label(crate::t!("review.export_markdown").to_string())
                            .secondary()
                            .on_click(move |_, _, cx| {
                                export_markdown_bytes_to_downloads(
                                    file_for_export.clone(),
                                    md_for_export.as_bytes().to_vec(),
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("review-preview-close")
                            .label(crate::t!("common.dismiss").to_string())
                            .primary()
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                            }),
                    ),
            )
    });
}

pub(crate) fn default_export_directory() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    if let Some(ref home_dir) = home {
        let downloads = home_dir.join("Downloads");
        if downloads.is_dir() {
            return downloads;
        }
    }
    home.unwrap_or_else(std::env::temp_dir)
}

fn resolve_default_base(
    branches: &[String],
    tips: &[(String, [u8; 20])],
    branch_name: &str,
) -> Option<([u8; 20], Option<String>)> {
    let candidates: Vec<String> = branches
        .iter()
        .filter(|branch| branch.as_str() != branch_name)
        .cloned()
        .collect();
    let name = default_review_base_branch(&candidates)?;
    let oid = tips
        .iter()
        .find(|(branch, _)| branch == &name)
        .map(|(_, oid)| *oid)?;
    Some((oid, Some(name)))
}

fn branch_ref_for(branches: &[String], remote_branches: &[String], name: &str) -> Option<String> {
    if branches.iter().any(|branch| branch == name) {
        Some(format!("refs/heads/{name}"))
    } else if remote_branches.iter().any(|branch| branch == name) {
        Some(format!("refs/remotes/{name}"))
    } else {
        None
    }
}

fn parse_oid_hex(hex: &str) -> Option<[u8; 20]> {
    let trimmed = hex.trim();
    if trimmed.len() != 40 || !trimmed.is_ascii() {
        return None;
    }
    let mut oid = [0_u8; 20];
    for (index, chunk) in trimmed.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let pair = std::str::from_utf8(chunk).ok()?;
        oid[index] = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(oid)
}

fn count_issues(comments: &[ReviewComment]) -> (usize, usize, usize, usize) {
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

fn new_draft(context: &ReviewContext) -> ReviewDraft {
    ReviewDraft {
        key: context.key.clone(),
        repo_common_dir: context.common_dir.clone(),
        repo_name: context.repo_name.clone(),
        target: context.target.clone(),
        viewed_files: HashMap::new(),
        comments: Vec::new(),
        summary: String::new(),
        selected_reviewees: Vec::new(),
        verdict: None,
        updated_at: now_ts(),
    }
}

fn now_ts() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use githunk_review_ledger::{ReviewCategory, ReviewComment, ReviewSeverity, ReviewVerdict};
    use githunk_review_model::{DiffRow, LineKind};

    use super::{branch_ref_for, extract_code_excerpt_from_rows, smart_default_verdict};

    fn code_line(
        old_line: Option<u32>,
        new_line: Option<u32>,
        kind: LineKind,
        text: &str,
    ) -> DiffRow {
        DiffRow::CodeLine {
            old_line,
            new_line,
            kind,
            content: Arc::from(text),
            word_highlights: Default::default(),
        }
    }

    #[test]
    fn resolves_local_before_remote_branch_refs() {
        let branches = vec!["main".to_string(), "origin/feat".to_string()];
        let remotes = vec!["origin/main".to_string(), "origin/feat".to_string()];
        assert_eq!(
            branch_ref_for(&branches, &remotes, "main").as_deref(),
            Some("refs/heads/main")
        );
        assert_eq!(
            branch_ref_for(&branches, &remotes, "origin/feat").as_deref(),
            Some("refs/heads/origin/feat")
        );
        assert_eq!(
            branch_ref_for(&["main".to_string()], &remotes, "origin/main").as_deref(),
            Some("refs/remotes/origin/main")
        );
        assert_eq!(branch_ref_for(&branches, &remotes, "missing"), None);
    }

    #[test]
    fn extracts_diff_excerpt_with_context_and_prefixes() {
        let rows = vec![
            code_line(Some(10), Some(10), LineKind::Context, "fn pay() {"),
            code_line(Some(11), None, LineKind::Removed, "    charge();"),
            code_line(
                None,
                Some(11),
                LineKind::Added,
                "    charge_idempotent(key);",
            ),
            code_line(Some(12), Some(12), LineKind::Context, "}"),
        ];
        let excerpt =
            extract_code_excerpt_from_rows(&rows, Some("modified"), Some(11), Some(11)).unwrap();
        assert!(excerpt.contains("fn pay() {"));
        assert!(excerpt.contains("    charge();"));
        assert!(excerpt.contains("    charge_idempotent(key);"));
        assert!(!excerpt.starts_with('+'));
        assert!(!excerpt.starts_with('-'));
    }

    #[test]
    fn smart_default_verdict_reflects_unresolved_blockers() {
        assert_eq!(smart_default_verdict(&[]), ReviewVerdict::Approved);
        let mut blocker = ReviewComment {
            id: "1".into(),
            path: "a.rs".into(),
            side: None,
            start_line: Some(1),
            end_line: Some(1),
            severity: ReviewSeverity::Blocker,
            category: ReviewCategory::Bug,
            body: "fix".into(),
            code_excerpt: None,
            target_author: None,
            resolved: false,
            created_at: 1,
        };
        assert_eq!(
            smart_default_verdict(&[blocker.clone()]),
            ReviewVerdict::ChangesRequested
        );
        blocker.resolved = true;
        assert_eq!(smart_default_verdict(&[blocker]), ReviewVerdict::Commented);
    }
}
