mod diff;
mod history;
mod search;
mod selection;
mod types;

use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use githunk_git_core::{
    CommitHistory, CommitPair, FileChange, FileDiff, HistoryVisibility, RepoSnapshot,
};
use githunk_review_model::GraphLayout;
use lru::LruCache;

use types::commit_author_identity;
pub(crate) use types::{
    ActiveDiff, ActiveToolbarOperation, CenterView, CheckoutTarget, CommitAuthor, CompactOidIndex,
    Comparison, RepoUndoAction, RepoUndoEntry, SidebarFolderId, SidebarGroup, UNDO_BANNER_TTL,
    UndoBanner, UndoPrecheck, compute_commit_authors, validate_undo_preconditions,
};

#[derive(Clone, Debug)]
pub(crate) struct RepoTab {
    pub(crate) id: u64,
    /// Stable top-level tab identifier persisted across restarts.
    pub(crate) session_id: String,
    /// Top-level repository root path persisted across restarts (unaffected by
    /// submodule navigation or linked worktree switches).
    pub(crate) root_repo_path: PathBuf,
    /// True when `root_repo_path` was explicitly resolved from `ResolvedRepoTarget`
    /// (e.g. a submodule inside a linked worktree) and must not be overwritten.
    root_repo_locked: bool,
    /// Monotonic flag: true once this tab was restored from a saved session or
    /// loaded a valid repository snapshot; never cleared by context switches or parking.
    pub(crate) session_confirmed: bool,
    pub(crate) path: PathBuf,
    pub(crate) active_worktree: PathBuf,
    pub(crate) parent_stack: Vec<PathBuf>,
    pub(crate) common_dir: Option<PathBuf>,
    pub(crate) snapshot: Option<RepoSnapshot>,
    ref_metadata_cache: OnceLock<Arc<crate::ui::commit_graph::RefSlotMetadata>>,
    snapshot_cache: LruCache<PathBuf, RepoSnapshot>,
    pub(crate) loading: bool,
    /// True while a background repository refresh is in flight (plus a brief
    /// visual spin floor so fast refreshes still give clear feedback).
    pub(crate) refreshing: bool,
    /// True only when the in-flight refresh was explicitly triggered by the user.
    pub(crate) manual_refreshing: bool,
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
    pub(crate) last_git_stamp: Option<u64>,
    pub(crate) last_git_meta_stamp: Option<u64>,
    pub(crate) busy: Option<String>,
    pub(crate) active_toolbar_op: Option<ActiveToolbarOperation>,
    pub(crate) error: Option<String>,
    pub(crate) notice: Option<String>,
    pub(crate) generation: u64,
    operation_generation: u64,
    diff_generation: u64,
    sidebar_collapsed: bool,
    auto_collapsed_sidebar_for_diff: bool,
    sidebar_revision: u64,
    collapsed_sidebar_groups: HashSet<SidebarGroup>,
    collapsed_sidebar_folders: HashSet<SidebarFolderId>,
    reviews: HashMap<PathBuf, WorktreeReview>,
    pub(crate) last_active_seq: u64,
    pub(crate) last_active_at: std::time::Instant,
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
    no_verify: bool,
    amend: bool,
    push_after_commit: bool,
    viewed: Arc<HashSet<PathBuf>>,
    viewed_hashes: HashMap<PathBuf, u64>,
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
    #[cfg(test)]
    initial_history_window: usize,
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
    comparison_worktree_oid: Option<[u8; 20]>,
    comparison_selected_path: Option<PathBuf>,
    comparison_files: LruCache<Comparison, Vec<FileChange>>,
    comparison_files_loading: HashSet<Comparison>,
    commit_search_query: String,
    commit_search_options: githunk_git_core::SearchOptions,
    commit_search_error: Option<String>,
    commit_search_matches: Vec<usize>,
    commit_search_match_index: usize,
    sidebar_search_queries: [String; 6],
    sidebar_search_options: githunk_git_core::SearchOptions,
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
    file_preview: Option<githunk_git_core::RepoFilePreview>,
    file_preview_generation: u64,
    undo_stack: Vec<RepoUndoEntry>,
    redo_stack: Vec<RepoUndoEntry>,
    undo_banner: Option<UndoBanner>,
    undo_banner_seq: u64,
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
            no_verify: false,
            amend: false,
            push_after_commit: false,
            viewed: Arc::new(HashSet::new()),
            viewed_hashes: HashMap::new(),
            history: None,
            history_visibility: HistoryVisibility::default(),
            graph_layout: None,
            base_commit_colors: Arc::new(HashMap::new()),
            history_loaded: false,
            history_loading: false,
            history_generation: 0,
            history_target_limit: Some(githunk_git_core::HISTORY_INITIAL_WINDOW),
            #[cfg(test)]
            initial_history_window: githunk_git_core::HISTORY_INITIAL_WINDOW,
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
            comparison_worktree_oid: None,
            comparison_selected_path: None,
            comparison_files: LruCache::new(
                NonZeroUsize::new(COMPARISON_FILES_CACHE_CAPACITY).expect("nonzero cache capacity"),
            ),
            comparison_files_loading: HashSet::new(),
            commit_search_query: String::new(),
            commit_search_options: githunk_git_core::SearchOptions::default(),
            commit_search_error: None,
            commit_search_matches: Vec::new(),
            commit_search_match_index: 0,
            sidebar_search_queries: std::array::from_fn(|_| String::new()),
            sidebar_search_options: githunk_git_core::SearchOptions::default(),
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
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            undo_banner: None,
            undo_banner_seq: 0,
        }
    }
}

