use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_git_types::{
    ChangeKind, CommitPair, FileChange, RepoContext, default_review_base_branch, oid_hex,
};
use githunk_plugin_review_api::{
    BranchReviewBookmark, ReviewAuthorRef, ReviewCategory, ReviewComment, ReviewDraft,
    ReviewMarkdownInput, ReviewRecord, ReviewSeverity, ReviewSource, ReviewTarget, ReviewVerdict,
    draft_key_for_commit, draft_key_for_range, format_multi_repo_review_markdown,
    format_review_markdown, format_single_comment_markdown, new_ledger_id,
    suggested_multi_repo_review_markdown_filename, suggested_review_markdown_filename,
};
use githunk_review_model::{DiffRow, LineKind};
use gpui_kit::component::diff::{DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Focusable, Subscription, Window};

use super::AppShell;
use crate::shell::ActiveDiff;
use githunk_ui::state::{Comparison, RepoTab};

/// Filter applied to the sidebar review comment navigator.
pub use githunk_ui::review::{ActiveReviewPopover, ReviewCommentFilter, ReviewPopoverMode};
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
    pub active_summary_key: Option<String>,
    pub pending: Option<CommentSelection>,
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

pub(super) fn join_safe_submodule_dir(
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

    fn resolve_review_root_path(&self, repo_id: &str, cx: &App) -> Option<PathBuf> {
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

    fn resolve_review_repo_display_name_with_fallback(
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

    fn display_name_for_root_path(&self, path: &Path) -> String {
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

    pub fn review_context(&self, cx: &App) -> Option<ReviewContext> {
        let tab = self.active_tab()?;
        let branch = self.review.branch_context.as_ref();
        self.review_context_for_tab(&tab, branch, cx)
    }

    fn review_context_for_tab(
        &self,
        tab: &Entity<RepoTab>,
        branch: Option<&BranchReviewContext>,
        cx: &App,
    ) -> Option<ReviewContext> {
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

    fn review_ensure_draft(&mut self, context: &ReviewContext) -> &mut ReviewDraft {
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

    fn review_total_files_for_tab(tab: &Entity<RepoTab>, context: &ReviewContext, cx: &App) -> u32 {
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
        cx.notify();
    }

    pub fn set_pending_category(&mut self, category: ReviewCategory, cx: &mut Context<Self>) {
        self.review.pending_category = category;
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

    pub fn sync_pending_review_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub fn open_review_popover(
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

    pub fn close_review_popover(&mut self, cx: &mut Context<Self>) {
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

    pub fn toggle_review_gutter_popover(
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

    pub fn begin_review_comment_for_range(
        &mut self,
        range: &DiffLineRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review_context(cx).is_none() {
            return;
        }
        let files = self
            .peek_active_diff_state(cx)
            .map(|s| s.read(cx).files().to_vec())
            .unwrap_or_default();
        let (side, start, end) = crate::shell::normalize_diff_line_range(range, &files);
        let side_str = match side {
            DiffSide::Original => "original",
            DiffSide::Modified => "modified",
        };
        self.begin_review_comment(
            CommentSelection {
                path: range.path().to_string(),
                side: Some(side_str.to_string()),
                start_line: Some(start as u32),
                end_line: Some(end as u32),
            },
            window,
            cx,
        );
    }

    pub fn jump_to_review_comment(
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

    pub fn begin_review_comment(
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

    pub fn begin_edit_review_comment(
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
        if switched_file {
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
        let side = match existing.side.as_deref() {
            Some("original") => DiffSide::Original,
            _ => DiffSide::Modified,
        };
        let end = existing
            .start_line
            .map(|start| existing.end_line.unwrap_or(start).max(start).max(1) as usize)
            .unwrap_or(1);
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
        cx.notify();
    }

    pub fn cancel_review_comment(&mut self, cx: &mut Context<Self>) {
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

    pub fn save_review_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let captured_excerpt = self.capture_code_excerpt_from_active_diff(
            &pending.path,
            pending.side.as_deref(),
            pending.start_line,
            pending.end_line,
            cx,
        );
        if let Some(edit_id) = self.review.editing_comment_id.take() {
            let draft = self.review_ensure_draft(&context);
            if let Some(comment) = draft.comments.iter_mut().find(|item| item.id == edit_id) {
                comment.body = body;
                comment.severity = severity;
                comment.category = category;
                if comment
                    .code_excerpt
                    .as_deref()
                    .is_none_or(|s| s.trim().is_empty())
                {
                    comment.code_excerpt = captured_excerpt;
                }
            }
            draft.updated_at = now_ts();
        } else {
            let target_author = self.resolve_comment_target_author(&context, cx);
            let comment = ReviewComment {
                id: new_ledger_id(),
                path: pending.path,
                side: pending.side,
                start_line: pending.start_line,
                end_line: pending.end_line,
                code_excerpt: captured_excerpt,
                severity,
                category,
                body,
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
        cx.notify();
    }

    pub fn toggle_review_comment_resolved(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        if let Some(draft) = self.review.drafts.get_mut(&context.key)
            && let Some(comment) = draft.comments.iter_mut().find(|item| item.id == id)
        {
            comment.resolved = !comment.resolved;
            draft.updated_at = now_ts();
        }
        cx.notify();
    }

    pub fn delete_review_comment(&mut self, id: String, cx: &mut Context<Self>) {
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
        cx.notify();
    }

    fn capture_code_excerpt_from_active_diff(
        &self,
        path: &str,
        side: Option<&str>,
        start_line: Option<u32>,
        end_line: Option<u32>,
        cx: &App,
    ) -> Option<String> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let diff = tab_ref
            .comparison_diff()
            .filter(|diff| diff.path == Path::new(path))
            .or_else(|| tab_ref.diff().filter(|diff| diff.path == Path::new(path)))?;
        extract_code_excerpt_from_rows(&diff.rows, side, start_line, end_line)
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
            name: commit.author_name().to_owned(),
            email: commit.author_email().to_owned(),
        })
    }

    pub fn copy_review_markdown(&mut self, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_review_build_request(&context, &draft, cx);
        let Some(bundle) = self
            .active_tab()
            .and_then(|tab| self.bundle_for_tab(&tab, cx))
            .or_else(|| self.bundle_for_origin(&self.services.router.default_origin()))
        else {
            return;
        };
        let review_store = self.review_store();
        let work_dir = context.work_dir.clone();
        let display_name = self.resolve_review_repo_display_name(
            &context.repo_id,
            context.submodule_path.as_deref(),
            cx,
        );
        cx.spawn(async move |_, cx| {
            let record = build_review_record_async(request, &bundle, &*review_store).await;
            let excerpts =
                extract_excerpts_async(&bundle, Some(&work_dir), &record.target, &record.comments)
                    .await;
            let markdown = format_review_markdown(&record, &display_name, &excerpts);
            cx.update(|cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(markdown));
            });
            githunk_logger::app_log::info("review", "copy-markdown", display_name);
        })
        .detach();
    }

    pub fn copy_review_comment_markdown(&mut self, comment_id: String, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let Some(draft) = self.review.drafts.get(&context.key) else {
            return;
        };
        let Some(comment) = draft.comments.iter().find(|c| c.id == comment_id).cloned() else {
            return;
        };
        let immediate_excerpt = comment
            .code_excerpt
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.capture_code_excerpt_from_active_diff(
                    &comment.path,
                    comment.side.as_deref(),
                    comment.start_line,
                    comment.end_line,
                    cx,
                )
            });
        if let Some(excerpt) = immediate_excerpt {
            let markdown = format_single_comment_markdown(
                &context.repo_name,
                &context.target,
                &comment,
                Some(excerpt.as_str()),
            );
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(markdown));
            githunk_logger::app_log::info(
                "review",
                "copy-comment-markdown",
                format!("{}:{}", context.repo_name, comment.path),
            );
            return;
        }
        let Some(bundle) = self
            .active_tab()
            .and_then(|tab| self.bundle_for_tab(&tab, cx))
            .or_else(|| self.bundle_for_origin(&self.services.router.default_origin()))
        else {
            return;
        };
        let work_dir = context.work_dir;
        let repo_name = context.repo_name;
        let target = context.target;
        cx.spawn(async move |_, cx| {
            let mut excerpts = extract_excerpts_async(
                &bundle,
                Some(&work_dir),
                &target,
                std::slice::from_ref(&comment),
            )
            .await;
            let excerpt = excerpts.remove(&comment.id);
            let markdown =
                format_single_comment_markdown(&repo_name, &target, &comment, excerpt.as_deref());
            cx.update(|cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(markdown));
            });
            githunk_logger::app_log::info(
                "review",
                "copy-comment-markdown",
                format!("{}:{}", repo_name, comment.path),
            );
        })
        .detach();
    }

    pub fn preview_review_markdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_review_build_request(&context, &draft, cx);
        let Some(bundle) = self
            .active_tab()
            .and_then(|tab| self.bundle_for_tab(&tab, cx))
            .or_else(|| self.bundle_for_origin(&self.services.router.default_origin()))
        else {
            return;
        };
        let review_store = self.review_store();
        let host = self.host.clone();
        let work_dir = context.work_dir.clone();
        let display_name = self.resolve_review_repo_display_name(
            &context.repo_id,
            context.submodule_path.as_deref(),
            cx,
        );
        let window_handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            let record = build_review_record_async(request, &bundle, &*review_store).await;
            let excerpts =
                extract_excerpts_async(&bundle, Some(&work_dir), &record.target, &record.comments)
                    .await;
            let markdown = format_review_markdown(&record, &display_name, &excerpts);
            let filename = suggested_review_markdown_filename(&record, &display_name);
            let _ = window_handle.update(cx, |_, window, cx| {
                open_markdown_preview_dialog(display_name, filename, markdown, host, window, cx);
            });
        })
        .detach();
    }

    pub fn export_review_markdown_file(&mut self, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_review_build_request(&context, &draft, cx);
        let Some(bundle) = self
            .active_tab()
            .and_then(|tab| self.bundle_for_tab(&tab, cx))
            .or_else(|| self.bundle_for_origin(&self.services.router.default_origin()))
        else {
            return;
        };
        let review_store = self.review_store();
        let host = self.host.clone();
        let work_dir = context.work_dir.clone();
        let display_name = self.resolve_review_repo_display_name(
            &context.repo_id,
            context.submodule_path.as_deref(),
            cx,
        );
        cx.spawn(async move |_, cx| {
            let record = build_review_record_async(request, &bundle, &*review_store).await;
            let excerpts =
                extract_excerpts_async(&bundle, Some(&work_dir), &record.target, &record.comments)
                    .await;
            let markdown = format_review_markdown(&record, &display_name, &excerpts);
            let filename = suggested_review_markdown_filename(&record, &display_name);
            cx.update(|cx| {
                export_markdown_bytes_to_downloads(filename, markdown.into_bytes(), host, cx);
            });
        })
        .detach();
    }

    fn prepare_review_build_request(
        &self,
        context: &ReviewContext,
        draft: &ReviewDraft,
        cx: &App,
    ) -> ReviewBuildRequest {
        let reviewer_fallback = crate::t!("review.reviewer_me").to_string();
        let Some(tab) = self.active_tab() else {
            return ReviewBuildRequest {
                repo_id: context.repo_id.clone(),
                submodule_path: context.submodule_path.clone(),
                work_dir: Some(context.work_dir.clone()),
                target: context.target.clone(),
                draft: draft.clone(),
                editing_id: None,
                coverage: ReviewTabCoverageInput::None,
                reviewer_fallback,
                use_draft_timestamp: false,
            };
        };
        self.prepare_review_build_request_for_tab(&tab, context, draft, cx)
    }

    fn prepare_review_build_request_for_tab(
        &self,
        tab: &Entity<RepoTab>,
        context: &ReviewContext,
        draft: &ReviewDraft,
        cx: &App,
    ) -> ReviewBuildRequest {
        let reviewer_fallback = crate::t!("review.reviewer_me").to_string();
        let editing_id = if self.active_tab().is_some_and(|active| active == *tab)
            && let Some(existing_id) = self.review.editing_record_id.clone()
        {
            let timestamp = now_ts();
            Some((
                existing_id,
                self.review.editing_record_created_at.unwrap_or(timestamp),
            ))
        } else {
            None
        };
        let tab_ref = tab.read(cx);
        let coverage = if let Some(snapshot) = tab_ref.snapshot.as_ref() {
            let repo_context = snapshot.context.clone();
            if let Some(pair) = context.pair {
                let total_files = tab_ref
                    .comparison_files(Comparison::Commits(pair))
                    .map(|files| files.len() as u32)
                    .unwrap_or_default();
                ReviewTabCoverageInput::Pair {
                    repo_context,
                    base: pair.base,
                    target: pair.target,
                    total_files,
                    use_mailmap: self.settings_form.settings.activity.use_mailmap,
                }
            } else if let Some(oid) = context.commit_oid {
                let total_files = tab_ref
                    .commit_files(oid)
                    .map(|files| files.len() as u32)
                    .unwrap_or_default();
                let author = tab_ref.commit_by_oid(oid).map(|commit| ReviewAuthorRef {
                    name: commit.author_name().to_owned(),
                    email: commit.author_email().to_owned(),
                });
                ReviewTabCoverageInput::Commit {
                    repo_context,
                    oid,
                    total_files,
                    author,
                }
            } else {
                ReviewTabCoverageInput::None
            }
        } else {
            ReviewTabCoverageInput::None
        };
        ReviewBuildRequest {
            repo_id: context.repo_id.clone(),
            submodule_path: context.submodule_path.clone(),
            work_dir: Some(context.work_dir.clone()),
            target: context.target.clone(),
            draft: draft.clone(),
            editing_id,
            coverage,
            reviewer_fallback,
            use_draft_timestamp: false,
        }
    }

    fn workspace_info_for_review_repo(
        &self,
        repo_id: &str,
        cx: &App,
    ) -> (Option<String>, Option<String>) {
        let ws = self
            .tab_state
            .workspaces
            .workspace_for_repo_id(repo_id)
            .or_else(|| {
                self.resolve_review_root_path(repo_id, cx).and_then(|path| {
                    let normalized = self.host.normalize_path(&path);
                    self.tab_state.workspaces.workspace_for_repo(&normalized)
                })
            });
        (ws.map(|ws| ws.id.clone()), ws.map(|ws| ws.name.clone()))
    }

    fn collect_multi_repo_review_candidate_inputs(
        &self,
        cx: &App,
    ) -> Vec<MultiRepoReviewCandidateInput> {
        // Index active tab contexts by draft key so drafts matching an open
        // tab's active target get full commit/diff coverage metadata.
        let mut active_tab_by_key: HashMap<String, (Entity<RepoTab>, ReviewContext)> =
            HashMap::new();
        for tab in self.repository_tabs() {
            if let Some(context) =
                self.review_context_for_tab(&tab, self.review.branch_context.as_ref(), cx)
            {
                active_tab_by_key.insert(context.key.clone(), (tab, context));
            }
        }

        let reviewer_fallback = crate::t!("review.reviewer_me").to_string();
        let mut inputs = Vec::new();

        // Collect all non-empty in-memory drafts (across all open/closed tabs,
        // parent repos, submodules, and previously visited commits).
        for draft in self.review.drafts.values() {
            let has_content = !draft.comments.is_empty()
                || !draft.summary.trim().is_empty()
                || draft.verdict.is_some();
            if !has_content {
                continue;
            }
            let (request, display_name, work_dir, bundle) = if let Some((tab, context)) =
                active_tab_by_key.get(&draft.key)
            {
                let Some(bundle) = self.bundle_for_tab(tab, cx) else {
                    continue;
                };
                let request = self.prepare_review_build_request_for_tab(tab, context, draft, cx);
                (
                    request,
                    context.repo_name.clone(),
                    Some(context.work_dir.clone()),
                    bundle,
                )
            } else {
                let origin = self
                    .tab_state
                    .workspaces
                    .repo_entry(&draft.repo_id)
                    .map(|entry| entry.origin.clone())
                    .unwrap_or_else(|| self.services.router.default_origin());
                let Some(bundle) = self.bundle_for_origin(&origin) else {
                    continue;
                };
                let work_dir = self.resolve_review_work_dir(
                    &draft.repo_id,
                    draft.submodule_path.as_deref(),
                    cx,
                );
                let display_name = self.resolve_review_repo_display_name(
                    &draft.repo_id,
                    draft.submodule_path.as_deref(),
                    cx,
                );
                let request = ReviewBuildRequest {
                    repo_id: draft.repo_id.clone(),
                    submodule_path: draft.submodule_path.clone(),
                    work_dir: work_dir.clone(),
                    target: draft.target.clone(),
                    draft: draft.clone(),
                    editing_id: None,
                    coverage: ReviewTabCoverageInput::None,
                    reviewer_fallback: reviewer_fallback.clone(),
                    use_draft_timestamp: true,
                };
                (request, display_name, work_dir, bundle)
            };
            let (workspace_id, workspace_name) =
                self.workspace_info_for_review_repo(&draft.repo_id, cx);
            inputs.push(MultiRepoReviewCandidateInput {
                request,
                bundle,
                display_name,
                work_dir,
                workspace_id,
                workspace_name,
            });
        }

        inputs
    }

    pub fn open_multi_repo_review_export_dialog(
        &mut self,
        preferred_workspace_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inputs = self.collect_multi_repo_review_candidate_inputs(cx);
        if inputs.is_empty() {
            self.notify_review_toast(crate::t!("review.multi_export.empty").to_string(), cx);
            return;
        }

        let default_title = preferred_workspace_id
            .as_deref()
            .and_then(|id| self.tab_state.workspaces.get(id))
            .map(|ws| ws.name.clone())
            .unwrap_or_default();
        let review_store = self.review_store();
        let host = self.host.clone();
        let window_handle = window.window_handle();
        let app_weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let mut reviewer_cache: HashMap<Option<PathBuf>, ReviewAuthorRef> = HashMap::new();
            let mut raw_candidates = Vec::with_capacity(inputs.len());
            for input in inputs {
                let record = build_review_record_with_cache(
                    input.request,
                    &input.bundle,
                    &*review_store,
                    Some(&mut reviewer_cache),
                )
                .await;
                let excerpts = extract_excerpts_async(
                    &input.bundle,
                    input.work_dir.as_deref(),
                    &record.target,
                    &record.comments,
                )
                .await;
                raw_candidates.push(MultiRepoReviewCandidate {
                    record,
                    excerpts,
                    display_name: input.display_name,
                    workspace_id: input.workspace_id,
                    workspace_name: input.workspace_name,
                    selected: false,
                });
            }
            let candidates = finalize_multi_repo_review_candidates(
                raw_candidates,
                preferred_workspace_id.as_deref(),
            );
            let _ = window_handle.update(cx, |_, window, cx| {
                open_multi_repo_review_export_dialog_window(
                    candidates,
                    default_title,
                    app_weak,
                    host,
                    window,
                    cx,
                );
            });
        })
        .detach();
    }
}

