use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use githunk_diff::{
    DiffDocument, DiffInlineUnit, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
    DiffSourceLine, ExpandDirection, LineKind, NativeDiffEvent, NativeDiffState,
};
use githunk_file_tree::{
    FileEntry, FileTreeView, build_file_entry_items, file_expansion_ids, paths_all_expanded,
    selected_tree_item_id,
};
use githunk_plugin_forge_api::{
    ForgeProvider, ForgeRepoRef, InlineReviewComment, PrChangedFile, PrReviewThread,
    PullRequestSummary, ReviewDecision, SubmitReviewRequest,
};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::tree::{TreeEvent, TreeState};
use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription, Window};

use super::{
    PendingInlineComment, build_pr_diff_document, diff_side_to_pr_side, pr_side_to_diff_side,
};
use rust_i18n::t;

use crate::accounts::is_auth_recoverable_error;

pub type OnPrReviewSubmittedFn = Rc<dyn Fn(u64, ReviewDecision, &mut App)>;
pub type OnOpenAuthFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type OnClosePrReviewFn = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub(super) struct ActiveInlineComposer {
    pub(super) range: DiffLineRange,
    pub(super) input: Entity<TextareaState>,
}

/// Stateful controller and workspace view for multi-file PR / MR Code Review.
pub struct PrReviewWorkspaceView {
    pub(super) provider: Rc<dyn ForgeProvider>,
    pub(super) repo: ForgeRepoRef,
    pub(super) pr: PullRequestSummary,
    pub(super) head_sha: Option<String>,
    pub(super) pr_node_id: Option<String>,
    pub(super) authenticated: bool,
    pub(super) on_open_auth: OnOpenAuthFn,
    pub(super) on_submitted: OnPrReviewSubmittedFn,
    pub(super) on_close: Option<OnClosePrReviewFn>,
    pub(super) diff_host: Option<Rc<dyn githunk_plugin_api::WorkbenchDiffHost>>,

    pub(super) files: Vec<PrChangedFile>,
    pub(super) active_file_path: Option<String>,
    pub(super) threads: Vec<PrReviewThread>,
    pub(super) pending_comments: Vec<PendingInlineComment>,
    pub(super) next_pending_id: u64,
    pub(super) diff_state: Entity<NativeDiffState>,
    pub(super) file_tree_state: Entity<TreeState>,
    pub(super) file_tree_view: FileTreeView,
    pub(super) file_tree_expanded: HashSet<SharedString>,
    pub(super) multi_file: bool,
    pub(super) full_context: bool,
    pub(super) inline_unit: Option<DiffInlineUnit>,
    pub(super) diff_search: githunk_diff::DiffSearchState,
    pub(super) search_left_input: Entity<InputState>,
    pub(super) search_right_input: Entity<InputState>,
    _search_left_sub: Subscription,
    _search_right_sub: Subscription,
    _file_tree_sub: Subscription,
    _diff_scroll_sub: Subscription,

    pub(super) active_composer: Option<ActiveInlineComposer>,
    pub(super) _active_composer_obs: Option<Subscription>,
    pub(super) active_reply_thread: Option<String>,
    pub(super) reply_inputs: HashMap<String, Entity<TextareaState>>,
    pub(super) _reply_input_obs: HashMap<String, Subscription>,
    pub(super) expanded_resolved_threads: HashSet<String>,
    pub(super) expanded_outdated_hunks: HashSet<String>,

    pub(super) inspector: super::inspector::PrReviewInspectorState,
    pub(super) decision: ReviewDecision,
    pub(super) summary_input: Entity<TextareaState>,
    pub(super) submitting_review: bool,

    pub(super) loading: bool,
    pub(super) error: Option<String>,
    pub(super) error_needs_auth: bool,
    pub(super) status: Option<String>,
    pub(super) in_flight_threads: HashSet<String>,
    pub(super) loading_gaps: HashSet<(usize, usize)>,
    pub(super) cached_blobs: lru::LruCache<String, CachedBlobEntry>,
    pub(super) cached_blobs_bytes: usize,
}

type CachedBlobEntry = (Arc<Vec<Arc<str>>>, usize);

const PR_REVIEW_BLOB_CACHE_CAP: usize = 16;
const PR_REVIEW_BLOB_CACHE_MAX_BYTES: usize = 8 * 1024 * 1024;