impl WorktreeReview {
    fn commit_index_map(&self) -> Option<(&[githunk_git_core::CommitInfo], &CompactOidIndex)> {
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
        #[cfg(test)]
        {
            self.initial_history_window
        }
        #[cfg(not(test))]
        {
            githunk_git_core::HISTORY_INITIAL_WINDOW
        }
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
    pub(crate) fn repo_files(&self) -> &[PathBuf] {
        &self.review().repo_files
    }

    pub(crate) fn repo_files_arc(&self) -> Arc<[PathBuf]> {
        Arc::clone(&self.review().repo_files)
    }

    pub(crate) fn repo_files_loaded(&self) -> bool {
        self.review().repo_files_loaded
    }

    pub(crate) fn repo_files_loading(&self) -> bool {
        self.review().repo_files_loading
    }

    pub(crate) fn set_repo_files_loading(&mut self, loading: bool) {
        self.review_mut().repo_files_loading = loading;
    }

    pub(crate) fn set_repo_files(&mut self, files: Vec<PathBuf>) {
        let review = self.review_mut();
        review.repo_files = Arc::from(files);
        review.repo_files_loaded = true;
        review.repo_files_loading = false;
    }

    pub(crate) fn open_file_preview(&mut self, path: PathBuf) -> u64 {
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

    pub(crate) fn apply_file_preview(
        &mut self,
        generation: u64,
        preview: githunk_git_core::RepoFilePreview,
    ) -> bool {
        let review = self.review_mut();
        if review.file_preview_generation != generation
            || review.center_view != CenterView::FilePreview
        {
            return false;
        }
        review.file_preview = Some(preview);
        true
    }

    pub(crate) fn file_preview(&self) -> Option<&githunk_git_core::RepoFilePreview> {
        (self.center_view() == CenterView::FilePreview)
            .then(|| self.review().file_preview.as_ref())
            .flatten()
    }

    pub(crate) fn file_preview_path(&self) -> Option<&Path> {
        (self.center_view() == CenterView::FilePreview)
            .then(|| self.review().file_preview_path.as_deref())
            .flatten()
    }

    pub(crate) fn push_undo_entry(&mut self, entry: RepoUndoEntry) -> u64 {
        let review = self.review_mut();
        if review.undo_stack.len() >= UNDO_STACK_CAPACITY {
            review.undo_stack.remove(0);
        }
        let label = entry.label.clone();
        review.undo_stack.push(entry);
        review.redo_stack.clear();
        review.undo_banner_seq = review.undo_banner_seq.wrapping_add(1);
        let id = review.undo_banner_seq;
        review.undo_banner = Some(UndoBanner {
            id,
            label,
            expires_at: std::time::Instant::now() + UNDO_BANNER_TTL,
        });
        id
    }

    pub(crate) fn active_undo_banner(&self) -> Option<&UndoBanner> {
        let review = self.review();
        if review.undo_stack.is_empty() {
            return None;
        }
        review
            .undo_banner
            .as_ref()
            .filter(|banner| std::time::Instant::now() < banner.expires_at)
    }

    pub(crate) fn dismiss_undo_banner(&mut self, banner_id: u64) -> bool {
        let review = self.review_mut();
        if review
            .undo_banner
            .as_ref()
            .is_some_and(|banner| banner.id == banner_id)
        {
            review.undo_banner = None;
            return true;
        }
        false
    }

    pub(crate) fn clear_undo_banner(&mut self) {
        self.review_mut().undo_banner = None;
    }

    pub(crate) fn push_undo_only(&mut self, entry: RepoUndoEntry) {
        let review = self.review_mut();
        if review.undo_stack.len() >= UNDO_STACK_CAPACITY {
            review.undo_stack.remove(0);
        }
        review.undo_stack.push(entry);
    }

    pub(crate) fn push_redo_entry(&mut self, entry: RepoUndoEntry) {
        let review = self.review_mut();
        if review.redo_stack.len() >= UNDO_STACK_CAPACITY {
            review.redo_stack.remove(0);
        }
        review.redo_stack.push(entry);
    }

    pub(crate) fn pop_undo(&mut self) -> Option<RepoUndoEntry> {
        let review = self.review_mut();
        review.undo_banner = None;
        review.undo_stack.pop()
    }

    pub(crate) fn pop_redo(&mut self) -> Option<RepoUndoEntry> {
        let review = self.review_mut();
        review.undo_banner = None;
        review.redo_stack.pop()
    }

    pub(crate) fn peek_undo(&self) -> Option<&RepoUndoEntry> {
        self.review().undo_stack.last()
    }

    pub(crate) fn peek_redo(&self) -> Option<&RepoUndoEntry> {
        self.review().redo_stack.last()
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.review().undo_stack.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.review().redo_stack.is_empty()
    }
}

impl WorktreeReview {
    fn clear_comparison(&mut self) {
        self.comparison_pair = None;
        self.comparison_worktree_oid = None;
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
            Some(history) => match githunk_git_core::matching_commit_indexes_with_options(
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

impl RepoTab {
    pub(crate) fn new(id: u64, path: PathBuf) -> Self {
        let root_repo_path = path.clone();
        let active_worktree = path.clone();
        Self {
            id,
            session_id: crate::workspaces::new_repo_id(),
            root_repo_path,
            root_repo_locked: false,
            session_confirmed: false,
            path,
            active_worktree,
            parent_stack: Vec::new(),
            common_dir: None,
            snapshot: None,
            ref_metadata_cache: OnceLock::new(),
            snapshot_cache: LruCache::new(
                NonZeroUsize::new(SNAPSHOT_CACHE_CAPACITY).unwrap_or(NonZeroUsize::MIN),
            ),
            loading: true,
            refreshing: false,
            manual_refreshing: false,
            working_tree_loading: false,
            parked_wip_hint: None,
            local_refs_loading: false,
            remote_refs_loading: false,
            last_git_stamp: None,
            last_git_meta_stamp: None,
            busy: None,
            active_toolbar_op: None,
            error: None,
            notice: None,
            generation: 0,
            operation_generation: 0,
            diff_generation: 0,
            sidebar_collapsed: false,
            auto_collapsed_sidebar_for_diff: false,
            sidebar_revision: 0,
            collapsed_sidebar_groups: SidebarGroup::ALL
                .into_iter()
                .filter(|group| group.collapsed_by_default())
                .collect(),
            collapsed_sidebar_folders: HashSet::new(),
            reviews: HashMap::new(),
            last_active_seq: 0,
            last_active_at: std::time::Instant::now(),
        }
    }

    pub(crate) fn set_session_id(&mut self, session_id: String) {
        if !session_id.is_empty() {
            self.session_id = session_id;
        }
    }

    pub(crate) fn mark_session_confirmed(&mut self) {
        self.session_confirmed = true;
    }

    pub(crate) fn set_resolved_root(&mut self, root: PathBuf) {
        self.root_repo_path = root.clone();
        self.path = root;
        self.root_repo_locked = true;
    }

    pub(crate) fn prepare_for_unpark_target(
        &mut self,
        target_work_dir: PathBuf,
        parent_stack: Vec<PathBuf>,
    ) {
        self.active_worktree = target_work_dir;
        self.parent_stack = parent_stack;
        self.parked_wip_hint = None;
    }

    /// True when the tab has been parked (its snapshot and review caches were
    /// released while inactive) and is not currently reloading.
    #[cfg(test)]
    pub(crate) fn is_parked(&self) -> bool {
        self.snapshot.is_none() && !self.loading
    }

    /// True if any worktree in this tab has an unsaved commit message draft.
    pub(crate) fn has_unsaved_commit_draft(&self) -> bool {
        self.reviews
            .values()
            .any(|review| !review.commit_message.trim().is_empty())
    }

    /// Safety guard before parking an inactive tab: only park idle tabs with a
    /// loaded snapshot, no in-flight Git operation or load, and no unsaved
    /// commit message draft.
    pub(crate) fn can_park(&self) -> bool {
        self.snapshot.is_some()
            && self.busy.is_none()
            && !self.loading
            && !self.refreshing
            && !self.working_tree_loading
            && !self.local_refs_loading
            && !self.remote_refs_loading
            && !self.has_unsaved_commit_draft()
    }

    /// Unified source of truth for the titlebar loading progress bar: covers
    /// explicit Git mutations (`busy`), user-initiated refreshes, repository
    /// bootstrap/worktree loads, ref/worktree scans, commit history loads, and
    /// full-repo file tree scans, while keeping silent background watcher
    /// refreshes (`refreshing && !manual_refreshing`) unobtrusive.
    pub(crate) fn shows_titlebar_progress(&self) -> bool {
        self.busy.is_some()
            || self.manual_refreshing
            || self.loading
            || self.working_tree_loading
            || self.local_refs_loading
            || self.remote_refs_loading
            || self.history_loading()
            || self.repo_files_loading()
    }

    /// Releases heavy in-memory repository state (snapshot, snapshot cache,
    /// history/graph/diff review caches) while preserving lightweight identity
    /// and layout metadata so the tab can be transparently reloaded on focus.
    pub(crate) fn ref_slot_metadata(&self) -> Arc<crate::ui::commit_graph::RefSlotMetadata> {
        Arc::clone(self.ref_metadata_cache.get_or_init(|| {
            Arc::new(crate::ui::commit_graph::RefSlotMetadata::from_snapshot(
                self.snapshot.as_ref(),
            ))
        }))
    }

    pub(crate) fn commit_branch_owners(&self) -> Option<Arc<Vec<Option<usize>>>> {
        let review = self.review();
        let history = review.history.as_ref()?;
        let layout = review.graph_layout.as_ref()?;
        let ref_metadata = self.ref_slot_metadata();
        let fp = ref_metadata.fingerprint;
        if let Some(owners) = review.branch_owners_cache.get(fp) {
            return Some(owners);
        }
        let owners = Arc::new(crate::ui::commit_graph::compute_commit_branch_owners(
            history,
            layout,
            &ref_metadata,
        ));
        review.branch_owners_cache.set(fp, Arc::clone(&owners));
        Some(owners)
    }

    pub(crate) fn park(&mut self) {
        let wip_count = self.changes().len();
        let wip_merge_head = self.merge_head();
        self.parked_wip_hint =
            (wip_count > 0 || wip_merge_head.is_some()).then_some((wip_count, wip_merge_head));
        self.snapshot = None;
        self.ref_metadata_cache = OnceLock::new();
        self.snapshot_cache.clear();
        for review in self.reviews.values_mut() {
            review.evict_reloadable_caches(true, false);
        }
        self.loading = false;
        self.refreshing = false;
        self.manual_refreshing = false;
        self.working_tree_loading = false;
        self.local_refs_loading = false;
        self.remote_refs_loading = false;
        self.last_git_stamp = None;
        self.last_git_meta_stamp = None;
        self.active_toolbar_op = None;
        self.error = None;
        self.notice = None;
        self.generation += 1;
        self.operation_generation += 1;
        self.diff_generation += 1;
        self.sidebar_revision += 1;
    }

    /// Releases reloadable caches (diffs, file lists, previews, derived indices,
    /// non-active worktree snapshots, and oversized >2,500-commit histories) when
    /// switching away to another repository tab, while keeping the live snapshot,
    /// bounded initial-window history, and lightweight UI state warm for instant
    /// switch-back.
    pub(crate) fn trim_inactive(&mut self) {
        if self.snapshot.is_none() || self.busy.is_some() || self.loading || self.refreshing {
            return;
        }
        self.ref_metadata_cache = OnceLock::new();
        self.snapshot_cache.clear();
        for review in self.reviews.values_mut() {
            review.evict_reloadable_caches(false, false);
        }
        self.diff_generation += 1;
    }

    /// Marks a parked tab as reloading when the user switches back to it.
    pub(crate) fn begin_unpark(&mut self) {
        self.loading = true;
        self.error = None;
    }

    pub(crate) fn is_sidebar_collapsed(&self) -> bool {
        self.sidebar_collapsed
    }

    pub(crate) fn set_sidebar_collapsed(&mut self, collapsed: bool) {
        self.sidebar_collapsed = collapsed;
        self.auto_collapsed_sidebar_for_diff = false;
    }

    fn restore_sidebar_after_diff(&mut self) {
        if self.auto_collapsed_sidebar_for_diff {
            self.sidebar_collapsed = false;
            self.auto_collapsed_sidebar_for_diff = false;
        }
    }

    pub(super) fn clear_active_diff(&mut self) {
        if self.center_view() == CenterView::Diff {
            self.restore_sidebar_after_diff();
        }
        self.review_mut().clear_active_diff();
    }

    #[cfg(test)]
    pub(crate) fn toggle_sidebar(&mut self) {
        self.set_sidebar_collapsed(!self.sidebar_collapsed);
    }

    pub(crate) fn is_sidebar_group_collapsed(&self, group: SidebarGroup) -> bool {
        self.collapsed_sidebar_groups.contains(&group)
    }

    pub(crate) fn is_sidebar_folder_collapsed(&self, folder: &SidebarFolderId) -> bool {
        self.collapsed_sidebar_folders.contains(folder)
    }

    pub(crate) fn collapsed_sidebar_folders(&self) -> &HashSet<SidebarFolderId> {
        &self.collapsed_sidebar_folders
    }

    pub(crate) fn toggle_sidebar_folder(&mut self, folder: SidebarFolderId) {
        if !self.collapsed_sidebar_folders.remove(&folder) {
            self.collapsed_sidebar_folders.insert(folder);
        }
        self.sidebar_revision += 1;
    }

    pub(crate) fn sidebar_revision(&self) -> u64 {
        self.sidebar_revision
    }

    pub(crate) fn toggle_sidebar_group(&mut self, group: SidebarGroup) {
        if !self.collapsed_sidebar_groups.remove(&group) {
            self.collapsed_sidebar_groups.insert(group);
        }
        self.sidebar_revision += 1;
    }

    pub(crate) fn expand_sidebar_group(&mut self, group: SidebarGroup) {
        if self.collapsed_sidebar_groups.remove(&group) {
            self.sidebar_revision += 1;
        }
    }

    pub(crate) fn repo_name(&self) -> String {
        let path = self
            .parent_stack
            .first()
            .map(PathBuf::as_path)
            .or_else(|| {
                self.snapshot
                    .as_ref()
                    .map(|snapshot| snapshot.context.work_dir.as_path())
            })
            .unwrap_or(self.active_worktree.as_path());
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    pub(crate) fn worktree_label(&self) -> String {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| {
                snapshot
                    .worktrees
                    .iter()
                    .find(|worktree| worktree.path == self.active_worktree)
                    .and_then(|worktree| worktree.branch.clone())
            })
            .unwrap_or_else(|| {
                self.active_worktree
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
    }

    pub(crate) fn changes(&self) -> &[FileChange] {
        self.snapshot
            .as_ref()
            .map_or(&[], |snapshot| &snapshot.changes)
    }

    pub(crate) fn merge_head(&self) -> Option<[u8; 20]> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.merge_head)
    }

    pub(crate) fn cherry_pick_head(&self) -> Option<[u8; 20]> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.cherry_pick_head)
    }

    pub(crate) fn revert_head(&self) -> Option<[u8; 20]> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.revert_head)
    }

    pub(crate) fn selected_path(&self) -> Option<&Path> {
        self.review().selected_path.as_deref()
    }

    pub(crate) fn center_view(&self) -> CenterView {
        self.review().center_view
    }

    pub(crate) fn active_diff(&self) -> Option<&ActiveDiff> {
        (self.center_view() == CenterView::Diff)
            .then(|| self.review().active_diff.as_ref())
            .flatten()
    }

    pub(crate) fn active_diff_target(&self) -> Option<ActiveDiff> {
        self.active_diff().cloned()
    }

    pub(crate) fn show_graph(&mut self) {
        self.diff_generation += 1;
        self.clear_active_diff();
    }

    fn set_active_diff(&mut self, target: ActiveDiff) {
        self.set_active_diff_inner(target, true);
    }

    fn set_active_diff_preserving(&mut self, target: ActiveDiff) {
        self.set_active_diff_inner(target, false);
    }

    fn set_active_diff_inner(&mut self, target: ActiveDiff, clear_contents: bool) {
        self.diff_generation += 1;
        if self.center_view() != CenterView::Diff && !self.sidebar_collapsed {
            self.sidebar_collapsed = true;
            self.auto_collapsed_sidebar_for_diff = true;
        }
        let review = self.review_mut();
        review.center_view = CenterView::Diff;
        review.active_diff = Some(target);
        if clear_contents {
            review.clear_diff_contents();
        }
    }

    #[cfg(test)]
    pub(crate) fn begin_worktree_switch(&mut self, path: PathBuf) -> bool {
        self.begin_context_switch(path, Vec::new())
    }

    pub(crate) fn begin_context_switch(
        &mut self,
        path: PathBuf,
        parent_stack: Vec<PathBuf>,
    ) -> bool {
        if self.active_worktree == path && self.parent_stack == parent_stack {
            return false;
        }
        self.operation_generation += 1;
        let keeping_as_ancestor = parent_stack
            .iter()
            .any(|ancestor| ancestor == &self.active_worktree);
        {
            let review = self.review_mut();
            review.history_loading = false;
            review.history_generation += 1;
            review.evict_reloadable_caches(false, keeping_as_ancestor);
        }
        if let Some(snapshot) = self.snapshot.take() {
            self.snapshot_cache
                .put(self.active_worktree.clone(), snapshot);
        }
        self.active_worktree = path;
        self.parent_stack = parent_stack;
        self.snapshot = self.snapshot_cache.pop(&self.active_worktree);
        self.ref_metadata_cache = OnceLock::new();
        self.parked_wip_hint = None;
        self.loading = self.snapshot.is_none();
        self.refreshing = false;
        self.manual_refreshing = false;
        self.last_git_stamp = None;
        self.last_git_meta_stamp = None;
        self.busy = None;
        self.active_toolbar_op = None;
        self.error = None;
        self.notice = None;
        self.generation += 1;
        self.diff_generation += 1;
        true
    }

    pub(crate) fn evict_inactive_review_histories(&mut self) {
        let active = self.active_worktree.clone();
        let ancestors = self.parent_stack.clone();
        for (path, review) in &mut self.reviews {
            if path != &active && !ancestors.iter().any(|ancestor| ancestor == path) {
                review.evict_reloadable_caches(true, false);
            }
        }
    }

    pub(crate) fn navigation_root(&self) -> PathBuf {
        self.parent_stack
            .first()
            .cloned()
            .unwrap_or_else(|| self.active_worktree.clone())
    }

    pub(crate) fn owns_worktree(&self, path: &Path) -> bool {
        self.root_repo_path == path
            || self.path == path
            || self.active_worktree == path
            || self.snapshot_cache.iter().any(|(cached, _)| cached == path)
            || self.snapshot.as_ref().is_some_and(|snapshot| {
                snapshot.context.work_dir == path
                    || snapshot.worktrees.iter().any(|wt| wt.path == path)
            })
    }

    pub(crate) fn owns_repository(&self, common_dir: &Path) -> bool {
        self.common_dir.as_deref() == Some(common_dir)
            || self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.context.common_dir == common_dir)
    }