fn open_multi_repo_review_export_dialog_window(
    candidates: Vec<MultiRepoReviewCandidate>,
    default_title: String,
    app_weak: gpui_kit::WeakEntity<AppShell>,
    host: Arc<dyn githunk_platform::AppHost>,
    window: &mut Window,
    cx: &mut App,
) {
    use gpui_kit::base::Disableable as _;
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::component::Sizable as _;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::checkbox::Checkbox;
    use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
    use gpui_kit::component::input::{Input, InputState};
    use gpui_kit::component::scroll::ScrollableElement as _;
    use gpui_kit::{ClipboardItem, SharedString, div, px};

    let initial_selected: HashSet<usize> = candidates
        .iter()
        .enumerate()
        .filter_map(|(idx, candidate)| candidate.selected.then_some(idx))
        .collect();
    let selected_indices = cx.new(|_| initial_selected);
    let title_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx)
            .placeholder(crate::t!("review.multi_export.title_placeholder").to_string());
        if !default_title.is_empty() {
            input.set_value(default_title, window, cx);
        }
        input
    });
    let records_rc: std::rc::Rc<Vec<MultiRepoReviewCandidate>> = std::rc::Rc::new(candidates);
    let dialog_title = crate::t!("review.multi_export.dialog_title").to_string();
    let subtitle = crate::t!("review.multi_export.description").to_string();
    let title_label = crate::t!("review.multi_export.title_label").to_string();
    let cancel_label = crate::t!("common.cancel").to_string();
    let preview_label = crate::t!("review.preview_markdown").to_string();
    let copy_label = crate::t!("review.copy_markdown").to_string();
    let export_label = crate::t!("review.export_markdown").to_string();
    let copied_toast = crate::t!("review.copied").to_string();
    let select_all_label = crate::t!("review.multi_export.select_all").to_string();
    let clear_selection_label = crate::t!("review.multi_export.clear_selection").to_string();

    window.defer(cx, move |window, cx| {
        let focus_target = title_input.clone();
        window.defer(cx, move |window, cx| {
            focus_target.read(cx).focus_handle(cx).focus(window, cx);
        });
        let dialog_id = std::rc::Rc::new(std::cell::Cell::new(None));
        let dialog_id_for_actions = dialog_id.clone();
        let opened_id = window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let selected_set = selected_indices.read(cx).clone();
            let selected_count = selected_set.len();
            let total_count = records_rc.len();
            let mut rows = Vec::with_capacity(total_count);

            for (idx, candidate) in records_rc.iter().enumerate() {
                let record = &candidate.record;
                let checked = selected_set.contains(&idx);
                let counts = record.issue_counts();
                let target_text = match &record.target {
                    ReviewTarget::Commit { oid } => oid.chars().take(7).collect::<String>(),
                    ReviewTarget::CommitRange {
                        base_oid,
                        target_oid,
                        branch_name,
                    } => match branch_name {
                        Some(branch) => format!(
                            "{branch} ({}..{})",
                            base_oid.chars().take(7).collect::<String>(),
                            target_oid.chars().take(7).collect::<String>(),
                        ),
                        None => format!(
                            "{}..{}",
                            base_oid.chars().take(7).collect::<String>(),
                            target_oid.chars().take(7).collect::<String>(),
                        ),
                    },
                    ReviewTarget::PullRequest { number, .. } => format!("PR #{number}"),
                };
                let ws_suffix = candidate
                    .workspace_name
                    .as_deref()
                    .map(|name| format!(" · [{name}]"))
                    .unwrap_or_default();
                let summary_counts = crate::t!(
                    "review.multi_export.item_counts",
                    blockers = counts.blockers,
                    majors = counts.majors,
                    suggestions = counts.suggestions,
                    notes = counts.notes
                )
                .to_string();
                let label = format!(
                    "{}{ws_suffix}  —  {target_text}  ({summary_counts})",
                    candidate.display_name
                );
                let selected_entity = selected_indices.clone();
                rows.push(
                    Checkbox::new(SharedString::from(format!("multi-repo-review:{idx}")))
                        .checked(checked)
                        .label(label)
                        .on_click(move |is_checked, window, cx| {
                            selected_entity.update(cx, |set, cx| {
                                if *is_checked {
                                    set.insert(idx);
                                } else {
                                    set.remove(&idx);
                                }
                                cx.notify();
                            });
                            window.refresh();
                        })
                        .into_any_element(),
                );
            }

            let selected_for_all = selected_indices.clone();
            let selected_for_clear = selected_indices.clone();
            let selection_toolbar = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(colors.muted_foreground)
                        .child(
                            crate::t!(
                                "review.multi_export.selected_summary",
                                selected = selected_count,
                                total = total_count
                            )
                            .to_string(),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("multi-repo-review-select-all")
                                .ghost()
                                .xsmall()
                                .label(select_all_label.clone())
                                .disabled(selected_count == total_count)
                                .on_click(move |_, window, cx| {
                                    selected_for_all.update(cx, |set, cx| {
                                        set.clear();
                                        set.extend(0..total_count);
                                        cx.notify();
                                    });
                                    window.refresh();
                                }),
                        )
                        .child(
                            Button::new("multi-repo-review-clear-selection")
                                .ghost()
                                .xsmall()
                                .label(clear_selection_label.clone())
                                .disabled(selected_count == 0)
                                .on_click(move |_, window, cx| {
                                    selected_for_clear.update(cx, |set, cx| {
                                        set.clear();
                                        cx.notify();
                                    });
                                    window.refresh();
                                }),
                        ),
                );

            let build_combined = {
                let records_rc = std::rc::Rc::clone(&records_rc);
                let selected_indices = selected_indices.clone();
                let title_input = title_input.clone();
                move |cx: &App| -> (String, String) {
                    let selected = selected_indices.read(cx);
                    let chosen: Vec<&MultiRepoReviewCandidate> = records_rc
                        .iter()
                        .enumerate()
                        .filter(|&(idx, _)| selected.contains(&idx))
                        .map(|(_, candidate)| candidate)
                        .collect();
                    let raw_title = title_input.read(cx).value().trim().to_string();
                    let title_opt = (!raw_title.is_empty()).then_some(raw_title.as_str());
                    let inputs: Vec<ReviewMarkdownInput<'_>> = chosen
                        .iter()
                        .map(|candidate| ReviewMarkdownInput {
                            record: &candidate.record,
                            repo_display_name: &candidate.display_name,
                            excerpts: &candidate.excerpts,
                        })
                        .collect();
                    let md = format_multi_repo_review_markdown(&inputs, title_opt);
                    let records_only: Vec<ReviewRecord> =
                        chosen.iter().map(|c| c.record.clone()).collect();
                    let filename =
                        suggested_multi_repo_review_markdown_filename(&records_only, title_opt);
                    (md, filename)
                }
            };

            let build_for_preview = build_combined.clone();
            let build_for_copy = build_combined.clone();
            let build_for_export = build_combined;
            let id_for_preview = dialog_id_for_actions.clone();
            let id_for_copy = dialog_id_for_actions.clone();
            let id_for_export = dialog_id_for_actions.clone();
            let app_for_copy = app_weak.clone();
            let host_for_preview = host.clone();
            let host_for_export = host.clone();
            let copied_toast = copied_toast.clone();

            let footer = DialogFooter::new()
                .child(DialogClose::new().trigger({
                    let cancel_label = cancel_label.clone();
                    move |button| button.label(cancel_label.clone())
                }))
                .child(
                    Button::new("multi-repo-review-preview")
                        .secondary()
                        .label(preview_label.clone())
                        .disabled(selected_count == 0)
                        .on_click(move |_, window, cx| {
                            let (markdown, filename) = build_for_preview(cx);
                            if let Some(id) = id_for_preview.get() {
                                window.close_dialog_by_id(id, cx);
                            } else {
                                window.close_dialog(cx);
                            }
                            open_markdown_preview_dialog(
                                crate::t!("review.multi_export.preview_name").to_string(),
                                filename,
                                markdown,
                                host_for_preview.clone(),
                                window,
                                cx,
                            );
                        }),
                )
                .child(
                    Button::new("multi-repo-review-copy")
                        .secondary()
                        .label(copy_label.clone())
                        .disabled(selected_count == 0)
                        .on_click(move |_, window, cx| {
                            let (markdown, _) = build_for_copy(cx);
                            cx.write_to_clipboard(ClipboardItem::new_string(markdown));
                            let msg = copied_toast.clone();
                            app_for_copy
                                .update(cx, |app, cx| app.notify_review_toast(msg, cx))
                                .ok();
                            if let Some(id) = id_for_copy.get() {
                                window.close_dialog_by_id(id, cx);
                            } else {
                                window.close_dialog(cx);
                            }
                        }),
                )
                .child(
                    DialogAction::new().child(
                        Button::new("multi-repo-review-export")
                            .primary()
                            .label(export_label.clone())
                            .disabled(selected_count == 0)
                            .on_click(move |_, window, cx| {
                                let (markdown, filename) = build_for_export(cx);
                                if let Some(id) = id_for_export.get() {
                                    window.close_dialog_by_id(id, cx);
                                } else {
                                    window.close_dialog(cx);
                                }
                                export_markdown_bytes_to_downloads(
                                    filename,
                                    markdown.into_bytes(),
                                    host_for_export.clone(),
                                    cx,
                                );
                            }),
                    ),
                );

            let body = div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(colors.muted_foreground)
                        .child(subtitle.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(colors.muted_foreground)
                                .child(title_label.clone()),
                        )
                        .child(Input::new(&title_input).small()),
                )
                .child(selection_toolbar)
                .child(
                    div()
                        .w_full()
                        .max_h(px(280.0))
                        .overflow_y_scrollbar()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.background)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(rows),
                );

            dialog
                .width(px(620.0))
                .title(dialog_title.clone())
                .child(body)
                .footer(footer)
        });
        dialog_id.set(Some(opened_id));
    });
}