impl PrReviewWorkspaceView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        provider: Rc<dyn ForgeProvider>,
        repo: ForgeRepoRef,
        pr: PullRequestSummary,
        head_sha: Option<String>,
        pr_node_id: Option<String>,
        authenticated: bool,
        on_open_auth: OnOpenAuthFn,
        on_submitted: OnPrReviewSubmittedFn,
        on_close: Option<OnClosePrReviewFn>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let diff_state = cx.new(|cx| {
            NativeDiffState::new(DiffDocument::empty(), cx)
                .with_show_file_headers(true)
                .with_sticky_header(true)
                .with_bottom_spacer(true)
        });
        let file_tree_state = cx.new(|cx| TreeState::new(cx));
        let _file_tree_sub = cx.subscribe(&file_tree_state, |view, _, event: &TreeEvent, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    view.file_tree_expanded.insert(id.clone());
                }
                TreeEvent::Collapsed(id) => {
                    view.file_tree_expanded.remove(id);
                }
            }
            cx.notify();
        });
        let _diff_scroll_sub = cx.subscribe(&diff_state, |view, state, event, cx| {
            if !view.multi_file {
                return;
            }
            if matches!(event, NativeDiffEvent::Scrolled) {
                let path = {
                    let ds = state.read(cx);
                    ds.sticky_file().map(|(_, p)| p).or_else(|| {
                        ds.top_visible_line(DiffSide::Modified)
                            .or_else(|| ds.top_visible_line(DiffSide::Original))
                            .map(|p| p.path().to_owned())
                    })
                };
                if let Some(path) = path
                    && view.active_file_path.as_deref() != Some(path.as_str())
                {
                    view.active_file_path = Some(path.clone());
                    let id = selected_tree_item_id(std::path::Path::new(&path), false);
                    view.file_tree_state.update(cx, |tree, cx| {
                        if let Some(ix) = tree.index_of(&id) {
                            tree.set_selected_index(Some(ix), cx);
                        }
                    });
                    cx.notify();
                }
            }
        });
        let search_left_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(githunk_diff::diff_search_placeholder())
        });
        let search_right_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(githunk_diff::diff_search_placeholder())
        });
        let _search_left_sub =
            cx.subscribe(&search_left_input, |view, input, event, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    view.handle_search_input_change(DiffSide::Original, query, cx);
                }
                InputEvent::PressEnter { shift, .. } => {
                    view.step_search(DiffSide::Original, !shift, cx);
                }
                _ => {}
            });
        let _search_right_sub =
            cx.subscribe(&search_right_input, |view, input, event, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    view.handle_search_input_change(DiffSide::Modified, query, cx);
                }
                InputEvent::PressEnter { shift, .. } => {
                    view.step_search(DiffSide::Modified, !shift, cx);
                }
                _ => {}
            });
        let summary_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(
                    githunk_comment_ui::DEFAULT_COMPOSER_MIN_ROWS,
                    githunk_comment_ui::DEFAULT_COMPOSER_MAX_ROWS,
                )
                .placeholder(t!("forge.pr_review.summary_placeholder").to_string())
                .soft_wrap(true)
        });

        let mut this = Self {
            provider,
            repo,
            pr,
            head_sha,
            pr_node_id,
            authenticated,
            on_open_auth,
            on_submitted,
            on_close,
            diff_host: None,
            files: Vec::new(),
            active_file_path: None,
            threads: Vec::new(),
            pending_comments: Vec::new(),
            next_pending_id: 1,
            diff_state,
            file_tree_state,
            file_tree_view: FileTreeView::Tree,
            file_tree_expanded: HashSet::new(),
            multi_file: true,
            full_context: false,
            inline_unit: Some(DiffInlineUnit::Word),
            diff_search: githunk_diff::DiffSearchState::default(),
            search_left_input,
            search_right_input,
            _search_left_sub,
            _search_right_sub,
            _file_tree_sub,
            _diff_scroll_sub,
            active_composer: None,
            _active_composer_obs: None,
            active_reply_thread: None,
            reply_inputs: HashMap::new(),
            _reply_input_obs: HashMap::new(),
            expanded_resolved_threads: HashSet::new(),
            expanded_outdated_hunks: HashSet::new(),
            inspector: super::inspector::PrReviewInspectorState::default(),
            decision: ReviewDecision::Comment,
            summary_input,
            submitting_review: false,
            loading: true,
            error: None,
            error_needs_auth: false,
            status: None,
            in_flight_threads: HashSet::new(),
            loading_gaps: HashSet::new(),
            cached_blobs: lru::LruCache::new(
                std::num::NonZeroUsize::new(PR_REVIEW_BLOB_CACHE_CAP).expect("nonzero cap"),
            ),
            cached_blobs_bytes: 0,
        };
        this.load_review_data(cx);
        this
    }

    pub fn load_review_data(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        self.error_needs_auth = false;
        let provider = Rc::clone(&self.provider);
        let repo = self.repo.clone();
        let number = self.pr.number;
        cx.spawn(async move |this, cx| {
            let result = provider.get_pull_request_review_data(&repo, number).await;
            let _ = this.update(cx, |view, cx| {
                view.loading = false;
                match result {
                    Ok(data) => {
                        if let Some(node_id) = data.pr_node_id {
                            view.pr_node_id = Some(node_id);
                        }
                        view.active_file_path = view
                            .active_file_path
                            .clone()
                            .filter(|p| data.files.iter().any(|f| &f.path == p))
                            .or_else(|| data.files.first().map(|f| f.path.clone()));
                        view.files = data.files;
                        view.threads = data.threads;
                        if view.file_tree_expanded.is_empty() {
                            view.file_tree_expanded = file_expansion_ids(
                                view.files.iter().map(|f| std::path::Path::new(&f.path)),
                                "",
                            );
                        }
                        view.sync_file_tree(cx);
                        view.rebuild_diff_document(cx);
                        view.error = None;
                    }
                    Err(err) => {
                        view.error_needs_auth = is_auth_recoverable_error(&err);
                        view.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        self.diff_state.update(cx, |ds, cx| ds.set_mode(mode, cx));
        self.sync_search_for_current_diff(cx);
        cx.notify();
    }

    pub fn toggle_full_context(&mut self, cx: &mut Context<Self>) {
        self.full_context = !self.full_context;
        let full = self.full_context;
        self.diff_state.update(cx, |ds, cx| {
            if full {
                ds.set_context_lines(None, cx);
                ds.expand_unchanged(cx);
            } else {
                ds.set_context_lines(Some(3), cx);
                ds.collapse_unchanged(cx);
            }
        });
        cx.notify();
    }

    pub fn set_inline_unit(&mut self, unit: Option<DiffInlineUnit>, cx: &mut Context<Self>) {
        self.inline_unit = unit;
        self.diff_state
            .update(cx, |ds, cx| ds.set_inline_unit(unit, cx));
        cx.notify();
    }

    pub fn rebuild_diff_document(&mut self, cx: &mut Context<Self>) {
        let doc = if self.multi_file || self.files.len() <= 1 {
            build_pr_diff_document(&self.files)
        } else if let Some(active) = self.active_file_path.as_deref() {
            let subset: Vec<PrChangedFile> = self
                .files
                .iter()
                .filter(|f| f.path == active)
                .cloned()
                .collect();
            build_pr_diff_document(&subset)
        } else {
            build_pr_diff_document(&self.files)
        };
        let full_context = self.full_context;
        let inline_unit = self.inline_unit;
        self.diff_state.update(cx, |ds, cx| {
            ds.set_document(doc, cx);
            ds.set_inline_unit(inline_unit, cx);
            if full_context {
                ds.set_context_lines(None, cx);
                ds.expand_unchanged(cx);
            }
        });
        self.sync_search_for_current_diff(cx);
    }

    pub fn toggle_multi_file(&mut self, cx: &mut Context<Self>) {
        self.multi_file = !self.multi_file;
        let target_path = self.active_file_path.clone();
        self.rebuild_diff_document(cx);
        if self.multi_file
            && let Some(path) = target_path
        {
            self.diff_state.update(cx, |ds, cx| {
                ds.scroll_to_file(&path, cx);
            });
        }
        cx.notify();
    }

    pub fn sync_file_tree(&mut self, cx: &mut Context<Self>) {
        let entries: Vec<FileEntry> = self
            .files
            .iter()
            .map(|f| {
                let mut entry = FileEntry::new(f.path.clone());
                if let Some(prev) = f.previous_path.as_deref()
                    && prev != f.path.as_str()
                {
                    entry = entry.with_display_label(format!("{prev} → {}", f.path));
                }
                entry
            })
            .collect();
        let items =
            build_file_entry_items(&entries, &self.file_tree_expanded, self.file_tree_view, "");
        let selected_id = self
            .active_file_path
            .as_deref()
            .map(|p| selected_tree_item_id(std::path::Path::new(p), false));
        self.file_tree_state.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            if let Some(id) = selected_id.as_ref() {
                let ix = tree.index_of(id);
                tree.set_selected_index(ix, cx);
            }
        });
    }

    pub fn set_file_tree_view(&mut self, view: FileTreeView, cx: &mut Context<Self>) {
        if self.file_tree_view == view {
            return;
        }
        self.file_tree_view = view;
        self.sync_file_tree(cx);
        cx.notify();
    }

    pub fn set_all_files_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        if expanded {
            self.file_tree_expanded =
                file_expansion_ids(self.files.iter().map(|f| std::path::Path::new(&f.path)), "");
        } else {
            self.file_tree_expanded.clear();
        }
        self.sync_file_tree(cx);
        cx.notify();
    }

    pub fn file_tree_all_expanded(&self) -> bool {
        paths_all_expanded(
            self.files.iter().map(|f| std::path::Path::new(&f.path)),
            &self.file_tree_expanded,
            "",
        )
    }

    pub fn select_file(&mut self, path: String, cx: &mut Context<Self>) {
        self.active_file_path = Some(path.clone());
        let id = selected_tree_item_id(std::path::Path::new(&path), false);
        self.file_tree_state.update(cx, |tree, cx| {
            if let Some(ix) = tree.index_of(&id) {
                tree.set_selected_index(Some(ix), cx);
            }
        });
        if self.multi_file {
            self.diff_state.update(cx, |ds, cx| {
                ds.scroll_to_file(&path, cx);
            });
        } else {
            self.rebuild_diff_document(cx);
        }
        cx.notify();
    }

    pub fn toggle_file_tree(&mut self, cx: &mut Context<Self>) {
        self.inspector.files_collapsed = !self.inspector.files_collapsed;
        cx.notify();
    }

    pub fn begin_inline_comment(
        &mut self,
        range: DiffLineRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(
                    githunk_comment_ui::DEFAULT_COMPOSER_MIN_ROWS,
                    githunk_comment_ui::DEFAULT_COMPOSER_MAX_ROWS,
                )
                .placeholder(t!("forge.pr_review.inline_placeholder").to_string())
                .soft_wrap(true)
        });
        self._active_composer_obs = Some(cx.observe(&input, |_, _, cx| cx.notify()));
        self.active_composer = Some(ActiveInlineComposer { range, input });
        self.status = None;
        cx.notify();
    }

    pub fn cancel_inline_comment(&mut self, cx: &mut Context<Self>) {
        self.active_composer = None;
        self._active_composer_obs = None;
        cx.notify();
    }

    pub fn insert_suggestion_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(composer) = self.active_composer.as_ref() else {
            return;
        };
        let snippet = self.extract_lines_for_range(&composer.range, cx);
        let block = if snippet.is_empty() {
            "```suggestion\n\n```".to_owned()
        } else {
            format!("```suggestion\n{snippet}\n```")
        };
        composer.input.update(cx, |ta, cx| {
            let current = ta.value().to_string();
            let next = if current.trim().is_empty() {
                block
            } else {
                format!("{current}\n{block}")
            };
            ta.set_value(next, window, cx);
        });
        cx.notify();
    }

    pub(super) fn extract_lines_for_range(&self, range: &DiffLineRange, cx: &App) -> String {
        let ds = self.diff_state.read(cx);
        let Some(file) = ds.document().file(range.path()) else {
            return String::new();
        };
        let side = range.end_side();
        let lo = range.start_line().min(range.end_line());
        let hi = range.start_line().max(range.end_line());
        let mut lines = Vec::new();
        for (pos, text) in file.source_lines() {
            if pos.side() == side && pos.line() >= lo && pos.line() <= hi {
                lines.push(text.to_owned());
            }
        }
        lines.join("\n")
    }

    pub fn commit_pending_comment(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(composer) = self.active_composer.take() else {
            return false;
        };
        let body = composer.input.read(cx).value().trim().to_owned();
        if body.is_empty() {
            self.active_composer = Some(composer);
            return false;
        }
        self._active_composer_obs = None;
        let range = composer.range;
        let end_side = diff_side_to_pr_side(range.end_side());
        let start_side_diff = range.start_side();
        let start_line_raw = range.start_line().min(range.end_line()) as u32;
        let end_line_raw = range.start_line().max(range.end_line()) as u32;
        let (start_side, start_line) = if start_line_raw < end_line_raw {
            (
                Some(diff_side_to_pr_side(start_side_diff)),
                Some(start_line_raw),
            )
        } else {
            (None, None)
        };
        let id = format!("pending-{}", self.next_pending_id);
        self.next_pending_id += 1;
        self.pending_comments.push(PendingInlineComment {
            id,
            path: range.path().to_owned(),
            side: end_side,
            line: end_line_raw,
            start_side,
            start_line,
            body,
        });
        cx.notify();
        true
    }

    pub fn remove_pending_comment(&mut self, id: &str, cx: &mut Context<Self>) {
        self.pending_comments.retain(|c| c.id != id);
        cx.notify();
    }

    pub fn toggle_file_viewed(&mut self, path: String, viewed: bool, cx: &mut Context<Self>) {
        let prev = self
            .files
            .iter()
            .find(|f| f.path == path)
            .map(|f| f.viewed)
            .unwrap_or(!viewed);
        if let Some(file) = self.files.iter_mut().find(|f| f.path == path) {
            file.viewed = viewed;
        }
        self.diff_state.update(cx, |ds, cx| {
            if ds
                .document()
                .file(&path)
                .is_some_and(|f| f.viewed != viewed)
            {
                ds.toggle_file_viewed(&path, cx);
            }
        });
        cx.notify();

        let Some(pr_node_id) = self.pr_node_id.clone() else {
            return;
        };
        if !self.authenticated {
            return;
        }
        let provider = Rc::clone(&self.provider);
        let repo = self.repo.clone();
        let path_req = path.clone();
        cx.spawn(async move |this, cx| {
            let res = provider
                .set_pull_request_file_viewed(&repo, &pr_node_id, &path_req, viewed)
                .await;
            if let Err(err) = res {
                let _ = this.update(cx, |view, cx| {
                    if let Some(file) = view.files.iter_mut().find(|f| f.path == path) {
                        file.viewed = prev;
                    }
                    view.diff_state.update(cx, |ds, cx| {
                        if ds.document().file(&path).is_some_and(|f| f.viewed != prev) {
                            ds.toggle_file_viewed(&path, cx);
                        }
                    });
                    view.error_needs_auth = is_auth_recoverable_error(&err);
                    view.error = Some(err.to_string());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn expand_file_context(
        &mut self,
        file_ix: usize,
        gap_ix: usize,
        direction: ExpandDirection,
        cx: &mut Context<Self>,
    ) {
        let expanded_locally = self.diff_state.update(cx, |ds, cx| {
            ds.expand_context(file_ix, gap_ix, direction, cx)
        });
        if expanded_locally {
            return;
        }
        let Some(head_sha) = self.head_sha.clone() else {
            return;
        };
        let (path, bounds) = {
            let ds = self.diff_state.read(cx);
            let Some(file) = ds.document().files().get(file_ix) else {
                return;
            };
            (file.path.clone(), file.gap_bounds(gap_ix))
        };
        let Some((old_start, new_start, count)) = bounds else {
            return;
        };
        if let Some((blob_lines, _)) = self.cached_blobs.get(&path).cloned() {
            self.inject_gap_from_blob(
                file_ix,
                gap_ix,
                old_start,
                new_start,
                count,
                &blob_lines,
                cx,
            );
            return;
        }
        let key = (file_ix, gap_ix);
        if !self.loading_gaps.insert(key) {
            return;
        }
        let provider = Rc::clone(&self.provider);
        let repo = self.repo.clone();
        cx.spawn(async move |this, cx| {
            let res = provider.get_blob(&repo, &path, &head_sha).await;
            let _ = this.update(cx, |view, cx| {
                view.loading_gaps.remove(&key);
                match res {
                    Ok(content) => {
                        let lines: Arc<Vec<Arc<str>>> = Arc::new(
                            content
                                .lines()
                                .map(|l| Arc::from(l.trim_end_matches('\r')))
                                .collect(),
                        );
                        let entry_bytes: usize = lines.iter().map(|l| l.len()).sum();
                        if entry_bytes <= PR_REVIEW_BLOB_CACHE_MAX_BYTES {
                            if let Some((_, (_, old_bytes))) = view.cached_blobs.pop_entry(&path) {
                                view.cached_blobs_bytes =
                                    view.cached_blobs_bytes.saturating_sub(old_bytes);
                            }
                            while view.cached_blobs_bytes + entry_bytes
                                > PR_REVIEW_BLOB_CACHE_MAX_BYTES
                            {
                                let Some((_, (_, evicted_bytes))) = view.cached_blobs.pop_lru()
                                else {
                                    break;
                                };
                                view.cached_blobs_bytes =
                                    view.cached_blobs_bytes.saturating_sub(evicted_bytes);
                            }
                            view.cached_blobs_bytes += entry_bytes;
                            view.cached_blobs
                                .put(path.clone(), (Arc::clone(&lines), entry_bytes));
                        }
                        view.inject_gap_from_blob(
                            file_ix, gap_ix, old_start, new_start, count, &lines, cx,
                        );
                    }
                    Err(err) => {
                        view.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn inject_gap_from_blob(
        &mut self,
        file_ix: usize,
        gap_ix: usize,
        old_start: usize,
        new_start: usize,
        count: usize,
        blob_lines: &[Arc<str>],
        cx: &mut Context<Self>,
    ) {
        let mut gap_lines = Vec::with_capacity(count);
        for offset in 0..count {
            let new_no = new_start + offset;
            let old_no = old_start + offset;
            if let Some(text) = blob_lines.get(new_no.saturating_sub(1)) {
                gap_lines.push(DiffSourceLine {
                    kind: LineKind::Context,
                    old_line: Some(old_no),
                    new_line: Some(new_no),
                    text: Arc::clone(text),
                    word_highlights: Default::default(),
                });
            }
        }
        self.diff_state.update(cx, |ds, cx| {
            ds.inject_expanded_gap(file_ix, gap_ix, gap_lines, cx);
        });
    }

    pub fn toggle_resolved_expanded(&mut self, thread_id: String, cx: &mut Context<Self>) {
        if !self.expanded_resolved_threads.remove(&thread_id) {
            self.expanded_resolved_threads.insert(thread_id);
        }
        cx.notify();
    }

    pub fn toggle_outdated_hunk(&mut self, thread_id: String, cx: &mut Context<Self>) {
        if !self.expanded_outdated_hunks.remove(&thread_id) {
            self.expanded_outdated_hunks.insert(thread_id);
        }
        cx.notify();
    }

    pub fn open_reply_box(
        &mut self,
        thread_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.reply_inputs.contains_key(&thread_id) {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(
                        githunk_comment_ui::DEFAULT_COMPOSER_MIN_ROWS,
                        githunk_comment_ui::DEFAULT_COMPOSER_MAX_ROWS,
                    )
                    .placeholder(t!("forge.pr_review.reply_placeholder").to_string())
                    .soft_wrap(true)
            });
            let obs = cx.observe(&input, |_, _, cx| cx.notify());
            self.reply_inputs.insert(thread_id.clone(), input);
            self._reply_input_obs.insert(thread_id.clone(), obs);
        }
        self.active_reply_thread = Some(thread_id);
        cx.notify();
    }

    pub fn close_reply_box(&mut self, cx: &mut Context<Self>) {
        if let Some(thread_id) = self.active_reply_thread.take()
            && let Some(input) = self.reply_inputs.get(&thread_id)
            && input.read(cx).value().trim().is_empty()
        {
            self.reply_inputs.remove(&thread_id);
            self._reply_input_obs.remove(&thread_id);
        }
        cx.notify();
    }

    pub fn submit_reply(&mut self, thread_id: String, cx: &mut Context<Self>) {
        let Some(input) = self.reply_inputs.get(&thread_id).cloned() else {
            return;
        };
        let body = input.read(cx).value().trim().to_owned();
        if body.is_empty() {
            return;
        }
        let Some(root_id) = self
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .and_then(|t| t.root_comment_id())
            .map(ToOwned::to_owned)
        else {
            return;
        };
        let flight_key = format!("reply:{thread_id}");
        if !self.in_flight_threads.insert(flight_key.clone()) {
            return;
        }
        let provider = Rc::clone(&self.provider);
        let repo = self.repo.clone();
        let number = self.pr.number;
        cx.spawn(async move |this, cx| {
            let res = provider
                .reply_to_review_thread(&repo, number, &root_id, &body)
                .await;
            let _ = this.update(cx, |view, cx| {
                view.in_flight_threads.remove(&flight_key);
                match res {
                    Ok(comment) => {
                        if let Some(t) = view.threads.iter_mut().find(|t| t.id == thread_id) {
                            t.comments.push(comment);
                        }
                        view.reply_inputs.remove(&thread_id);
                        if view.active_reply_thread.as_deref() == Some(thread_id.as_str()) {
                            view.active_reply_thread = None;
                        }
                        view.error = None;
                    }
                    Err(err) => {
                        view.error_needs_auth = is_auth_recoverable_error(&err);
                        view.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn toggle_thread_resolved(&mut self, thread_id: String, cx: &mut Context<Self>) {
        let Some(target_resolved) = self
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .map(|t| !t.is_resolved)
        else {
            return;
        };
        let flight_key = format!("resolve:{thread_id}");
        if !self.in_flight_threads.insert(flight_key.clone()) {
            return;
        }
        let provider = Rc::clone(&self.provider);
        let repo = self.repo.clone();
        let number = self.pr.number;
        cx.spawn(async move |this, cx| {
            let res = provider
                .set_review_thread_resolved(&repo, number, &thread_id, target_resolved)
                .await;
            let _ = this.update(cx, |view, cx| {
                view.in_flight_threads.remove(&flight_key);
                match res {
                    Ok(()) => {
                        if let Some(t) = view.threads.iter_mut().find(|t| t.id == thread_id) {
                            t.is_resolved = target_resolved;
                        }
                        if target_resolved {
                            view.expanded_resolved_threads.remove(&thread_id);
                        }
                        view.error = None;
                    }
                    Err(err) => {
                        view.error_needs_auth = is_auth_recoverable_error(&err);
                        view.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn set_finish_panel_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.inspector.finish_tab_active = open;
        if open {
            self.inspector.verdict_collapsed = false;
        }
        cx.notify();
    }

    pub fn set_decision(&mut self, decision: ReviewDecision, cx: &mut Context<Self>) {
        self.decision = decision;
        cx.notify();
    }

    pub fn submit_batch_review(&mut self, cx: &mut Context<Self>) {
        if self.submitting_review {
            return;
        }
        let body = self.summary_input.read(cx).value().trim().to_owned();
        if body.is_empty()
            && self.pending_comments.is_empty()
            && !matches!(self.decision, ReviewDecision::Approve)
        {
            self.error = Some(t!("forge.pr_review.body_or_comment_required").to_string());
            cx.notify();
            return;
        }
        let inline_comments: Vec<InlineReviewComment> = self
            .pending_comments
            .iter()
            .map(|c| InlineReviewComment {
                path: c.path.clone(),
                line: c.line,
                side: Some(c.side),
                start_line: c.start_line,
                start_side: c.start_side,
                body: c.body.clone(),
            })
            .collect();
        let req = SubmitReviewRequest {
            decision: self.decision,
            body,
            commit_id: self.head_sha.clone(),
            inline_comments,
        };
        let decision = self.decision;
        self.submitting_review = true;
        self.error = None;
        let provider = Rc::clone(&self.provider);
        let repo = self.repo.clone();
        let number = self.pr.number;
        cx.spawn(async move |this, cx| {
            let res = provider.submit_review(&repo, number, req).await;
            let _ = this.update(cx, |view, cx| {
                view.submitting_review = false;
                match res {
                    Ok(()) => {
                        let count = view.pending_comments.len();
                        view.pending_comments.clear();
                        view.inspector.finish_tab_active = false;
                        view.status =
                            Some(t!("forge.pr_review.submitted_count", count = count).to_string());
                        (view.on_submitted)(number, decision, cx);
                        view.load_review_data(cx);
                    }
                    Err(err) => {
                        view.error_needs_auth = is_auth_recoverable_error(&err);
                        view.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn thread_anchor_position(thread: &PrReviewThread) -> Option<DiffLinePosition> {
        let line = thread.line?;
        Some(DiffLinePosition::new(
            thread.path.clone(),
            pr_side_to_diff_side(thread.side),
            line as usize,
        ))
    }

    pub(super) fn file_counts(&self, path: &str) -> (usize, usize) {
        let threads = self
            .threads
            .iter()
            .filter(|t| t.path == path && !t.is_resolved)
            .count();
        let pending = self
            .pending_comments
            .iter()
            .filter(|c| c.path == path)
            .count();
        (threads, pending)
    }

    pub fn viewed_progress(&self) -> (usize, usize) {
        let viewed = self.files.iter().filter(|f| f.viewed).count();
        (viewed, self.files.len())
    }
}