    /// Applies the minimal head-only bootstrap snapshot (< 5ms even on 100k+ ref
    /// repos) so the commit graph can start immediately while local refs,
    /// remote/tag refs, and working-tree status load behind skeleton placeholders.
    pub(crate) fn apply_head_only_snapshot(&mut self, snapshot: RepoSnapshot) {
        self.active_worktree = snapshot.context.work_dir.clone();
        self.parent_stack = snapshot.context.parent_stack.clone();
        if self.common_dir.is_none() {
            self.common_dir = Some(snapshot.context.common_dir.clone());
        }
        let review = self.review_mut();
        review.history_head = snapshot.head;
        review.history_refs = Some(snapshot.refs_fingerprint);
        self.snapshot = Some(snapshot);
        self.ref_metadata_cache = OnceLock::new();
        self.sidebar_revision += 1;
        self.loading = false;
        self.working_tree_loading = true;
        self.local_refs_loading = true;
        self.remote_refs_loading = true;
        self.last_git_stamp = None;
        self.last_git_meta_stamp = None;
        self.error = None;
    }

    pub(crate) fn is_local_refs_loading(&self) -> bool {
        self.local_refs_loading
    }

    pub(crate) fn is_remote_refs_loading(&self) -> bool {
        self.remote_refs_loading
    }