impl AppShell {
    pub fn restore_review_record(
        &mut self,
        record: &ReviewRecord,
        first_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let common_dir = tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.context.common_dir.clone())
            .unwrap_or_default();

        tab.update(cx, |tab, cx| {
            tab.clear_commit_selection();
            cx.notify();
        });

        let mut is_range = false;
        match &record.target {
            ReviewTarget::Commit { oid } => {
                self.review.branch_context = None;
                if let Some(parsed) = parse_oid_hex(oid) {
                    self.select_commit(parsed, cx);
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
                    self.review.branch_context =
                        branch_name.as_ref().map(|branch| BranchReviewContext {
                            common_dir: common_dir.clone(),
                            branch_ref: format!("refs/heads/{branch}"),
                            branch_name: branch.clone(),
                            base_branch: None,
                            base_oid: base,
                            target_oid: target,
                        });
                    self.select_commit_pair_exact(base, target, cx);
                }
            }
            ReviewTarget::PullRequest { head_oid, .. } => {
                self.review.branch_context = None;
                if let Some(parsed) = parse_oid_hex(head_oid) {
                    self.select_commit(parsed, cx);
                }
            }
        }

        let Some(context) = self.review_context(cx) else {
            return;
        };
        let restored_draft = ReviewDraft {
            key: context.key.clone(),
            repo_id: context.repo_id.clone(),
            submodule_path: context.submodule_path.clone(),
            target: context.target.clone(),
            comments: record.comments.clone(),
            summary: record.summary.clone(),
            selected_reviewees: record.reviewees.clone(),
            verdict: Some(record.verdict),
            updated_at: record.updated_at,
        };
        self.review
            .drafts
            .insert(context.key.clone(), restored_draft);
        self.review.editing_record_id = Some(record.id.clone());
        self.review.editing_record_created_at = Some(record.created_at);
        self.review.active_summary_key = None;
        self.review.pending = None;
        self.review.editing_comment_id = None;
        self.review_panel_collapsed = false;

