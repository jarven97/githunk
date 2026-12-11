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
};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Focusable, Subscription, Window};

use super::GitHunk;
use crate::state::{Comparison, RepoTab};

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

/// Snapshot the inspector review bar renders from.
pub(crate) struct ReviewPanelState {
    pub(crate) collapsed: bool,
    pub(crate) verdict: ReviewVerdict,
    pub(crate) summary_input: Entity<TextareaState>,
    pub(crate) comment_input: Entity<TextareaState>,
    pub(crate) pending_label: Option<String>,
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
}

pub(crate) struct ReviewWorkspace {
    pub(crate) store: LocalReviewStore,
    pub(crate) drafts: HashMap<String, ReviewDraft>,
    pub(crate) summary_input: Option<Entity<TextareaState>>,
    pub(crate) comment_input: Option<Entity<TextareaState>>,
    pub(crate) summary_subscription: Option<Subscription>,
    pub(crate) active_summary_key: Option<String>,
    pub(crate) pending: Option<CommentSelection>,
    pub(crate) pending_severity: ReviewSeverity,
    pub(crate) pending_category: ReviewCategory,
    pub(crate) bookmark_advance: bool,
    pub(crate) branch_context: Option<BranchReviewContext>,
    pub(crate) panel_collapsed: bool,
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
            pending_severity: ReviewSeverity::Suggestion,
            pending_category: ReviewCategory::General,
            bookmark_advance: true,
            branch_context: None,
            panel_collapsed: false,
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
        let context_label = context.branch_ref.as_ref().map(|branch_ref| {
            let branch = branch_ref
                .strip_prefix("refs/heads/")
                .unwrap_or(branch_ref.as_str());
            match context.base_branch.as_deref() {
                Some(base) => format!("{branch} → {base}"),
                None => branch.to_string(),
            }
        });
        Some(ReviewPanelState {
            collapsed: self.review.panel_collapsed,
            verdict: draft
                .and_then(|draft| draft.verdict)
                .unwrap_or(ReviewVerdict::Commented),
            summary_input,
            comment_input,
            pending_label,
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

    pub(crate) fn toggle_review_panel_collapsed(&mut self, cx: &mut Context<Self>) {
        self.review.panel_collapsed = !self.review.panel_collapsed;
        cx.notify();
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
        self.review.pending = Some(selection);
        self.review.pending_severity = ReviewSeverity::Suggestion;
        self.review.pending_category = ReviewCategory::General;
        if let Some(input) = self.review.comment_input.clone() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
            input.read(cx).focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn cancel_review_comment(&mut self, cx: &mut Context<Self>) {
        self.review.pending = None;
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
        let comment = ReviewComment {
            id: new_ledger_id(),
            path: pending.path,
            side: pending.side,
            start_line: pending.start_line,
            end_line: pending.end_line,
            severity: self.review.pending_severity,
            category: self.review.pending_category,
            body,
            code_excerpt: None,
            target_author: None,
            resolved: false,
            created_at: now_ts(),
        };
        let draft = self.review_ensure_draft(&context);
        draft.comments.push(comment);
        draft.updated_at = now_ts();
        self.review.pending = None;
        if let Some(input) = self.review.comment_input.clone() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.persist_active_draft(cx);
        cx.notify();
    }

    pub(crate) fn delete_review_comment(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        if let Some(draft) = self.review.drafts.get_mut(&context.key) {
            draft.comments.retain(|comment| comment.id != id);
            draft.updated_at = now_ts();
        }
        self.persist_active_draft(cx);
        cx.notify();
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
        self.review.drafts.remove(&context.key);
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
        ReviewRecord {
            id: new_ledger_id(),
            source: ReviewSource::Local,
            repo_common_dir: context.common_dir.clone(),
            repo_name: context.repo_name.clone(),
            target: context.target.clone(),
            reviewer: self.configured_reviewer(&context.work_dir),
            reviewees,
            verdict: draft.verdict.unwrap_or(ReviewVerdict::Commented),
            summary: draft.summary.clone(),
            comments: draft.comments.clone(),
            reviewed_files,
            total_files: total_files.max(draft.viewed_files.len() as u32),
            covered_commits,
            covered_insertions: insertions,
            covered_deletions: deletions,
            created_at: timestamp,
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
        verdict: Some(ReviewVerdict::Commented),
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
    use super::branch_ref_for;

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
}