    pub(crate) fn apply_local_refs(&mut self, local: githunk_git_core::LocalRefsSnapshot) {
        let should_prune = !self.remote_refs_loading;
        if let Some(snapshot) = self.snapshot.as_mut() {
            githunk_git_core::apply_local_refs(snapshot, local);
            let fingerprint = snapshot.refs_fingerprint;
            let prune_refs = should_prune.then(|| {
                (
                    snapshot.branches.clone(),
                    snapshot.remote_branches.clone(),
                    snapshot.remotes.clone(),
                    snapshot.tags.clone(),
                )
            });
            let review = self.review_mut();
            review.history_refs = Some(fingerprint);
            if let Some((branches, remote_branches, remotes, tags)) = prune_refs {
                review
                    .history_visibility
                    .prune(&branches, &remote_branches, &remotes, &tags);
            }
        }
        self.ref_metadata_cache = OnceLock::new();
        self.local_refs_loading = false;
        self.sidebar_revision += 1;
    }

    pub(crate) fn finish_local_refs_load(&mut self) {
        self.local_refs_loading = false;
        self.sidebar_revision += 1;
    }

    pub(crate) fn apply_remote_and_tag_refs(
        &mut self,
        remote_tags: githunk_git_core::RemoteAndTagRefsSnapshot,
    ) {
        let should_prune = !self.local_refs_loading;
        if let Some(snapshot) = self.snapshot.as_mut() {
            githunk_git_core::apply_remote_and_tag_refs(snapshot, remote_tags);
            let fingerprint = snapshot.refs_fingerprint;
            let prune_refs = should_prune.then(|| {
                (
                    snapshot.branches.clone(),
                    snapshot.remote_branches.clone(),
                    snapshot.remotes.clone(),
                    snapshot.tags.clone(),
                )
            });
            let review = self.review_mut();
            review.history_refs = Some(fingerprint);
            if let Some((branches, remote_branches, remotes, tags)) = prune_refs {
                review
                    .history_visibility
                    .prune(&branches, &remote_branches, &remotes, &tags);
            }
        }
        self.ref_metadata_cache = OnceLock::new();
        self.remote_refs_loading = false;
        self.sidebar_revision += 1;
    }