        let target_file = first_path.or_else(|| {
            record
                .comments
                .first()
                .map(|comment| PathBuf::from(&comment.path))
        });
        if let Some(path) = target_file {
            if is_range {
                self.select_comparison_path(path, cx);
            } else {
                self.select_commit_path(path, cx);
            }
        }

        githunk_logger::app_log::info(
            "review",
            "restore-record",
            format!("{} ({} comments)", record.id, record.comments.len()),
        );
        cx.notify();
    }

    pub fn save_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.saving_review {
            return;
        }
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_review_build_request(&context, &draft, cx);
        let bookmark = if self.review.bookmark_advance
            && let Some(branch) = self.review.branch_context.clone()
            && branch.common_dir == context.common_dir
            && context.pair.is_some_and(|pair| {
                pair.target == branch.target_oid && pair.base == branch.base_oid
            }) {
            Some(branch)
        } else {
            None
        };

        let Some(bundle) = self
            .active_tab()
            .and_then(|tab| self.bundle_for_tab(&tab, cx))
            .or_else(|| self.bundle_for_origin(&self.services.router.default_origin()))
        else {
            return;
        };
        self.review.saving_review = true;
        let review_store = self.review_store();
        let context_key = context.key;
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let record = build_review_record_async(request, &bundle, &*review_store).await;
            let save_result = review_store.save_record(record.clone()).await;
            let result = match save_result {
                Ok(()) => {
                    if let Some(branch) = bookmark {
                        let bookmark_entry = BranchReviewBookmark {
                            repo_common_dir: branch.common_dir,
                            branch_ref: branch.branch_ref,
                            last_reviewed_oid: oid_hex(&branch.target_oid),
                            base_branch: branch.base_branch,
                            last_review_id: record.id.clone(),
                            updated_at: now_ts(),
                        };
                        if let Err(error) = review_store.upsert_bookmark(bookmark_entry).await {
                            githunk_logger::app_log::warn(
                                "review",
                                "save-bookmark",
                                error.to_string(),
                            );
                        }
                    }
                    Ok((context_key, record))
                }
                Err(error) => Err(error),
            };

            let app_weak = this;
            let updated = window_handle
                .update(cx, |_, window, cx| {
                    let _ = app_weak.update(cx, |app, cx| {
                        app.review.saving_review = false;
                        match result {
                            Ok((key, saved)) => {
                                app.finish_save_review(&key, &saved, window, cx);
                            }
                            Err(error) => {
                                githunk_logger::app_log::warn(
                                    "review",
                                    "save-record",
                                    error.to_string(),
                                );
                                app.notify_review_toast(
                                    crate::t!("review.save_failed", error = error.to_string())
                                        .to_string(),
                                    cx,
                                );
                            }
                        }
                    });
                })
                .is_ok();
            if !updated {
                let _ = app_weak.update(cx, |app, _| {
                    app.review.saving_review = false;
                });
            }
        })
        .detach();
    }

    fn finish_save_review(
        &mut self,
        context_key: &str,
        record: &ReviewRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pet_verdict = match record.verdict {
            ReviewVerdict::Approved => githunk_pet::PetReviewVerdict::Approved,
            ReviewVerdict::ChangesRequested => githunk_pet::PetReviewVerdict::ChangesRequested,
            ReviewVerdict::Commented => githunk_pet::PetReviewVerdict::Commented,
        };
        self.pet_git_event(githunk_pet::PetGitEvent::ReviewSubmitted(pet_verdict), cx);
        if let Some(repo) = self.active_repo_info(cx) {
            let verdict = match record.verdict {
                ReviewVerdict::Approved => crate::plugin::ReviewVerdictKind::Approved,
                ReviewVerdict::ChangesRequested => {
                    crate::plugin::ReviewVerdictKind::ChangesRequested
                }
                ReviewVerdict::Commented => crate::plugin::ReviewVerdictKind::Commented,
            };
            self.emit_plugin_event(
                crate::plugin::WorkbenchEvent::ReviewSubmitted {
                    origin: repo.origin,
                    worktree_path: repo.worktree_path,
                    record_id: record.id.clone(),
                    verdict,
                    comment_count: record.comments.len(),
                },
                cx,
            );
        }
        let display_name = self.resolve_review_repo_display_name(
            &record.repo_id,
            record.submodule_path.as_deref(),
            cx,
        );
        githunk_logger::app_log::info(
            "review",
            "save-record",
            format!(
                "{} ({}, {} comments)",
                record.id,
                display_name,
                record.comments.len()
            ),
        );
        self.review.drafts.remove(context_key);
        self.review.editing_record_id = None;
        self.review.editing_record_created_at = None;
        self.review.finish_popover_open = false;
        if self.review.active_summary_key.as_deref() == Some(context_key)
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

    fn notify_review_toast(&mut self, message: String, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.notice = Some(message);
                cx.notify();
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_branch_review_pair(
        &mut self,
        tab: Entity<RepoTab>,
        common_dir: PathBuf,
        branch_ref: String,
        branch_name: String,
        tip: [u8; 20],
        resolved: Option<([u8; 20], Option<String>)>,
        notice: Option<String>,
        cx: &mut Context<Self>,
    ) {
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
            common_dir,
            branch_ref,
            branch_name,
            base_branch,
            base_oid,
            target_oid: tip,
        });
        self.select_commit_pair_exact(base_oid, tip, cx);
        if let Some(notice) = notice {
            self.notify_review_toast(notice, cx);
        }
        cx.notify();
    }

    pub fn start_branch_review(
        &mut self,
        branch_name: String,
        mode: BranchReviewMode,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((tab_id, worktree, generation, context, branches, tips, tip, branch_ref)) = ({
            let tab_ref = tab.read(cx);
            tab_ref.snapshot.as_ref().and_then(|snapshot| {
                let tip = snapshot.ref_tip(&branch_name)?;
                let branch_ref = branch_ref_for(
                    snapshot.branches.as_slice(),
                    &snapshot.remote_branches,
                    &branch_name,
                )?;
                Some((
                    tab_ref.id,
                    tab_ref.active_worktree.clone(),
                    tab_ref.generation,
                    snapshot.context.clone(),
                    snapshot.branches.clone(),
                    snapshot.branch_tips.clone(),
                    tip,
                    branch_ref,
                ))
            })
        }) else {
            self.notify_review_toast(
                crate::t!("review.branch_missing", branch = branch_name.clone()).to_string(),
                cx,
            );
            return;
        };
        let default_base = resolve_default_base(&branches, &tips, &branch_name);
        if matches!(mode, BranchReviewMode::Base) {
            self.apply_branch_review_pair(
                tab,
                context.common_dir,
                branch_ref,
                branch_name,
                tip,
                default_base,
                None,
                cx,
            );
            return;
        }

        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let review_store = self.review_store();
        cx.spawn(async move |this, cx| {
            let bookmark = review_store
                .bookmark_for(context.common_dir.clone(), branch_ref.clone())
                .await
                .ok()
                .flatten();
            let mut notice: Option<String> = None;
            let from_bookmark = if let Some(bookmark) = bookmark.as_ref()
                && let Some(last) = parse_oid_hex(&bookmark.last_reviewed_oid)
            {
                match bundle
                    .read
                    .is_ancestor_oid(context.clone(), last, tip)
                    .await
                {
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
                        bundle
                            .read
                            .merge_base_oid(context.clone(), oid_hex(&last), oid_hex(&tip))
                            .await
                            .ok()
                            .flatten()
                            .map(|base| (base, bookmark.base_branch.clone()))
                    }
                    Err(_) => None,
                }
            } else {
                None
            };
            let resolved = from_bookmark.or(default_base);
            let _ = this.update(cx, |app, cx| {
                let is_current = app.repository_tab(tab_id, cx).is_some_and(|current| {
                    let tab_ref = current.read(cx);
                    tab_ref.active_worktree == worktree && tab_ref.generation == generation
                });
                if !is_current {
                    return;
                }
                app.apply_branch_review_pair(
                    tab,
                    context.common_dir,
                    branch_ref,
                    branch_name,
                    tip,
                    resolved,
                    notice,
                    cx,
                );
            });
        })
        .detach();
    }

    fn select_commit_pair_exact(
        &mut self,
        base: [u8; 20],
        target: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        self.review.active_popover = None;
        self.review.pending_jump_popover = None;
        let Some(tab) = self.active_tab() else {
            return;
        };
        tab.update(cx, |tab, cx| {
            tab.compare_commit_pair(base, target);
            cx.notify();
        });
        if let Some((index, _, _)) = self.commit_row_position(target, cx) {
            self.reveal_commit_lane(index, cx);
        }
        self.sync_commit_file_tree(cx);
        let comparison = Comparison::Commits(CommitPair::new(base, target));
        self.load_comparison_files(tab.clone(), comparison, cx);
        self.load_comparison_diff(tab, cx);
        cx.notify();
    }

    pub fn clear_branch_bookmark(&mut self, branch_name: String, cx: &mut Context<Self>) {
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
        let review_store = self.review_store();
        cx.spawn(async move |this, cx| {
            match review_store
                .remove_bookmark(common_dir, branch_ref.clone())
                .await
            {
                Ok(_) => {
                    let _ = this.update(cx, |app, cx| {
                        if app
                            .review
                            .branch_context
                            .as_ref()
                            .is_some_and(|branch| branch.branch_ref == branch_ref)
                        {
                            app.review.branch_context = None;
                        }
                        app.notify_review_toast(
                            crate::t!("review.bookmark.cleared").to_string(),
                            cx,
                        );
                        cx.notify();
                    });
                }
                Err(error) => {
                    githunk_logger::app_log::warn("review", "clear-bookmark", error.to_string())
                }
            }
        })
        .detach();
    }
}

