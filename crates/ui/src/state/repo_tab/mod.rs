mod lifecycle;
#[cfg(test)]
mod tests;

mod diff;
mod history;
mod search;
mod selection;
mod types;

use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use githunk_core::GraphLayout;
use githunk_core::{
    CommitHistory, CommitPair, FileChange, FileDiff, HistoryVisibility, RepoOrigin, RepoSnapshot,
};
use lru::LruCache;

use types::commit_author_identity;
pub use types::{
    ActiveDiff, ActiveToolbarOperation, CenterView, CheckoutTarget, CommitAuthor, CompactOidIndex,
    Comparison, RepoUndoAction, RepoUndoEntry, SidebarFolderId, SidebarGroup, UndoPrecheck,
    compute_commit_authors, validate_undo_preconditions,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InFlightPush {
    pub id: u64,
    pub target_key: String,
    pub busy_message: String,
}

#[derive(Clone, Debug)]
pub struct RepoTab {
    pub id: u64,
    /// Origin of this repository tab (`Local`, `Plugin`, `RemoteWeb`, `Virtual`, `Demo`).
    pub origin: RepoOrigin,
    /// Stable top-level tab identifier persisted across restarts.
    pub session_id: String,
    /// Top-level repository root path persisted across restarts (unaffected by
    /// submodule navigation or linked worktree switches).
    pub root_repo_path: PathBuf,
    /// True when `root_repo_path` was explicitly resolved from `ResolvedRepoTarget`
    /// (e.g. a submodule inside a linked worktree) and must not be overwritten.
    root_repo_locked: bool,
    /// Monotonic flag: true once this tab was restored from a saved session or
    /// loaded a valid repository snapshot; never cleared by context switches or parking.
    pub session_confirmed: bool,
    pub path: PathBuf,
    pub active_worktree: PathBuf,
    pub parent_stack: Vec<PathBuf>,
    pub common_dir: Option<PathBuf>,
    pub snapshot: Option<RepoSnapshot>,
    ref_metadata_cache: OnceLock<Arc<crate::ui::commit_graph::RefSlotMetadata>>,
    snapshot_cache: LruCache<PathBuf, RepoSnapshot>,
    pub loading: bool,
    /// True while a background repository refresh is in flight (plus a brief
    /// visual spin floor so fast refreshes still give clear feedback).
    pub refreshing: bool,
    /// True only when the in-flight refresh was explicitly triggered by the user.
    pub manual_refreshing: bool,
    /// True between the head-only bootstrap snapshot and the working-tree scan.
    working_tree_loading: bool,
    /// Last known `(change_count, merge_head)` captured when the tab was parked
    /// so unparking renders the WIP row immediately without waiting for the
    /// asynchronous working-tree scan.
    parked_wip_hint: Option<(usize, Option<[u8; 20]>)>,
    /// True between the head-only bootstrap snapshot and `git for-each-ref refs/heads`.
    local_refs_loading: bool,
    /// True between the head-only bootstrap snapshot and `git for-each-ref refs/remotes refs/tags`.
    remote_refs_loading: bool,
    pub last_git_stamp: Option<u64>,
    pub last_git_meta_stamp: Option<u64>,
    pub busy: Option<String>,
    pub active_toolbar_op: Option<ActiveToolbarOperation>,
    in_flight_pushes: Vec<InFlightPush>,
    next_push_id: u64,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub generation: u64,
    operation_generation: u64,
    diff_generation: u64,
    sidebar_collapsed: bool,
    auto_collapsed_sidebar_for_diff: bool,
    sidebar_revision: u64,
    collapsed_sidebar_groups: HashSet<SidebarGroup>,
    collapsed_sidebar_folders: HashSet<SidebarFolderId>,
    reviews: HashMap<PathBuf, WorktreeReview>,
    pub last_active_seq: u64,
    pub last_active_at: web_time::Instant,
}

type CommitAuthorOids = Arc<HashMap<String, Arc<HashSet<[u8; 20]>>>>;

type BranchOwnersSnapshot = (u64, Arc<Vec<Option<usize>>>);

#[derive(Debug, Default)]
struct BranchOwnersCache(std::sync::Mutex<Option<BranchOwnersSnapshot>>);

impl Clone for BranchOwnersCache {
    fn clone(&self) -> Self {
        let value = self.0.lock().ok().and_then(|guard| guard.clone());
        Self(std::sync::Mutex::new(value))
    }
}

impl BranchOwnersCache {
    fn get(&self, fingerprint: u64) -> Option<Arc<Vec<Option<usize>>>> {
        let guard = self.0.lock().ok()?;
        let (cached_fp, owners) = guard.as_ref()?;
        (*cached_fp == fingerprint).then(|| Arc::clone(owners))
    }

    fn set(&self, fingerprint: u64, owners: Arc<Vec<Option<usize>>>) {
        if let Ok(mut guard) = self.0.lock() {
            *guard = Some((fingerprint, owners));
        }
    }

    fn clear(&self) {
        if let Ok(mut guard) = self.0.lock() {
            *guard = None;
        }
    }
}

const SNAPSHOT_CACHE_CAPACITY: usize = 2;
const COMMIT_FILES_CACHE_CAPACITY: usize = 32;
const COMPARISON_FILES_CACHE_CAPACITY: usize = 8;
const ENCODING_OVERRIDES_CACHE_CAPACITY: usize = 256;
const UNDO_STACK_CAPACITY: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingWipTransition {
    /// Keep the WIP row placeholder visible while refreshed history (containing
    /// the new commit or newly created stash) is still loading.
    Hold {
        change_count: usize,
        merge_head: Option<[u8; 20]>,
    },
    /// Defer inserting the WIP row while refreshed history (removing a popped
    /// stash currently visible in the graph) is still loading.
    Suppress,
}

#[derive(Clone, Debug)]
struct WorktreeReview {
    selected_path: Option<PathBuf>,
    selected_change_staged: bool,
    center_view: CenterView,
    active_diff: Option<ActiveDiff>,
    diff: Option<FileDiff>,
    diff_target: Option<ActiveDiff>,
    diff_request: Option<(ActiveDiff, u64)>,
    commit_message: String,
    /// True when `commit_message` belongs to an in-progress merge, cherry-pick, or revert
    /// transaction so it is cleared automatically once that transaction finishes or aborts.
    commit_message_for_tx: bool,
    no_verify: bool,
    amend: bool,
    push_after_commit: bool,
    history: Option<Arc<CommitHistory>>,
    /// Branch/remote visibility filters narrowing or excluding graph refs.
    history_visibility: HistoryVisibility,
    graph_layout: Option<Arc<GraphLayout>>,
    /// Baseline commit color assignments from full repository visibility so
    /// filtering (Solo / Hide) keeps each commit and line in its original color.
    base_commit_colors: Arc<HashMap<[u8; 20], usize>>,
    history_loaded: bool,
    history_loading: bool,
    history_generation: u64,
    history_target_limit: Option<usize>,
    initial_history_window: usize,
    history_page_step: Option<usize>,
    loaded_history_limit: Option<usize>,
    history_head: Option<[u8; 20]>,
    history_refs: Option<u64>,
    /// The effective visibility filter the loaded history was restricted to, so switching
    /// filters is detected as a stale history instead of a no-op.
    loaded_history_visibility: Option<HistoryVisibility>,
    selected_commits: Vec<[u8; 20]>,
    active_commit: Option<[u8; 20]>,
    selected_commit_path: Option<PathBuf>,
    commit_files: LruCache<[u8; 20], Vec<FileChange>>,
    commit_files_loading: HashSet<[u8; 20]>,
    comparison_pair: Option<CommitPair>,
    comparison_working_tree_oid: Option<[u8; 20]>,
    comparison_selected_path: Option<PathBuf>,
    comparison_files: LruCache<Comparison, Vec<FileChange>>,
    comparison_files_loading: HashSet<Comparison>,
    commit_search_query: String,
    commit_search_options: githunk_core::SearchOptions,
    commit_search_error: Option<String>,
    commit_search_matches: Vec<usize>,
    commit_search_match_index: usize,
    sidebar_search_queries: [String; 6],
    sidebar_search_options: githunk_core::SearchOptions,
    commit_author_filter: HashSet<String>,
    commit_author_matches: Arc<HashSet<[u8; 20]>>,
    commit_authors: OnceLock<Arc<Vec<CommitAuthor>>>,
    commit_author_oids: OnceLock<CommitAuthorOids>,
    commit_index_by_oid: OnceLock<CompactOidIndex>,
    branch_owners_cache: BranchOwnersCache,
    wip_relayout_pending: bool,
    /// Holds the previous WIP display `(change_count, merge_head)` while an
    /// asynchronous WIP lane relayout is in flight for huge (>3k) histories so
    /// the WIP node never flashes on a fallback side lane before snapping.
    wip_relayout_display_hold: Option<(usize, Option<[u8; 20]>)>,
    /// Coordinates WIP row visibility across a commit, stash save, or stash pop
    /// until the refreshed history arrives so the graph does not jump by a row.
    pending_wip_transition: Option<PendingWipTransition>,
    repo_files: Arc<[PathBuf]>,
    repo_files_loaded: bool,
    repo_files_loading: bool,
    file_preview_path: Option<PathBuf>,
    file_preview: Option<githunk_core::RepoFilePreview>,
    file_preview_generation: u64,
    encoding_overrides: LruCache<PathBuf, githunk_core::TextEncoding>,
    undo_stack: Vec<RepoUndoEntry>,
    redo_stack: Vec<RepoUndoEntry>,
}

impl Default for WorktreeReview {
    fn default() -> Self {
        Self {
            selected_path: None,
            selected_change_staged: false,
            center_view: CenterView::default(),
            active_diff: None,
            diff: None,
            diff_target: None,
            diff_request: None,
            commit_message: String::new(),
            commit_message_for_tx: false,
            no_verify: false,
            amend: false,
            push_after_commit: false,
            history: None,
            history_visibility: HistoryVisibility::default(),
            graph_layout: None,
            base_commit_colors: Arc::new(HashMap::new()),
            history_loaded: false,
            history_loading: false,
            history_generation: 0,
            history_target_limit: Some(githunk_core::HISTORY_INITIAL_WINDOW),
            initial_history_window: githunk_core::HISTORY_INITIAL_WINDOW,
            history_page_step: None,
            loaded_history_limit: None,
            history_head: None,
            history_refs: None,
            loaded_history_visibility: None,
            selected_commits: Vec::new(),
            active_commit: None,
            selected_commit_path: None,
            commit_files: LruCache::new(
                NonZeroUsize::new(COMMIT_FILES_CACHE_CAPACITY).expect("nonzero cache capacity"),
            ),
            commit_files_loading: HashSet::new(),
            comparison_pair: None,
            comparison_working_tree_oid: None,
            comparison_selected_path: None,
            comparison_files: LruCache::new(
                NonZeroUsize::new(COMPARISON_FILES_CACHE_CAPACITY).expect("nonzero cache capacity"),
            ),
            comparison_files_loading: HashSet::new(),
            commit_search_query: String::new(),
            commit_search_options: githunk_core::SearchOptions::default(),
            commit_search_error: None,
            commit_search_matches: Vec::new(),
            commit_search_match_index: 0,
            sidebar_search_queries: std::array::from_fn(|_| String::new()),
            sidebar_search_options: githunk_core::SearchOptions::default(),
            commit_author_filter: HashSet::new(),
            commit_author_matches: Arc::default(),
            commit_authors: OnceLock::new(),
            commit_author_oids: OnceLock::new(),
            commit_index_by_oid: OnceLock::new(),
            branch_owners_cache: BranchOwnersCache::default(),
            wip_relayout_pending: false,
            wip_relayout_display_hold: None,
            pending_wip_transition: None,
            repo_files: Arc::from([]),
            repo_files_loaded: false,
            repo_files_loading: false,
            file_preview_path: None,
            file_preview: None,
            file_preview_generation: 0,
            encoding_overrides: LruCache::new(
                NonZeroUsize::new(ENCODING_OVERRIDES_CACHE_CAPACITY)
                    .expect("nonzero cache capacity"),
            ),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }
}

impl WorktreeReview {
    fn commit_index_map(&self) -> Option<(&[githunk_core::CommitInfo], &CompactOidIndex)> {
        let history = self.history.as_ref()?;
        let index = self
            .commit_index_by_oid
            .get_or_init(|| CompactOidIndex::build(&history.commits));
        Some((&history.commits, index))
    }

    fn commit_index(&self, oid: [u8; 20]) -> Option<usize> {
        let (commits, index) = self.commit_index_map()?;
        index.get(commits, oid)
    }

    fn initial_history_window(&self) -> usize {
        self.initial_history_window
    }

    fn evict_reloadable_caches(&mut self, evict_history: bool, preserve_history: bool) {
        self.diff = None;
        self.diff_target = None;
        self.diff_request = None;
        self.commit_files.clear();
        self.commit_files_loading.clear();
        self.comparison_files.clear();
        self.comparison_files_loading.clear();
        self.repo_files = Arc::from([]);
        self.repo_files_loaded = false;
        self.repo_files_loading = false;
        self.file_preview = None;
        self.file_preview_generation += 1;
        self.commit_authors = OnceLock::new();
        self.commit_author_oids = OnceLock::new();
        self.commit_index_by_oid = OnceLock::new();
        self.branch_owners_cache.clear();
        let initial_window = self.initial_history_window();
        if !preserve_history
            && (evict_history
                || self
                    .history
                    .as_ref()
                    .is_some_and(|history| history.commits.len() > initial_window))
        {
            self.history = None;
            self.graph_layout = None;
            self.base_commit_colors = Arc::new(HashMap::new());
            self.history_loaded = false;
            self.history_loading = false;
            self.history_generation += 1;
            self.history_head = None;
            self.history_refs = None;
            self.loaded_history_visibility = None;
            self.loaded_history_limit = None;
            self.history_target_limit = Some(initial_window);
            self.commit_search_matches.clear();
            self.commit_search_error = None;
            self.commit_search_match_index = 0;
            self.commit_author_matches = Arc::default();
            self.wip_relayout_pending = false;
            self.wip_relayout_display_hold = None;
            self.pending_wip_transition = None;
        }
    }
}

impl RepoTab {
    pub fn repo_files(&self) -> &[PathBuf] {
        &self.review().repo_files
    }

    pub fn repo_files_arc(&self) -> Arc<[PathBuf]> {
        Arc::clone(&self.review().repo_files)
    }

    pub fn repo_files_loaded(&self) -> bool {
        self.review().repo_files_loaded
    }

    pub fn repo_files_loading(&self) -> bool {
        self.review().repo_files_loading
    }

    pub fn set_repo_files_loading(&mut self, loading: bool) {
        self.review_mut().repo_files_loading = loading;
    }

    pub fn set_repo_files(&mut self, files: Vec<PathBuf>) {
        let review = self.review_mut();
        review.repo_files = Arc::from(files);
        review.repo_files_loaded = true;
        review.repo_files_loading = false;
    }

    pub fn open_plugin_center_view(&mut self) {
        if self.center_view() == CenterView::Diff {
            self.restore_sidebar_after_diff();
        }
        self.review_mut().center_view = CenterView::PluginView;
    }

    pub fn close_plugin_center_view(&mut self) {
        if self.center_view() == CenterView::PluginView {
            self.review_mut().center_view = CenterView::Graph;
        }
    }

    pub fn open_file_preview(&mut self, path: PathBuf) -> u64 {
        if self.center_view() == CenterView::Diff {
            self.restore_sidebar_after_diff();
        }
        let review = self.review_mut();
        review.file_preview_generation += 1;
        review.center_view = CenterView::FilePreview;
        review.file_preview_path = Some(path);
        review.file_preview = None;
        review.file_preview_generation
    }

    pub fn apply_file_preview(
        &mut self,
        generation: u64,
        mut preview: githunk_core::RepoFilePreview,
    ) -> bool {
        let review = self.review_mut();
        if review.file_preview_generation != generation
            || review.center_view != CenterView::FilePreview
        {
            return false;
        }
        if let Some(&enc) = review.encoding_overrides.get(&preview.path)
            && let Some(redecoded) = preview.redecode(enc)
        {
            preview = redecoded;
        }
        review.file_preview = Some(preview);
        true
    }

    pub fn file_encoding_override(&self, path: &Path) -> Option<githunk_core::TextEncoding> {
        self.reviews
            .get(&self.active_worktree)
            .and_then(|review| review.encoding_overrides.peek(path).copied())
    }

    pub fn set_file_encoding(&mut self, path: &Path, encoding: githunk_core::TextEncoding) -> bool {
        let review = self.review_mut();
        if encoding == githunk_core::TextEncoding::Auto {
            review.encoding_overrides.pop(path);
        } else {
            review.encoding_overrides.put(path.to_path_buf(), encoding);
        }
        let mut updated = false;
        if let Some(current_diff) = review.diff.as_ref()
            && current_diff.path == path
            && let Some(redecoded) = current_diff.redecode(encoding)
        {
            review.diff = Some(redecoded);
            updated = true;
        }
        if let Some(current_preview) = review.file_preview.as_ref()
            && current_preview.path == path
            && let Some(redecoded) = current_preview.redecode(encoding)
        {
            review.file_preview = Some(redecoded);
            updated = true;
        }
        updated
    }

    pub fn update_file_preview_text(&mut self, path: &Path, text: String) -> bool {
        let review = self.review_mut();
        if review.center_view != CenterView::FilePreview
            || review.file_preview_path.as_deref() != Some(path)
        {
            return false;
        }
        let Some(preview) = review.file_preview.as_mut() else {
            return false;
        };
        let is_markdown = match preview.content {
            githunk_core::RepoFilePreviewContent::Text { is_markdown, .. } => is_markdown,
            _ => return false,
        };
        let line_count = if text.is_empty() {
            0
        } else {
            text.lines().count().max(1)
        };
        let encoded = githunk_core::encode_text(&text, preview.encoding);
        preview.size_bytes = encoded.len() as u64;
        preview.raw_bytes = Some(Arc::new(encoded));
        preview.content = githunk_core::RepoFilePreviewContent::Text {
            text: Arc::new(text),
            line_count,
            is_markdown,
        };
        true
    }

    pub fn file_preview(&self) -> Option<&githunk_core::RepoFilePreview> {
        (self.center_view() == CenterView::FilePreview)
            .then(|| self.review().file_preview.as_ref())
            .flatten()
    }

    pub fn file_preview_path(&self) -> Option<&Path> {
        (self.center_view() == CenterView::FilePreview)
            .then(|| self.review().file_preview_path.as_deref())
            .flatten()
    }

    pub fn push_undo_entry(&mut self, entry: RepoUndoEntry) {
        let review = self.review_mut();
        if review.undo_stack.len() >= UNDO_STACK_CAPACITY {
            review.undo_stack.remove(0);
        }
        review.undo_stack.push(entry);
        review.redo_stack.clear();
    }

    pub fn push_undo_only(&mut self, entry: RepoUndoEntry) {
        let review = self.review_mut();
        if review.undo_stack.len() >= UNDO_STACK_CAPACITY {
            review.undo_stack.remove(0);
        }
        review.undo_stack.push(entry);
    }

    pub fn push_redo_entry(&mut self, entry: RepoUndoEntry) {
        let review = self.review_mut();
        if review.redo_stack.len() >= UNDO_STACK_CAPACITY {
            review.redo_stack.remove(0);
        }
        review.redo_stack.push(entry);
    }

    pub fn pop_undo(&mut self) -> Option<RepoUndoEntry> {
        self.review_mut().undo_stack.pop()
    }

    pub fn pop_redo(&mut self) -> Option<RepoUndoEntry> {
        self.review_mut().redo_stack.pop()
    }

    pub fn peek_undo(&self) -> Option<&RepoUndoEntry> {
        self.review().undo_stack.last()
    }

    pub fn peek_redo(&self) -> Option<&RepoUndoEntry> {
        self.review().redo_stack.last()
    }

    pub fn has_undo(&self) -> bool {
        !self.review().undo_stack.is_empty()
    }

    pub fn has_redo(&self) -> bool {
        !self.review().redo_stack.is_empty()
    }
}

impl WorktreeReview {
    fn clear_comparison(&mut self) {
        self.comparison_pair = None;
        self.comparison_working_tree_oid = None;
        self.comparison_selected_path = None;
    }

    fn clear_active_diff(&mut self) {
        self.center_view = CenterView::Graph;
        self.active_diff = None;
        self.diff = None;
        self.diff_target = None;
        self.diff_request = None;
        self.file_preview_path = None;
        self.file_preview = None;
        self.file_preview_generation += 1;
    }

    fn clear_diff_contents(&mut self) {
        self.diff = None;
        self.diff_target = None;
        self.diff_request = None;
    }

    fn comparison_for_selection(&self) -> Option<CommitPair> {
        if self.selected_commits.len() != 2 {
            return None;
        }
        let first = self.selected_commits[0];
        let second = self.selected_commits[1];
        let first_index = self.commit_index(first);
        let second_index = self.commit_index(second);
        let pair = match (first_index, second_index) {
            (Some(fi), Some(si)) => {
                let first_is_older = self.history.as_ref().map_or(fi > si, |history| {
                    let first_time = history.commits[fi].authored_at.as_str();
                    let second_time = history.commits[si].authored_at.as_str();
                    match first_time.cmp(second_time) {
                        std::cmp::Ordering::Less => true,
                        std::cmp::Ordering::Greater => false,
                        // In git log order, a larger index is an older commit.
                        std::cmp::Ordering::Equal => fi > si,
                    }
                });
                if first_is_older {
                    CommitPair::new(first, second)
                } else {
                    CommitPair::new(second, first)
                }
            }
            _ if first <= second => CommitPair::new(first, second),
            _ => CommitPair::new(second, first),
        };
        Some(pair)
    }

    fn active_commit_search_oid(&self) -> Option<[u8; 20]> {
        let row = *self
            .commit_search_matches
            .get(self.commit_search_match_index)?;
        self.history
            .as_ref()
            .and_then(|history| history.commits.get(row))
            .map(|commit| commit.oid)
    }

    fn refresh_commit_search(&mut self, preferred_oid: Option<[u8; 20]>) {
        match self.history.as_ref() {
            Some(history) => match githunk_core::matching_commit_indexes_with_options(
                history,
                &self.commit_search_query,
                self.commit_search_options,
            ) {
                Ok(matches) => {
                    self.commit_search_matches = matches;
                    self.commit_search_error = None;
                }
                Err(err) => {
                    self.commit_search_matches.clear();
                    self.commit_search_error = Some(err);
                }
            },
            None => {
                self.commit_search_matches.clear();
                self.commit_search_error = None;
            }
        }
        self.commit_search_match_index = preferred_oid
            .and_then(|oid| {
                self.commit_search_matches.iter().position(|&row| {
                    self.history
                        .as_ref()
                        .and_then(|history| history.commits.get(row))
                        .is_some_and(|commit| commit.oid == oid)
                })
            })
            .unwrap_or(0)
            .min(self.commit_search_matches.len().saturating_sub(1));
    }

    /// Per-author commit index, built on first use. Building it eagerly on every
    /// history load costs one identity string per commit; on repositories with
    /// tens of thousands of commits that is pure waste until a filter is used.
    fn commit_author_index(&self) -> CommitAuthorOids {
        self.commit_author_oids
            .get_or_init(|| {
                let mut index = HashMap::<String, HashSet<[u8; 20]>>::new();
                if let Some(history) = &self.history {
                    for commit in &history.commits {
                        index
                            .entry(commit_author_identity(
                                commit.author_name(),
                                commit.author_email(),
                            ))
                            .or_default()
                            .insert(commit.oid);
                    }
                }
                Arc::new(
                    index
                        .into_iter()
                        .map(|(identity, oids)| (identity, Arc::new(oids)))
                        .collect(),
                )
            })
            .clone()
    }

    fn refresh_commit_author_filter(&mut self) {
        if self.commit_author_filter.is_empty() || self.history.is_none() {
            self.commit_author_matches = Arc::default();
            return;
        }
        let index = self.commit_author_index();
        if self
            .history
            .as_ref()
            .is_some_and(|history| history.is_complete())
        {
            self.commit_author_filter
                .retain(|identity| index.contains_key(identity));
        }
        let mut matches = HashSet::new();
        for identity in &self.commit_author_filter {
            if let Some(oids) = index.get(identity) {
                matches.extend(oids.iter().copied());
            }
        }
        self.commit_author_matches = Arc::new(matches);
    }
}