    pub(crate) fn finish_remote_refs_load(&mut self) {
        self.remote_refs_loading = false;
        self.sidebar_revision += 1;
    }

    /// Merges the working-tree half into the live snapshot without clobbering
    /// local/remote/tag refs loaded concurrently.
    pub(crate) fn merge_working_tree_snapshot(&mut self, working_tree: RepoSnapshot) {
        let merged = if let Some(mut existing) = self.snapshot.clone() {
            githunk_git_core::merge_working_tree_into(&mut existing, working_tree);
            existing
        } else {
            working_tree
        };
        self.apply_snapshot(merged);
    }

    /// Ends the placeholder state of a working-tree scan that failed.
    pub(crate) fn is_working_tree_loading(&self) -> bool {
        self.working_tree_loading
    }

    pub(crate) fn finish_working_tree_load(&mut self) {
        let prev_display = self.graph_wip_display();
        let had_hint = self.parked_wip_hint.take().is_some();
        self.working_tree_loading = false;
        self.sidebar_revision += 1;
        if had_hint {
            self.sync_or_defer_graph_layout_wip_reservation_with_hold(prev_display);
        }
    }

    pub(crate) fn graph_wip_display(&self) -> (usize, Option<[u8; 20]>) {
        if self.working_tree_loading
            && let Some(hint) = self.parked_wip_hint
        {
            return hint;
        }
        if let Some(held) = self.review().wip_relayout_display_hold {
            return held;
        }
        let count = self.changes().len();
        let merge_head = self.merge_head();
        if !self.review().history_loaded {
            match self.review().pending_wip_transition {
                Some(PendingWipTransition::Hold {
                    change_count,
                    merge_head: held_merge_head,
                }) if count == 0 && merge_head.is_none() => {
                    return (change_count, held_merge_head);
                }
                Some(PendingWipTransition::Suppress) => return (0, None),
                _ => {}
            }
        }
        (count, merge_head)
    }