enum ReviewTabCoverageInput {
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

struct ReviewBuildRequest {
    repo_id: String,
    submodule_path: Option<String>,
    work_dir: Option<PathBuf>,
    target: ReviewTarget,
    draft: ReviewDraft,
    editing_id: Option<(String, i64)>,
    coverage: ReviewTabCoverageInput,
    reviewer_fallback: String,
    use_draft_timestamp: bool,
}

struct MultiRepoReviewCandidateInput {
    request: ReviewBuildRequest,
    bundle: std::rc::Rc<githunk_backend::RepoServiceBundle>,
    display_name: String,
    work_dir: Option<PathBuf>,
    workspace_id: Option<String>,
    workspace_name: Option<String>,
}

async fn resolve_configured_reviewer(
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

async fn build_review_record_async(
    request: ReviewBuildRequest,
    bundle: &githunk_backend::RepoServiceBundle,
    store: &dyn githunk_plugin_review_api::AsyncReviewStore,
) -> ReviewRecord {
    build_review_record_with_cache(request, bundle, store, None).await
}

async fn build_review_record_with_cache(
    request: ReviewBuildRequest,
    bundle: &githunk_backend::RepoServiceBundle,
    store: &dyn githunk_plugin_review_api::AsyncReviewStore,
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

/// Extracts code excerpts for review comments directly from Git diffs on demand.
///
/// Falls back gracefully to an empty map (file path + line range only in
/// Markdown) if the repository directory, commit, or diff is unavailable.
pub async fn extract_excerpts_async(
    bundle: &githunk_backend::RepoServiceBundle,
    work_dir: Option<&Path>,
    target: &ReviewTarget,
    comments: &[ReviewComment],
) -> HashMap<String, String> {
    let mut excerpts = HashMap::new();
    if comments.is_empty() {
        return excerpts;
    }

    // Reuse persisted code excerpts first so exports still include snippets
    // even if the local or remote repository has been removed.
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
            let Some(oid) = parse_oid_hex(oid) else {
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
            let (Some(base), Some(target)) = (parse_oid_hex(base_oid), parse_oid_hex(target_oid))
            else {
                return excerpts;
            };
            bundle
                .read
                .load_commit_pair_file_diffs(repo_ctx, CommitPair::new(base, target), changes)
                .await
        }
        ReviewTarget::PullRequest { head_oid, .. } => {
            let Some(oid) = parse_oid_hex(head_oid) else {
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
        if let Some(excerpt) = extract_code_excerpt_from_rows(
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

pub fn extract_code_excerpt_from_rows(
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

pub(super) fn export_file_bytes_with_host(
    log_scope: &'static str,
    filename: String,
    bytes: Vec<u8>,
    host: Arc<dyn githunk_platform::AppHost>,
    cx: &mut App,
) {
    if !host.capabilities().can_pick_local_paths {
        // Browser hosts trigger downloads via DOM APIs on the UI thread and do
        // not support native save-path pickers.
        let dest = PathBuf::from(&filename);
        match host.write_exported_file(&dest, &bytes) {
            Ok(()) => {
                githunk_logger::app_log::info(log_scope, "export", dest.display().to_string());
            }
            Err(error) => {
                githunk_logger::app_log::warn(
                    log_scope,
                    "export-failed",
                    format!("{}: {error}", dest.display()),
                );
            }
        }
        return;
    }

    let initial_dir = host
        .default_export_dir()
        .unwrap_or_else(|| PathBuf::from("."));
    let receiver = cx.prompt_for_new_path(&initial_dir, Some(&filename));
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(dest))) = receiver.await else {
            return;
        };
        let write_path = dest.clone();
        let result = cx
            .background_executor()
            .spawn(async move { host.write_exported_file(&write_path, &bytes) })
            .await;
        match result {
            Ok(()) => {
                githunk_logger::app_log::info(log_scope, "export", dest.display().to_string());
            }
            Err(error) => {
                githunk_logger::app_log::warn(
                    log_scope,
                    "export-failed",
                    format!("{}: {error}", dest.display()),
                );
            }
        }
    })
    .detach();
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
    use gpui_kit::assets::IconName as AssetIconName;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::scroll::ScrollableElement as _;
    use gpui_kit::component::text::TextView;
    use gpui_kit::component::{ActiveTheme as _, Icon};
    use gpui_kit::{ClipboardItem, SharedString, div, px};

    let md_shared: SharedString = markdown.clone().into();
    let dialog_title = crate::t!("review.preview_title", name = title).to_string();
    let dialog_id = std::rc::Rc::new(std::cell::Cell::new(None));
    let dialog_id_for_close = dialog_id.clone();
    let opened_id = window.open_dialog(cx, move |dialog, _window, cx| {
        let dialog_id_for_close = dialog_id_for_close.clone();
        let colors = cx.theme().colors;
        let md_for_copy = markdown.clone();
        let md_for_export = markdown.clone();
        let file_for_export = filename.clone();
        let host_for_export = host.clone();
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
                                    host_for_export.clone(),
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("review-preview-close")
                            .label(crate::t!("common.dismiss").to_string())
                            .primary()
                            .on_click(move |_, window, cx| {
                                if let Some(id) = dialog_id_for_close.get() {
                                    window.close_dialog_by_id(id, cx);
                                } else {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
    dialog_id.set(Some(opened_id));
}

fn resolve_default_base<S: AsRef<str>>(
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

fn branch_ref_for<S: AsRef<str>>(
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

fn now_ts() -> i64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[derive(Clone, Debug)]
struct MultiRepoReviewCandidate {
    record: ReviewRecord,
    excerpts: HashMap<String, String>,
    display_name: String,
    workspace_id: Option<String>,
    workspace_name: Option<String>,
    selected: bool,
}

fn review_target_dedup_key(target: &ReviewTarget) -> String {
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

fn finalize_multi_repo_review_candidates(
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

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use githunk_plugin_review_api::{
        ReviewAuthorRef, ReviewCategory, ReviewComment, ReviewRecord, ReviewSeverity, ReviewSource,
        ReviewTarget, ReviewVerdict,
    };
    use githunk_review_model::{DiffRow, LineKind};

    use super::{
        MultiRepoReviewCandidate, branch_ref_for, extract_code_excerpt_from_rows,
        extract_excerpts_async, finalize_multi_repo_review_candidates,
        format_review_repo_breadcrumb, smart_default_verdict, submodule_relative_path,
    };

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
            code_excerpt: None,
            severity: ReviewSeverity::Blocker,
            category: ReviewCategory::Bug,
            body: "fix".into(),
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

    #[test]
    fn formats_repo_and_submodule_breadcrumb() {
        assert_eq!(format_review_repo_breadcrumb("GitHunk", None), "GitHunk");
        assert_eq!(
            format_review_repo_breadcrumb("GitHunk", Some("")),
            "GitHunk"
        );
        assert_eq!(
            format_review_repo_breadcrumb("GitHunk", Some("vendor/lib")),
            "GitHunk / vendor/lib"
        );
    }

    #[test]
    fn computes_submodule_relative_path_only_when_nested() {
        let root = Path::new("/tmp/nonexistent-root");
        let sub = Path::new("/tmp/nonexistent-root/vendor/lib");
        assert_eq!(submodule_relative_path(root, sub, false), None);
        assert_eq!(
            submodule_relative_path(root, sub, true).as_deref(),
            Some("vendor/lib")
        );
        assert_eq!(submodule_relative_path(root, root, true), None);
    }

    #[gpui_kit::test]
    fn extract_excerpts_from_git_falls_back_cleanly_when_repo_missing(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let comment = ReviewComment {
            id: "c1".into(),
            path: "src/lib.rs".into(),
            side: Some("modified".into()),
            start_line: Some(1),
            end_line: Some(2),
            code_excerpt: None,
            severity: ReviewSeverity::Suggestion,
            category: ReviewCategory::General,
            body: "note".into(),
            target_author: None,
            resolved: false,
            created_at: 1,
        };
        let target = ReviewTarget::Commit {
            oid: "1111111111111111111111111111111111111111".into(),
        };
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_bg = slot.clone();
        cx.spawn(move |_| async move {
            let bundle = githunk_backend::RepoServiceBundle::noop();
            let excerpts = extract_excerpts_async(
                &bundle,
                Some(Path::new("/tmp/githunk-does-not-exist-repo")),
                &target,
                &[comment],
            )
            .await;
            *slot_bg.borrow_mut() = Some(excerpts);
        })
        .detach();
        cx.run_until_parked();
        assert!(
            slot.borrow()
                .as_ref()
                .expect("async excerpt task finished")
                .is_empty()
        );
    }

    fn test_candidate(
        id: &str,
        repo_id: &str,
        submodule_path: Option<&str>,
        target: ReviewTarget,
        display_name: &str,
        workspace_id: Option<&str>,
        updated_at: i64,
    ) -> MultiRepoReviewCandidate {
        MultiRepoReviewCandidate {
            record: ReviewRecord {
                id: id.into(),
                source: ReviewSource::Local,
                repo_id: repo_id.into(),
                submodule_path: submodule_path.map(str::to_owned),
                target,
                reviewer: ReviewAuthorRef {
                    name: "Reviewer".into(),
                    email: "r@example.com".into(),
                },
                reviewees: Vec::new(),
                verdict: ReviewVerdict::Commented,
                summary: String::new(),
                comments: Vec::new(),
                total_files: 0,
                covered_commits: 0,
                covered_insertions: 0,
                covered_deletions: 0,
                created_at: updated_at,
                updated_at,
            },
            excerpts: std::collections::HashMap::new(),
            display_name: display_name.into(),
            workspace_id: workspace_id.map(str::to_owned),
            workspace_name: workspace_id.map(|id| format!("WS-{id}")),
            selected: false,
        }
    }

    #[test]
    fn multi_repo_draft_candidates_dedupe_sort_and_select_workspace() {
        let commit_a = ReviewTarget::Commit {
            oid: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
        };
        let commit_b = ReviewTarget::Commit {
            oid: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
        };
        let range_c = ReviewTarget::CommitRange {
            base_oid: "1111111111111111111111111111111111111111".into(),
            target_oid: "2222222222222222222222222222222222222222".into(),
            branch_name: Some("feat/x".into()),
        };

        let raw = vec![
            test_candidate(
                "draft-old",
                "repo-1",
                None,
                commit_a.clone(),
                "App",
                Some("ws1"),
                400,
            ),
            test_candidate(
                "draft-new",
                "repo-1",
                Some(""),
                commit_a,
                "App",
                Some("ws1"),
                500,
            ),
            test_candidate(
                "draft-sub",
                "repo-1",
                Some("libs/core"),
                commit_b.clone(),
                "App / libs/core",
                Some("ws1"),
                600,
            ),
            test_candidate(
                "draft-r2",
                "repo-2",
                None,
                range_c,
                "Backend",
                Some("ws1"),
                700,
            ),
            test_candidate(
                "draft-r3",
                "repo-3",
                None,
                commit_b,
                "Infra",
                Some("ws2"),
                300,
            ),
        ];

        let result = finalize_multi_repo_review_candidates(raw, Some("ws1"));
        let ids: Vec<&str> = result.iter().map(|c| c.record.id.as_str()).collect();
        assert_eq!(ids, vec!["draft-r2", "draft-sub", "draft-new", "draft-r3"]);
        let selected: Vec<bool> = result.iter().map(|c| c.selected).collect();
        assert_eq!(selected, vec![true, true, true, false]);
    }

    #[test]
    fn multi_repo_draft_candidates_fallback_selects_all_when_no_preferred_match() {
        let target = ReviewTarget::Commit {
            oid: "cccccccccccccccccccccccccccccccccccccccc".into(),
        };

        let no_match = finalize_multi_repo_review_candidates(
            vec![
                test_candidate("d1", "repo-1", None, target.clone(), "A", Some("ws2"), 100),
                test_candidate("d2", "repo-2", None, target.clone(), "B", None, 200),
            ],
            Some("ws1"),
        );
        assert!(no_match.iter().all(|c| c.selected));

        let no_ws = finalize_multi_repo_review_candidates(
            vec![
                test_candidate("d1", "repo-1", None, target.clone(), "A", Some("ws1"), 100),
                test_candidate("d2", "repo-2", None, target, "B", Some("ws2"), 200),
            ],
            None,
        );
        assert!(no_ws.iter().all(|c| c.selected));
    }

    #[gpui_kit::test]
    fn export_writes_directly_when_host_cannot_pick_local_paths(cx: &mut gpui_kit::TestAppContext) {
        use std::path::PathBuf;
        use std::sync::{Arc, Mutex};

        struct RecordingWebLikeHost(Mutex<Vec<(PathBuf, Vec<u8>)>>);

        impl githunk_platform::AppHost for RecordingWebLikeHost {
            fn capabilities(&self) -> githunk_platform::HostCapabilities {
                githunk_platform::HostCapabilities::web()
            }

            fn write_exported_file(
                &self,
                path: &std::path::Path,
                contents: &[u8],
            ) -> Result<(), githunk_platform::PlatformError> {
                self.0
                    .lock()
                    .expect("lock exported files")
                    .push((path.to_path_buf(), contents.to_vec()));
                Ok(())
            }
        }

        let host = Arc::new(RecordingWebLikeHost(Mutex::new(Vec::new())));
        let host_dyn: Arc<dyn githunk_platform::AppHost> = host.clone();
        cx.update(|cx| {
            super::export_markdown_bytes_to_downloads(
                "review-demo.md".to_owned(),
                b"# Review".to_vec(),
                host_dyn,
                cx,
            );
        });
        let recorded = host.0.lock().expect("lock exported files");
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].0, PathBuf::from("review-demo.md"));
        assert_eq!(recorded[0].1, b"# Review");
    }
}