    pub(crate) fn apply_snapshot(&mut self, mut snapshot: RepoSnapshot) {
        let prev_display = self.graph_wip_display();
        let had_parked_hint = self.parked_wip_hint.take().is_some();
        let prev_change_count = self.changes().len();
        let had_changes = prev_change_count > 0;
        let had_merge_head = self.merge_head();
        let prev_head = self.snapshot.as_ref().and_then(|existing| existing.head);
        let prev_branch = self
            .snapshot
            .as_ref()
            .map(|existing| existing.branch.clone());
        let prev_stash_oids: Vec<[u8; 20]> = self.snapshot.as_ref().map_or_else(Vec::new, |s| {
            s.stashes.iter().map(|stash| stash.oid).collect()
        });
        if !self.session_confirmed {
            if !self.root_repo_locked {
                if snapshot.context.parent_stack.is_empty() {
                    if let Some(main_wt) = snapshot.worktrees.iter().find(|wt| wt.is_main) {
                        self.root_repo_path = main_wt.path.clone();
                    } else {
                        self.root_repo_path = snapshot.context.work_dir.clone();
                    }
                } else if let Some(root) = snapshot.context.parent_stack.first() {
                    self.root_repo_path = root.clone();
                }
            }
            self.session_confirmed = true;
        }
        self.active_worktree = snapshot.context.work_dir.clone();
        self.parent_stack = snapshot.context.parent_stack.clone();
        if self.common_dir.is_none() {
            self.common_dir = Some(snapshot.context.common_dir.clone());
        }
        if !self.local_refs_loading && !self.remote_refs_loading {
            self.review_mut().history_visibility.prune(
                &snapshot.branches,
                &snapshot.remote_branches,
                &snapshot.remotes,
                &snapshot.tags,
            );
        }
        let branch_changed = prev_branch.as_deref() != Some(snapshot.branch.as_str());
        let repointed_in_place = self.try_repoint_history_head_in_place(
            snapshot.head,
            &snapshot.branch,
            snapshot.refs_fingerprint,
        );
        if !repointed_in_place
            && self.review().history_loaded
            && (self.review().history_head != snapshot.head
                || branch_changed
                || self.review().history_refs != Some(snapshot.refs_fingerprint)
                || self.is_visibility_change_pending())
        {
            // Keep the previous commits and layout on screen while the
            // refreshed history loads in the background so stash, pop, or
            // commit updates never flash an empty graph frame.
            let review = self.review_mut();
            review.history_loaded = false;
            review.history_loading = false;
            review.history_generation += 1;
        } else if !repointed_in_place
            && self.review().history_loading
            && (self.review().history_head != snapshot.head
                || branch_changed
                || self.review().history_refs != Some(snapshot.refs_fingerprint))
        {
            let review = self.review_mut();
            review.history_loading = false;
            review.history_generation += 1;
        }
        snapshot
            .changes
            .sort_by(|a, b| githunk_file_tree::compare_paths(&a.path, &b.path));
        let review = self.review_mut();
        let worktree_comparisons = review
            .comparison_files
            .iter()
            .filter(|(target, _)| matches!(target, Comparison::Worktree { .. }))
            .map(|(target, _)| *target)
            .collect::<Vec<_>>();
        for target in worktree_comparisons {
            review.comparison_files.pop(&target);
        }
        review
            .comparison_files_loading
            .retain(|target| !matches!(target, Comparison::Worktree { .. }));
        if review.comparison_worktree_oid.is_some() {
            review.clear_diff_contents();
        }
        let change_paths = snapshot
            .changes
            .iter()
            .map(|change| change.path.as_path())
            .collect::<HashSet<_>>();
        let selected_path = self.selected_path().map(ToOwned::to_owned);
        let selected_staged = self.selected_change_is_staged();
        let selected_changes = selected_path.as_ref().map_or_else(Vec::new, |selected| {
            snapshot
                .changes
                .iter()
                .filter(|change| change.path == *selected || change.path.starts_with(selected))
                .collect::<Vec<_>>()
        });
        match selected_changes.first() {
            None if selected_path.is_some() => {
                self.diff_generation += 1;
                let review = self.review_mut();
                review.selected_path = None;
                review.selected_change_staged = false;
                if matches!(review.active_diff, Some(ActiveDiff::Worktree { .. })) {
                    self.clear_active_diff();
                }
            }
            Some(_) => {
                let has_staged = selected_changes
                    .iter()
                    .any(|change| change.staged.is_some());
                let has_unstaged = selected_changes
                    .iter()
                    .any(|change| change.unstaged.is_some());
                let next_staged = has_staged && (selected_staged || !has_unstaged);
                if selected_staged != next_staged {
                    self.diff_generation += 1;
                    let review = self.review_mut();
                    review.selected_change_staged = next_staged;
                    // Keep the previous `diff` on screen until the replacement diff
                    // arrives so staging/unstaging does not flash an empty frame.
                    review.diff_request = None;
                }
            }
            None => {}
        }
        let review = self.review_mut();
        if review
            .viewed
            .iter()
            .any(|path| !change_paths.contains(path.as_path()))
        {
            Arc::make_mut(&mut review.viewed).retain(|path| change_paths.contains(path.as_path()));
        }
        let next_head = snapshot.head;
        self.snapshot = Some(snapshot);
        self.ref_metadata_cache = OnceLock::new();
        self.sidebar_revision += 1;
        self.loading = false;
        self.working_tree_loading = false;
        self.error = None;
        let has_wip = !self.changes().is_empty() || self.merge_head().is_some();
        let (stash_added, removed_visible_stash) =
            self.snapshot.as_ref().map_or((false, false), |s| {
                let added = s.stashes.len() > prev_stash_oids.len()
                    || s.stashes
                        .iter()
                        .any(|stash| !prev_stash_oids.contains(&stash.oid));
                let removed_visible = prev_stash_oids.iter().any(|oid| {
                    !s.stashes.iter().any(|stash| stash.oid == *oid)
                        && self.review().commit_index(*oid).is_some()
                });
                (added, removed_visible)
            });
        let awaiting_wip_replacement = !repointed_in_place
            && !self.review().history_loaded
            && (prev_head != next_head || stash_added)
            && !has_wip
            && (had_changes || had_merge_head.is_some())
            && self
                .review()
                .graph_layout
                .as_ref()
                .is_some_and(|layout| layout.wip_row.is_some());
        let unseen_merge_head = self
            .merge_head()
            .is_some_and(|oid| self.review().commit_index(oid).is_none());
        let awaiting_wip_insertion_history = !repointed_in_place
            && !self.review().history_loaded
            && (removed_visible_stash || prev_head != next_head || unseen_merge_head)
            && has_wip
            && !had_changes
            && had_merge_head.is_none()
            && self
                .review()
                .graph_layout
                .as_ref()
                .is_some_and(|layout| layout.wip_row.is_none());
        let keep_existing_hold = !self.review().history_loaded
            && !has_wip
            && matches!(
                self.review().pending_wip_transition,
                Some(PendingWipTransition::Hold { .. })
            );
        let keep_existing_suppress = !self.review().history_loaded
            && has_wip
            && matches!(
                self.review().pending_wip_transition,
                Some(PendingWipTransition::Suppress)
            );
        if awaiting_wip_replacement {
            self.review_mut().pending_wip_transition = Some(PendingWipTransition::Hold {
                change_count: prev_change_count,
                merge_head: had_merge_head,
            });
        } else if awaiting_wip_insertion_history {
            self.review_mut().pending_wip_transition = Some(PendingWipTransition::Suppress);
        } else if keep_existing_hold || keep_existing_suppress {
            // Preserve the in-flight transition across intermediate snapshot
            // refreshes until the matching history load completes.
        } else {
            let cleared_transition = self.review_mut().pending_wip_transition.take().is_some();
            let prev_had_wip = if had_parked_hint {
                prev_display.0 > 0 || prev_display.1.is_some()
            } else {
                had_changes || had_merge_head.is_some()
            };
            let prev_effective_merge_head = if had_parked_hint {
                prev_display.1
            } else {
                had_merge_head
            };
            if cleared_transition
                || prev_had_wip != has_wip
                || prev_effective_merge_head != self.merge_head()
                || (repointed_in_place && has_wip && prev_head != next_head)
            {
                self.sync_or_defer_graph_layout_wip_reservation_with_hold(prev_display);
            }
        }
    }

    fn review(&self) -> &WorktreeReview {
        self.reviews.get(&self.active_worktree).unwrap_or_else(|| {
            static EMPTY: OnceLock<WorktreeReview> = OnceLock::new();
            EMPTY.get_or_init(WorktreeReview::default)
        })
    }

    fn review_mut(&mut self) -> &mut WorktreeReview {
        self.reviews
            .entry(self.active_worktree.clone())
            .or_default()
    }
}

#[cfg(test)]
use githunk_git_core::CommitInfo;

#[cfg(test)]
mod tests;
