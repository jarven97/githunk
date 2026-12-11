use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use git_core::{
    CommitHistory, CommitInfo, CommitPair, FileChange, FileDiff, HistoryVisibility, RepoSnapshot,
    VisibilityTarget, matching_commit_indexes,
};
use lru::LruCache;
use review_model::GraphLayout;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SidebarFolderId {
    group: SidebarGroup,
    path: Vec<String>,
}

impl SidebarFolderId {
    pub(crate) fn new(group: SidebarGroup, path: Vec<String>) -> Self {
        Self { group, path }
    }

    pub(crate) fn path(&self) -> &[String] {
        &self.path
    }

    pub(crate) fn identity(&self) -> String {
        let mut identity = format!("folder:{:?}:", self.group);
        for segment in self.path() {
            identity.push_str(&format!("{}:{segment}", segment.len()));
        }
        identity
    }

    pub(crate) fn accessibility_label(&self) -> String {
        self.path().join("/")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CenterView {
    #[default]
    Graph,
    Diff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Comparison {
    Commits(CommitPair),
    Worktree { oid: [u8; 20] },
}

impl From<CommitPair> for Comparison {
    fn from(pair: CommitPair) -> Self {
        Self::Commits(pair)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActiveDiff {
    Worktree {
        path: PathBuf,
    },
    Commit {
        oid: [u8; 20],
        path: PathBuf,
    },
    Comparison {
        comparison: Comparison,
        path: PathBuf,
    },
}

impl ActiveDiff {
    pub fn path(&self) -> &Path {
        match self {
            Self::Worktree { path } | Self::Commit { path, .. } | Self::Comparison { path, .. } => {
                path
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SidebarGroup {
    Local,
    Remote,
    Stashes,
    Tags,
    Worktrees,
    Submodules,
}

impl SidebarGroup {
    pub const ALL: [Self; 6] = [
        Self::Local,
        Self::Remote,
        Self::Stashes,
        Self::Tags,
        Self::Worktrees,
        Self::Submodules,
    ];

    pub const fn collapsed_by_default(self) -> bool {
        !matches!(self, Self::Local)
    }
}

#[derive(Clone, Debug)]
pub struct RepoTab {
    pub id: u64,
    pub path: PathBuf,
    pub active_worktree: PathBuf,
    pub parent_stack: Vec<PathBuf>,
    pub common_dir: Option<PathBuf>,
    pub snapshot: Option<RepoSnapshot>,
    snapshot_cache: LruCache<PathBuf, RepoSnapshot>,
    pub loading: bool,
    /// True between the refs-only snapshot and the working-tree scan. The
    /// sidebar shows placeholder rows for the change list while it is set, so
    /// the graph can be used before status has finished walking the checkout.
    pub working_tree_loading: bool,
    pub busy: Option<String>,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub generation: u64,
    operation_generation: u64,
    diff_generation: u64,
    sidebar_collapsed: bool,
    sidebar_revision: u64,
    collapsed_sidebar_groups: HashSet<SidebarGroup>,
    collapsed_sidebar_folders: HashSet<SidebarFolderId>,
    reviews: HashMap<PathBuf, WorktreeReview>,
}

type CommitAuthorOids = Arc<HashMap<String, Arc<HashSet<[u8; 20]>>>>;

const COMMIT_FILES_CACHE_CAPACITY: usize = 32;
const COMPARISON_FILES_CACHE_CAPACITY: usize = 8;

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
    viewed: HashSet<PathBuf>,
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
    history_head: Option<[u8; 20]>,
    history_refs: Option<u64>,
    /// The visibility filter the loaded history was restricted to, so switching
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
    commit_search_matches: Vec<usize>,
    commit_search_match_index: usize,
    sidebar_search_query: String,
    commit_author_filter: HashSet<String>,
    commit_author_matches: Arc<HashSet<[u8; 20]>>,
    commit_authors: OnceLock<Arc<Vec<CommitAuthor>>>,
    commit_author_oids: OnceLock<CommitAuthorOids>,
    commit_index_by_oid: OnceLock<HashMap<[u8; 20], usize>>,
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
            viewed: HashSet::new(),
            viewed_hashes: HashMap::new(),
            history: None,
            history_visibility: HistoryVisibility::default(),
            graph_layout: None,
            base_commit_colors: Arc::new(HashMap::new()),
            history_loaded: false,
            history_loading: false,
            history_generation: 0,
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
            commit_search_matches: Vec::new(),
            commit_search_match_index: 0,
            sidebar_search_query: String::new(),
            commit_author_filter: HashSet::new(),
            commit_author_matches: Arc::default(),
            commit_authors: OnceLock::new(),
            commit_author_oids: OnceLock::new(),
            commit_index_by_oid: OnceLock::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitAuthor {
    pub identity: String,
    pub name: String,
    pub email: String,
    pub commit_count: usize,
    name_search: String,
    email_search: String,
}

impl CommitAuthor {
    pub fn matches_query(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty() || self.name_search.contains(&query) || self.email_search.contains(&query)
    }
}

fn commit_author_identity(name: &str, email: &str) -> String {
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        format!("name:{}", name.trim().to_lowercase())
    } else {
        format!("email:{email}")
    }
}

impl WorktreeReview {
    fn commit_index_map(&self) -> Option<&HashMap<[u8; 20], usize>> {
        let history = self.history.as_ref()?;
        Some(self.commit_index_by_oid.get_or_init(|| {
            history
                .commits
                .iter()
                .enumerate()
                .map(|(index, commit)| (commit.oid, index))
                .collect()
        }))
    }

    fn commit_index(&self, oid: [u8; 20]) -> Option<usize> {
        self.commit_index_map()?.get(&oid).copied()
    }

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
            (Some(_), Some(_)) if first_index < second_index => CommitPair::new(first, second),
            (Some(_), Some(_)) => CommitPair::new(second, first),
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
        self.commit_search_matches = self.history.as_ref().map_or_else(Vec::new, |history| {
            matching_commit_indexes(history, &self.commit_search_query)
        });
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
                                &commit.author_name,
                                &commit.author_email,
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
        self.commit_author_filter
            .retain(|identity| index.contains_key(identity));
        let mut matches = HashSet::new();
        for identity in &self.commit_author_filter {
            if let Some(oids) = index.get(identity) {
                matches.extend(oids.iter().copied());
            }
        }
        self.commit_author_matches = Arc::new(matches);
    }
}

pub fn compute_commit_authors(history: &CommitHistory) -> Vec<CommitAuthor> {
    let mut authors = Vec::<CommitAuthor>::new();
    let mut identity_map = HashMap::<String, usize>::new();
    let mut raw_cache = HashMap::<(&str, &str), usize>::new();

    for commit in &history.commits {
        let raw_key = (commit.author_name.as_ref(), commit.author_email.as_ref());
        if let Some(&idx) = raw_cache.get(&raw_key) {
            authors[idx].commit_count += 1;
            continue;
        }
        let identity = commit_author_identity(raw_key.0, raw_key.1);
        let idx = match identity_map.get(&identity).copied() {
            Some(idx) => {
                let author = &mut authors[idx];
                author.commit_count += 1;
                if author.name.is_empty() && !raw_key.0.trim().is_empty() {
                    author.name = raw_key.0.trim().to_owned();
                    author.name_search = author.name.to_lowercase();
                }
                if author.email.is_empty() && !raw_key.1.trim().is_empty() {
                    author.email = raw_key.1.trim().to_owned();
                    author.email_search = author.email.to_lowercase();
                }
                idx
            }
            None => {
                let name = raw_key.0.trim().to_owned();
                let email = raw_key.1.trim().to_owned();
                let idx = authors.len();
                identity_map.insert(identity.clone(), idx);
                authors.push(CommitAuthor {
                    identity,
                    name_search: name.to_lowercase(),
                    email_search: email.to_lowercase(),
                    name,
                    email,
                    commit_count: 1,
                });
                idx
            }
        };
        raw_cache.insert(raw_key, idx);
    }

    authors.sort_by(|left, right| {
        right
            .commit_count
            .cmp(&left.commit_count)
            .then_with(|| left.name_search.cmp(&right.name_search))
            .then_with(|| left.email_search.cmp(&right.email_search))
            .then_with(|| left.identity.cmp(&right.identity))
    });
    authors
}

impl RepoTab {
    pub fn new(id: u64, path: PathBuf) -> Self {
        let active_worktree = path.clone();
        Self {
            id,
            path,
            active_worktree,
            parent_stack: Vec::new(),
            common_dir: None,
            snapshot: None,
            snapshot_cache: LruCache::new(NonZeroUsize::new(8).unwrap_or(NonZeroUsize::MIN)),
            loading: true,
            working_tree_loading: false,
            busy: None,
            error: None,
            notice: None,
            generation: 0,
            operation_generation: 0,
            diff_generation: 0,
            sidebar_collapsed: false,
            sidebar_revision: 0,
            collapsed_sidebar_groups: SidebarGroup::ALL
                .into_iter()
                .filter(|group| group.collapsed_by_default())
                .collect(),
            collapsed_sidebar_folders: HashSet::new(),
            reviews: HashMap::new(),
        }
    }

    pub fn is_sidebar_collapsed(&self) -> bool {
        self.sidebar_collapsed
    }

    pub fn set_sidebar_collapsed(&mut self, collapsed: bool) {
        self.sidebar_collapsed = collapsed;
    }

    #[cfg(test)]
    pub fn toggle_sidebar(&mut self) {
        self.set_sidebar_collapsed(!self.sidebar_collapsed);
    }

    pub fn is_sidebar_group_collapsed(&self, group: SidebarGroup) -> bool {
        self.collapsed_sidebar_groups.contains(&group)
    }

    pub fn is_sidebar_folder_collapsed(&self, folder: &SidebarFolderId) -> bool {
        self.collapsed_sidebar_folders.contains(folder)
    }

    pub fn collapsed_sidebar_folders(&self) -> &HashSet<SidebarFolderId> {
        &self.collapsed_sidebar_folders
    }

    pub fn toggle_sidebar_folder(&mut self, folder: SidebarFolderId) {
        if !self.collapsed_sidebar_folders.remove(&folder) {
            self.collapsed_sidebar_folders.insert(folder);
        }
        self.sidebar_revision += 1;
    }

    pub fn sidebar_revision(&self) -> u64 {
        self.sidebar_revision
    }

    pub fn toggle_sidebar_group(&mut self, group: SidebarGroup) {
        if !self.collapsed_sidebar_groups.remove(&group) {
            self.collapsed_sidebar_groups.insert(group);
        }
        self.sidebar_revision += 1;
    }

    pub fn expand_sidebar_group(&mut self, group: SidebarGroup) {
        if self.collapsed_sidebar_groups.remove(&group) {
            self.sidebar_revision += 1;
        }
    }

    pub fn repo_name(&self) -> String {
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

    pub fn worktree_label(&self) -> String {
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

    pub fn changes(&self) -> &[FileChange] {
        self.snapshot
            .as_ref()
            .map_or(&[], |snapshot| &snapshot.changes)
    }

    pub fn selected_path(&self) -> Option<&Path> {
        self.review().selected_path.as_deref()
    }

    pub fn center_view(&self) -> CenterView {
        self.review().center_view
    }

    pub fn active_diff(&self) -> Option<&ActiveDiff> {
        (self.center_view() == CenterView::Diff)
            .then(|| self.review().active_diff.as_ref())
            .flatten()
    }

    pub fn active_diff_target(&self) -> Option<ActiveDiff> {
        self.active_diff().cloned()
    }

    pub fn show_graph(&mut self) {
        self.diff_generation += 1;
        self.review_mut().clear_active_diff();
    }

    fn set_active_diff(&mut self, target: ActiveDiff) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.center_view = CenterView::Diff;
        review.active_diff = Some(target);
        review.clear_diff_contents();
    }

    pub fn history(&self) -> Option<&Arc<CommitHistory>> {
        self.review().history.as_ref()
    }

    pub fn history_visibility(&self) -> &HistoryVisibility {
        &self.review().history_visibility
    }

    /// The single branch the graph is narrowed to, when exactly one solo
    /// target is active and nothing is hidden.
    #[cfg(test)]
    pub fn solo(&self) -> Option<&str> {
        let visibility = &self.review().history_visibility;
        if visibility.hidden.is_empty() && visibility.solo.len() == 1 {
            Some(visibility.solo[0].label())
        } else {
            None
        }
    }

    fn retire_history_load_for_visibility(&mut self) {
        // A load already in flight was started for the previous filter, so its
        // result must not be applied: bumping the generation retires it and
        // lets the reload for the new filter start right away.
        let review = self.review_mut();
        review.history_loading = false;
        review.history_generation += 1;
    }

    pub fn toggle_solo(&mut self, target: VisibilityTarget) -> bool {
        let changed = self.review_mut().history_visibility.toggle_solo(target);
        if changed {
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub fn add_solo_targets(&mut self, targets: Vec<VisibilityTarget>) -> bool {
        let changed = self
            .review_mut()
            .history_visibility
            .add_solo_targets(targets);
        if changed {
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub fn toggle_hide(&mut self, target: VisibilityTarget) -> bool {
        let changed = self.review_mut().history_visibility.toggle_hide(target);
        if changed {
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub fn clear_history_visibility(&mut self) -> bool {
        let changed = self.review_mut().history_visibility.clear();
        if changed {
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub fn rename_remote_visibility(&mut self, old: &str, new: &str) {
        if self.review_mut().history_visibility.rename_remote(old, new) {
            self.retire_history_load_for_visibility();
        }
    }

    pub fn commit_index_by_oid(&self, oid: [u8; 20]) -> Option<usize> {
        self.review().commit_index(oid)
    }

    pub fn commit_by_oid(&self, oid: [u8; 20]) -> Option<&CommitInfo> {
        let index = self.commit_index_by_oid(oid)?;
        self.review().history.as_ref()?.commits.get(index)
    }

    pub fn graph_layout(&self) -> Option<&Arc<GraphLayout>> {
        self.review().graph_layout.as_ref()
    }

    pub fn selected_commit(&self) -> Option<[u8; 20]> {
        let review = self.review();
        review
            .selected_commits
            .last()
            .copied()
            .or(review.active_commit)
    }

    pub fn selected_commits(&self) -> &[[u8; 20]] {
        &self.review().selected_commits
    }

    pub fn select_commit(&mut self, oid: [u8; 20]) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.selected_commits = vec![oid];
        review.active_commit = Some(oid);
        review.selected_commit_path = None;
        review.clear_comparison();
        review.clear_active_diff();
    }

    pub fn select_commit_single(&mut self, oid: [u8; 20]) {
        self.select_commit(oid);
        self.review_mut().selected_commits.clear();
    }

    pub fn clear_commit_selection(&mut self) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.selected_commits.clear();
        review.active_commit = None;
        review.selected_commit_path = None;
        review.clear_comparison();
        review.clear_active_diff();
    }

    pub fn toggle_commit_selection(&mut self, oid: [u8; 20]) -> Option<CommitPair> {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.selected_commit_path = None;
        review.clear_active_diff();

        // A plain click keeps its selection in `active_commit` only. Seed the
        // comparison selection with it so Ctrl/Cmd-clicking another commit
        // adds to the current selection instead of replacing it.
        let mut skip_toggle = false;
        if review.selected_commits.is_empty()
            && let Some(active) = review.active_commit
        {
            if active == oid {
                review.selected_commits.push(oid);
                skip_toggle = true;
            } else {
                review.selected_commits.push(active);
            }
        }
        if !skip_toggle {
            if let Some(index) = review
                .selected_commits
                .iter()
                .position(|selected| *selected == oid)
            {
                review.selected_commits.remove(index);
            } else {
                if review.selected_commits.len() == 2 {
                    review.selected_commits.remove(0);
                }
                review.selected_commits.push(oid);
            }
        }
        review.active_commit = review.selected_commits.last().copied();
        let pair = review.comparison_for_selection();
        if review.comparison_pair != pair {
            review.comparison_selected_path = None;
        }
        review.comparison_pair = pair;
        review.comparison_worktree_oid = None;
        pair
    }

    pub fn comparison_pair(&self) -> Option<CommitPair> {
        self.review().comparison_pair
    }

    pub fn comparison_target(&self) -> Option<Comparison> {
        let review = self.review();
        review.comparison_pair.map(Comparison::Commits).or_else(|| {
            review
                .comparison_worktree_oid
                .map(|oid| Comparison::Worktree { oid })
        })
    }

    pub fn compare_commit_with_worktree(&mut self, oid: [u8; 20]) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.comparison_pair = None;
        review.comparison_worktree_oid = Some(oid);
        review.comparison_selected_path = None;
        review.clear_active_diff();
    }

    pub fn swap_comparison(&mut self) {
        self.diff_generation += 1;
        let review = self.review_mut();
        if let Some(pair) = review.comparison_pair {
            review.comparison_pair = Some(pair.reversed());
            review.clear_active_diff();
        }
    }

    pub fn comparison_files(&self, target: impl Into<Comparison>) -> Option<&[FileChange]> {
        self.reviews
            .get(&self.active_worktree)?
            .comparison_files
            .peek(&target.into())
            .map(Vec::as_slice)
    }

    pub fn comparison_files_loading(&self, target: impl Into<Comparison>) -> bool {
        self.review()
            .comparison_files_loading
            .contains(&target.into())
    }

    pub fn begin_comparison_files_load(&mut self, target: impl Into<Comparison>) -> bool {
        let target = target.into();
        let review = self.review_mut();
        if review.comparison_files.contains(&target)
            || review.comparison_files_loading.contains(&target)
        {
            return false;
        }
        review.comparison_files_loading.insert(target)
    }

    pub fn finish_comparison_files_load(&mut self, worktree: &Path, target: Comparison) {
        if let Some(review) = self.reviews.get_mut(worktree) {
            review.comparison_files_loading.remove(&target);
        }
    }

    pub fn apply_comparison_files(
        &mut self,
        target: impl Into<Comparison>,
        files: Vec<FileChange>,
    ) {
        let target = target.into();
        let selection_removed = self.comparison_target() == Some(target)
            && self
                .review()
                .comparison_selected_path
                .as_ref()
                .is_some_and(|selected| {
                    !files
                        .iter()
                        .any(|file| file.path == *selected || file.path.starts_with(selected))
                });
        if selection_removed {
            self.diff_generation += 1;
        }
        let review = self.review_mut();
        review.comparison_files_loading.remove(&target);
        if selection_removed {
            review.comparison_selected_path = None;
            review.clear_active_diff();
        }
        review.comparison_files.put(target, files);
    }

    pub fn select_comparison_preview_path(&mut self) {
        let target = self.comparison_target();
        let Some(target) = target else {
            return;
        };
        if self.review().comparison_selected_path.is_some() {
            return;
        }
        let path = self
            .reviews
            .get(&self.active_worktree)
            .and_then(|review| review.comparison_files.peek(&target))
            .and_then(|files| files.first())
            .map(|file| file.path.clone());
        let Some(path) = path else {
            return;
        };
        self.diff_generation += 1;
        let review = self.review_mut();
        review.comparison_selected_path = Some(path);
        if review.center_view == CenterView::Graph {
            review.clear_diff_contents();
        }
    }

    pub fn comparison_changes(
        &self,
        target: impl Into<Comparison>,
        path: &Path,
    ) -> Vec<FileChange> {
        self.reviews
            .get(&self.active_worktree)
            .and_then(|review| review.comparison_files.peek(&target.into()))
            .map_or_else(Vec::new, |files| {
                files
                    .iter()
                    .filter(|change| change.path == path || change.path.starts_with(path))
                    .cloned()
                    .collect()
            })
    }

    pub fn comparison_selected_path(&self) -> Option<&Path> {
        self.review().comparison_selected_path.as_deref()
    }

    pub fn select_comparison_path(&mut self, path: PathBuf) {
        let Some(target) = self.comparison_target() else {
            return;
        };
        let valid = self
            .reviews
            .get(&self.active_worktree)
            .and_then(|review| review.comparison_files.peek(&target))
            .is_some_and(|files| {
                files
                    .iter()
                    .any(|change| change.path == path || change.path.starts_with(&path))
            });
        if !valid {
            return;
        }
        self.review_mut().comparison_selected_path = Some(path.clone());
        self.set_active_diff(ActiveDiff::Comparison {
            comparison: target,
            path,
        });
    }

    fn comparison_diff_target(&self) -> Option<ActiveDiff> {
        let review = self.review();
        let comparison = self.comparison_target()?;
        let path = review.comparison_selected_path.as_ref()?;
        Some(ActiveDiff::Comparison {
            comparison,
            path: path.clone(),
        })
    }

    fn accepts_diff_target(&self, target: &ActiveDiff) -> bool {
        self.accepts_diff(target)
            || (self.center_view() == CenterView::Graph
                && self.comparison_diff_target().as_ref() == Some(target))
    }

    pub fn comparison_diff(&self) -> Option<&FileDiff> {
        let review = self.review();
        (review.diff_target.is_some() && review.diff_target == self.comparison_diff_target())
            .then_some(review.diff.as_ref())
            .flatten()
    }

    pub fn clear_comparison_diff(&mut self) {
        if matches!(
            self.review().active_diff,
            Some(ActiveDiff::Comparison { .. })
        ) || self.comparison_diff_target().is_some()
        {
            self.clear_diff();
        }
    }

    pub fn begin_comparison_diff_load(
        &mut self,
        target: impl Into<Comparison>,
        path: &Path,
    ) -> Option<u64> {
        self.begin_diff_load(ActiveDiff::Comparison {
            comparison: target.into(),
            path: path.to_path_buf(),
        })
    }

    pub fn finish_comparison_diff_load(
        &mut self,
        target: Comparison,
        path: &Path,
        generation: u64,
    ) {
        self.finish_diff_load(
            &ActiveDiff::Comparison {
                comparison: target,
                path: path.to_path_buf(),
            },
            generation,
        );
    }

    pub fn accepts_comparison_diff_result(
        &self,
        target: impl Into<Comparison>,
        path: &Path,
        generation: u64,
    ) -> bool {
        self.accepts_diff_result(
            ActiveDiff::Comparison {
                comparison: target.into(),
                path: path.to_path_buf(),
            },
            generation,
        )
    }

    pub fn apply_comparison_diff(&mut self, target: impl Into<Comparison>, diff: Arc<FileDiff>) {
        self.apply_diff(
            ActiveDiff::Comparison {
                comparison: target.into(),
                path: diff.path.clone(),
            },
            (*diff).clone(),
        );
    }

    pub fn commit_search_query(&self) -> &str {
        &self.review().commit_search_query
    }

    pub fn sidebar_search_query(&self) -> &str {
        &self.review().sidebar_search_query
    }

    pub fn set_sidebar_search_query(&mut self, query: String) {
        self.review_mut().sidebar_search_query = query;
    }

    pub fn commit_search_match_count(&self) -> usize {
        self.review().commit_search_matches.len()
    }

    pub fn commit_search_match_position(&self) -> Option<usize> {
        (self.commit_search_match_count() > 0)
            .then_some(self.review().commit_search_match_index + 1)
    }

    pub fn commit_search_match_oid(&self) -> Option<[u8; 20]> {
        self.review().active_commit_search_oid()
    }

    pub fn set_commit_search_query(&mut self, query: String) -> Option<[u8; 20]> {
        let preferred_oid = self.commit_search_match_oid();
        let review = self.review_mut();
        review.commit_search_query = query;
        review.refresh_commit_search(preferred_oid);
        let oid = review.active_commit_search_oid();
        if let Some(oid) = oid {
            self.select_commit(oid);
        }
        oid
    }

    pub fn step_commit_search(&mut self, forward: bool) -> Option<[u8; 20]> {
        let count = self.commit_search_match_count();
        if count == 0 {
            return None;
        }
        let index = self.review().commit_search_match_index;
        let next = if forward {
            (index + 1) % count
        } else {
            (index + count - 1) % count
        };
        self.review_mut().commit_search_match_index = next;
        let oid = self.commit_search_match_oid()?;
        self.select_commit(oid);
        Some(oid)
    }

    pub fn commit_author_filter_active(&self) -> bool {
        !self.review().commit_author_filter.is_empty()
    }

    #[cfg(test)]
    pub fn is_commit_author_selected(&self, identity: &str) -> bool {
        self.review().commit_author_filter.contains(identity)
    }

    #[cfg(test)]
    pub fn commit_matches_author_filter(&self, oid: [u8; 20]) -> bool {
        self.review().commit_author_matches.contains(&oid)
    }

    pub fn commit_author_match_oids(&self) -> Arc<HashSet<[u8; 20]>> {
        self.review().commit_author_matches.clone()
    }

    pub fn commit_authors(&self) -> Arc<Vec<CommitAuthor>> {
        self.review()
            .commit_authors
            .get_or_init(|| {
                let Some(history) = self.history() else {
                    return Arc::new(Vec::new());
                };
                Arc::new(compute_commit_authors(history))
            })
            .clone()
    }

    pub fn selected_commit_author_identities(&self) -> Vec<String> {
        self.review().commit_author_filter.iter().cloned().collect()
    }

    pub fn set_commit_author_filter(&mut self, identities: &[String]) {
        let review = self.review_mut();
        let index = review.commit_author_index();
        review.commit_author_filter.clear();
        for identity in identities {
            if index.contains_key(identity) {
                review.commit_author_filter.insert(identity.clone());
            }
        }
        review.refresh_commit_author_filter();
    }

    #[cfg(test)]
    pub fn toggle_commit_author_filter(&mut self, identity: &str) {
        let review = self.review_mut();
        let index = review.commit_author_index();
        if !review.commit_author_filter.remove(identity) && index.contains_key(identity) {
            review.commit_author_filter.insert(identity.to_owned());
        }
        review.refresh_commit_author_filter();
    }

    #[cfg(test)]
    pub fn clear_commit_author_filter(&mut self) {
        let review = self.review_mut();
        review.commit_author_filter.clear();
        review.commit_author_matches = Arc::default();
    }

    pub fn commit_changes(&self, oid: [u8; 20], path: &Path) -> Vec<FileChange> {
        self.reviews
            .get(&self.active_worktree)
            .and_then(|review| review.commit_files.peek(&oid))
            .map_or_else(Vec::new, |files| {
                files
                    .iter()
                    .filter(|change| change.path == path || change.path.starts_with(path))
                    .cloned()
                    .collect()
            })
    }

    pub fn commit_files(&self, oid: [u8; 20]) -> Option<&[FileChange]> {
        self.reviews
            .get(&self.active_worktree)?
            .commit_files
            .peek(&oid)
            .map(Vec::as_slice)
    }

    pub fn commit_files_loading(&self, oid: [u8; 20]) -> bool {
        self.review().commit_files_loading.contains(&oid)
    }

    pub fn begin_commit_files_load(&mut self, oid: [u8; 20]) -> bool {
        let review = self.review_mut();
        if review.commit_files.contains(&oid) || review.commit_files_loading.contains(&oid) {
            return false;
        }
        review.commit_files_loading.insert(oid)
    }

    pub fn clear_commit_files_loading(&mut self) {
        self.review_mut().commit_files_loading.clear();
        self.review_mut().comparison_files_loading.clear();
        self.review_mut().diff_request = None;
    }

    pub fn finish_commit_files_load(&mut self, oid: [u8; 20]) {
        self.review_mut().commit_files_loading.remove(&oid);
    }

    pub fn apply_commit_files(&mut self, oid: [u8; 20], files: Vec<FileChange>) {
        let selection_removed = self.selected_commit() == Some(oid)
            && self
                .review()
                .selected_commit_path
                .as_ref()
                .is_some_and(|selected| {
                    !files
                        .iter()
                        .any(|file| file.path == *selected || file.path.starts_with(selected))
                });
        if selection_removed {
            self.diff_generation += 1;
        }
        let review = self.review_mut();
        review.commit_files_loading.remove(&oid);
        if selection_removed {
            review.selected_commit_path = None;
            if matches!(review.active_diff, Some(ActiveDiff::Commit { oid: active, .. }) if active == oid)
            {
                review.clear_active_diff();
            }
        }
        review.commit_files.put(oid, files);
    }

    pub fn selected_commit_path(&self) -> Option<&Path> {
        self.review().selected_commit_path.as_deref()
    }

    pub fn select_commit_path(&mut self, path: PathBuf) {
        let oid = self.selected_commit();
        let Some(oid) = oid else {
            return;
        };
        let valid = self
            .reviews
            .get(&self.active_worktree)
            .and_then(|review| review.commit_files.peek(&oid))
            .is_some_and(|files| {
                files
                    .iter()
                    .any(|change| change.path == path || change.path.starts_with(&path))
            });
        if !valid {
            return;
        }
        self.review_mut().selected_commit_path = Some(path.clone());
        self.set_active_diff(ActiveDiff::Commit { oid, path });
    }

    pub fn diff_commit(&self) -> Option<[u8; 20]> {
        match self.active_diff() {
            Some(ActiveDiff::Commit { oid, .. }) => Some(*oid),
            _ => None,
        }
    }

    pub fn begin_diff_load(&mut self, target: ActiveDiff) -> Option<u64> {
        let generation = self.diff_generation + 1;
        if !self.accepts_diff_target(&target) {
            return None;
        }
        let review = self.review_mut();
        if review
            .diff_request
            .as_ref()
            .is_some_and(|(request, _)| request == &target)
        {
            return None;
        }
        review.diff_request = Some((target, generation));
        self.diff_generation = generation;
        Some(generation)
    }

    pub fn finish_diff_load(&mut self, target: &ActiveDiff, generation: u64) {
        let review = self.review_mut();
        if review
            .diff_request
            .as_ref()
            .is_some_and(|request| request == &(target.clone(), generation))
        {
            review.diff_request = None;
        }
    }

    pub fn begin_operation(&mut self) -> u64 {
        self.operation_generation += 1;
        self.operation_generation
    }

    pub fn accepts_operation(&self, generation: u64) -> bool {
        self.operation_generation == generation
    }

    pub fn finish_operation(&mut self, generation: u64) -> bool {
        if !self.accepts_operation(generation) {
            return false;
        }
        self.operation_generation += 1;
        self.busy = None;
        true
    }

    pub fn accepts_diff_result(&self, target: ActiveDiff, generation: u64) -> bool {
        self.diff_generation == generation
            && self
                .review()
                .diff_request
                .as_ref()
                .is_some_and(|request| request == &(target.clone(), generation))
            && self.accepts_diff_target(&target)
    }

    pub fn accepts_diff(&self, target: &ActiveDiff) -> bool {
        self.active_diff() == Some(target)
    }

    pub fn history_needs_load(&self) -> bool {
        let review = self.review();
        let snapshot = self.snapshot.as_ref();
        !review.history_loading
            && (!review.history_loaded
                || review.history_head != snapshot.and_then(|snapshot| snapshot.head)
                || review.history_refs != snapshot.map(|snapshot| snapshot.refs_fingerprint)
                || review.loaded_history_visibility.as_ref() != Some(&review.history_visibility))
    }

    pub fn history_loading(&self) -> bool {
        self.review().history_loading
    }

    pub fn begin_history_load(&mut self) -> Option<u64> {
        if self.snapshot.is_none() || !self.history_needs_load() {
            return None;
        }
        let review = self.review_mut();
        review.history_loading = true;
        review.history_generation += 1;
        Some(review.history_generation)
    }

    pub fn accepts_history_result(&self, generation: u64) -> bool {
        self.review().history_loading && self.review().history_generation == generation
    }

    pub fn finish_history_load(&mut self) {
        let review = self.review_mut();
        review.history_loading = false;
        review.history_generation += 1;
    }

    /// Apply a complete history result and end the load session.
    #[cfg(test)]
    pub fn apply_history(&mut self, history: CommitHistory, graph_layout: GraphLayout) {
        self.apply_history_inner(history, graph_layout, None);
        let review = self.review_mut();
        review.history_loading = false;
        review.history_generation += 1;
    }

    pub fn apply_history_with_authors(
        &mut self,
        history: CommitHistory,
        graph_layout: GraphLayout,
        authors: Arc<Vec<CommitAuthor>>,
    ) {
        self.apply_history_inner(history, graph_layout, Some(authors));
        let review = self.review_mut();
        review.history_loading = false;
        review.history_generation += 1;
    }

    /// Apply a fast first page without ending the load session. The full
    /// history is still loading in the background and will be applied on the
    /// same generation guard.
    #[cfg(test)]
    pub fn apply_history_page(&mut self, history: CommitHistory, graph_layout: GraphLayout) {
        self.apply_history_inner(history, graph_layout, None);
    }

    pub fn apply_history_page_with_authors(
        &mut self,
        history: CommitHistory,
        graph_layout: GraphLayout,
        authors: Arc<Vec<CommitAuthor>>,
    ) {
        self.apply_history_inner(history, graph_layout, Some(authors));
    }

    /// Recomputes graph layout when working-tree dirtiness flips while `HEAD`
    /// has a stash above it, so the first stash switches between straight lane 0
    /// (clean) and a side lane leaving room for `// WIP` (dirty).
    pub fn sync_graph_layout_wip_reservation(&mut self) {
        let reserve_wip_lane = !self.changes().is_empty();
        let Some(history) = self.review().history.clone() else {
            return;
        };
        let has_stash = review_model::head_has_stash_above(
            history
                .commits
                .iter()
                .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
            history.head,
        );
        if !has_stash {
            return;
        }
        let pinned_colors = {
            let review = self.review();
            (!review.base_commit_colors.is_empty()).then_some(review.base_commit_colors.clone())
        };
        let layout = review_model::layout_graph_with_head_and_colors(
            history
                .commits
                .iter()
                .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
            history.head,
            !history.is_complete(),
            reserve_wip_lane,
            pinned_colors.as_deref(),
        );
        self.review_mut().graph_layout = Some(Arc::new(layout));
    }

    pub(crate) fn base_commit_colors(&self) -> Arc<HashMap<[u8; 20], usize>> {
        self.review().base_commit_colors.clone()
    }

    fn apply_history_inner(
        &mut self,
        history: CommitHistory,
        graph_layout: GraphLayout,
        precomputed_authors: Option<Arc<Vec<CommitAuthor>>>,
    ) {
        let preferred_search_oid = self.commit_search_match_oid();
        let refs_fingerprint = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.refs_fingerprint);
        if matches!(
            self.review().active_diff,
            Some(ActiveDiff::Commit { .. } | ActiveDiff::Comparison { .. })
        ) {
            self.diff_generation += 1;
        }
        let review = self.review_mut();
        review.history_loaded = true;
        review.history_head = history.head;
        review.history_refs = refs_fingerprint;
        review.loaded_history_visibility = Some(review.history_visibility.clone());

        // Only check the small set of active/selected OIDs instead of allocating
        // a full HashSet over every commit on the main thread.
        let mut needed_oids: Vec<[u8; 20]> = Vec::new();
        let mut push_needed = |oid: [u8; 20]| {
            if !needed_oids.contains(&oid) {
                needed_oids.push(oid);
            }
        };
        for &oid in &review.selected_commits {
            push_needed(oid);
        }
        if let Some(oid) = review.active_commit {
            push_needed(oid);
        }
        if let Some(oid) = review.comparison_worktree_oid {
            push_needed(oid);
        }
        match &review.active_diff {
            Some(ActiveDiff::Commit { oid, .. }) => push_needed(*oid),
            Some(ActiveDiff::Comparison {
                comparison: Comparison::Commits(pair),
                ..
            }) => {
                push_needed(pair.base);
                push_needed(pair.target);
            }
            Some(ActiveDiff::Comparison {
                comparison: Comparison::Worktree { oid },
                ..
            }) => push_needed(*oid),
            _ => {}
        }
        let mut found_oids: Vec<[u8; 20]> = Vec::with_capacity(needed_oids.len());
        if !needed_oids.is_empty() {
            for commit in &history.commits {
                if needed_oids.contains(&commit.oid) && !found_oids.contains(&commit.oid) {
                    found_oids.push(commit.oid);
                    if found_oids.len() == needed_oids.len() {
                        break;
                    }
                }
            }
        }
        let oid_exists = |oid: &[u8; 20]| found_oids.contains(oid);

        review.selected_commits.retain(|oid| oid_exists(oid));
        if review.active_commit.is_some_and(|oid| !oid_exists(&oid)) {
            review.active_commit = None;
        }
        let selected_commit = review
            .selected_commits
            .last()
            .copied()
            .or(review.active_commit);
        if review
            .selected_commit_path
            .as_ref()
            .is_some_and(|selected| {
                selected_commit.is_none_or(|oid| {
                    review.commit_files.peek(&oid).is_none_or(|files| {
                        !files
                            .iter()
                            .any(|file| file.path == *selected || file.path.starts_with(selected))
                    })
                })
            })
        {
            review.selected_commit_path = None;
        }
        if review.history_visibility.is_empty() && !history.commits.is_empty() {
            let colors: HashMap<[u8; 20], usize> = history
                .commits
                .iter()
                .zip(graph_layout.rows.iter())
                .map(|(commit, row)| (commit.oid, usize::from(row.color)))
                .collect();
            review.base_commit_colors = Arc::new(colors);
        }
        review.graph_layout = Some(Arc::new(graph_layout));
        review.history = Some(Arc::new(history));
        review.commit_index_by_oid = OnceLock::new();
        review.comparison_pair = review.comparison_for_selection();
        if review.comparison_pair.is_some() {
            review.comparison_worktree_oid = None;
        }
        if review
            .comparison_worktree_oid
            .is_some_and(|oid| !oid_exists(&oid))
        {
            review.comparison_worktree_oid = None;
            review.comparison_selected_path = None;
        }
        if let Some(ActiveDiff::Comparison { comparison, path }) = &review.active_diff {
            let path = path.clone();
            review.active_diff = match comparison {
                Comparison::Commits(_) => {
                    review.comparison_pair.map(|pair| ActiveDiff::Comparison {
                        comparison: pair.into(),
                        path: path.clone(),
                    })
                }
                Comparison::Worktree { oid } => review
                    .comparison_worktree_oid
                    .filter(|current| current == oid)
                    .map(|oid| ActiveDiff::Comparison {
                        comparison: Comparison::Worktree { oid },
                        path: path.clone(),
                    }),
            };
        }
        if !(review.comparison_pair.is_some() || review.comparison_worktree_oid.is_some()) {
            review.comparison_selected_path = None;
        }
        review.commit_authors = match precomputed_authors {
            Some(authors) => {
                let cell = OnceLock::new();
                let _ = cell.set(authors);
                cell
            }
            None => OnceLock::new(),
        };
        review.commit_author_oids = OnceLock::new();
        let diff_invalidated = matches!(
            review.active_diff,
            Some(ActiveDiff::Commit { oid, .. }) if !oid_exists(&oid)
        ) || matches!(
            review.active_diff,
            Some(ActiveDiff::Comparison { comparison: Comparison::Commits(pair), .. })
                if !oid_exists(&pair.base) || !oid_exists(&pair.target)
        ) || matches!(
            review.active_diff,
            Some(ActiveDiff::Comparison { comparison: Comparison::Worktree { oid }, .. })
                if !oid_exists(&oid)
        );
        if matches!(
            review.active_diff,
            Some(ActiveDiff::Commit { .. } | ActiveDiff::Comparison { .. })
        ) {
            review.diff = None;
            review.diff_target = None;
            review.diff_request = None;
        }
        if diff_invalidated {
            review.clear_active_diff();
        }
        review.refresh_commit_search(preferred_search_oid);
        review.refresh_commit_author_filter();
    }

    pub fn selected_change(&self) -> Option<&FileChange> {
        let path = self.selected_path()?;
        let staged = self.selected_change_is_staged();
        self.changes().iter().find(|change| {
            change.path == path
                && if staged {
                    change.staged.is_some()
                } else {
                    change.unstaged.is_some()
                }
        })
    }

    pub fn selected_changes(&self) -> Vec<FileChange> {
        let Some(path) = self.selected_path() else {
            return Vec::new();
        };
        let staged = self.selected_change_is_staged();
        self.changes()
            .iter()
            .filter(|change| {
                (change.path == path || change.path.starts_with(path))
                    && if staged {
                        change.staged.is_some()
                    } else {
                        change.unstaged.is_some()
                    }
            })
            .cloned()
            .collect()
    }

    pub fn selected_change_is_staged(&self) -> bool {
        self.review().selected_change_staged
    }

    pub fn diff(&self) -> Option<&FileDiff> {
        let review = self.review();
        (self.center_view() == CenterView::Diff && review.diff_target == review.active_diff)
            .then_some(review.diff.as_ref())
            .flatten()
    }

    pub fn commit_message(&self) -> &str {
        &self.review().commit_message
    }

    pub fn set_commit_message(&mut self, message: String) {
        self.review_mut().commit_message = message;
    }

    pub fn no_verify(&self) -> bool {
        self.review().no_verify
    }

    pub fn set_no_verify(&mut self, no_verify: bool) {
        self.review_mut().no_verify = no_verify;
    }

    pub fn amend(&self) -> bool {
        self.review().amend
    }

    pub fn can_amend(&self) -> bool {
        self.busy.is_none()
            && self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.head.is_some())
    }

    pub fn set_amend(&mut self, amend: bool) -> bool {
        self.operation_generation += 1;
        self.review_mut().amend = amend;
        amend && self.commit_message().trim().is_empty() && self.can_amend()
    }

    pub fn begin_amend_message_load(&mut self) -> Option<u64> {
        if !self.amend() || !self.can_amend() || !self.commit_message().trim().is_empty() {
            return None;
        }
        Some(self.begin_operation())
    }

    pub fn apply_amend_message(&mut self, generation: u64, message: String) -> bool {
        if !self.amend()
            || !self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.head.is_some())
            || !self.accepts_operation(generation)
            || !self.commit_message().trim().is_empty()
        {
            return false;
        }
        self.set_commit_message(message);
        true
    }

    pub fn clear_commit_draft(&mut self) {
        self.operation_generation += 1;
        let review = self.review_mut();
        review.commit_message.clear();
        review.amend = false;
    }

    pub fn select(&mut self, path: PathBuf) {
        let matching = self
            .changes()
            .iter()
            .filter(|change| change.path == path || change.path.starts_with(&path))
            .collect::<Vec<_>>();
        let staged = matching
            .first()
            .is_some_and(|change| change.staged.is_some() && change.unstaged.is_none())
            && matching
                .iter()
                .all(|change| change.staged.is_some() && change.unstaged.is_none());
        self.select_change(path, staged);
    }

    pub fn select_staged(&mut self, path: PathBuf) {
        if self.changes().iter().any(|change| {
            (change.path == path || change.path.starts_with(&path)) && change.staged.is_some()
        }) {
            self.select_change(path, true);
        }
    }

    fn select_change(&mut self, path: PathBuf, staged: bool) {
        let review = self.review_mut();
        review.selected_path = Some(path.clone());
        review.selected_change_staged = staged;
        self.set_active_diff(ActiveDiff::Worktree { path });
    }

    #[cfg(test)]
    pub fn begin_worktree_switch(&mut self, path: PathBuf) -> bool {
        self.begin_context_switch(path, Vec::new())
    }

    pub fn begin_context_switch(&mut self, path: PathBuf, parent_stack: Vec<PathBuf>) -> bool {
        if self.active_worktree == path && self.parent_stack == parent_stack {
            return false;
        }
        self.operation_generation += 1;
        self.review_mut().history_loading = false;
        self.review_mut().history_generation += 1;
        self.review_mut().commit_files_loading.clear();
        self.review_mut().comparison_files_loading.clear();
        self.review_mut().diff_request = None;
        if let Some(snapshot) = self.snapshot.take() {
            self.snapshot_cache
                .put(self.active_worktree.clone(), snapshot);
        }
        self.active_worktree = path;
        self.parent_stack = parent_stack;
        self.snapshot = self.snapshot_cache.pop(&self.active_worktree);
        self.loading = self.snapshot.is_none();
        self.busy = None;
        self.error = None;
        self.notice = None;
        self.generation += 1;
        self.diff_generation += 1;
        true
    }

    pub fn navigation_root(&self) -> PathBuf {
        self.parent_stack
            .first()
            .cloned()
            .unwrap_or_else(|| self.active_worktree.clone())
    }

    pub fn owns_worktree(&self, path: &Path) -> bool {
        self.path == path
            || self.active_worktree == path
            || self.snapshot_cache.iter().any(|(cached, _)| cached == path)
            || self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.context.work_dir == path)
    }

    pub fn owns_repository(&self, common_dir: &Path) -> bool {
        self.common_dir.as_deref() == Some(common_dir)
            || self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.context.common_dir == common_dir)
    }

    /// Applies the cheap half of a snapshot to a tab that has never been read.
    ///
    /// Only the repository identity and the refs are known at this point. The
    /// working tree — changes, worktrees, stashes, submodules — arrives later
    /// through [`Self::apply_snapshot`], which replaces this snapshot with the
    /// complete one. Nothing that depends on the working tree is touched here,
    /// so a tab that was already showing something keeps showing it.
    pub fn apply_fast_snapshot(&mut self, snapshot: RepoSnapshot) {
        self.active_worktree = snapshot.context.work_dir.clone();
        self.parent_stack = snapshot.context.parent_stack.clone();
        if self.common_dir.is_none() {
            self.common_dir = Some(snapshot.context.common_dir.clone());
        }
        let review = self.review_mut();
        review.history_visibility.prune(
            &snapshot.branches,
            &snapshot.remote_branches,
            &snapshot.remotes,
        );
        // The graph is loaded against this snapshot right after this call.
        // Recording the head and refs it was built from keeps the working-tree
        // half — which arrives later with the same head and the same refs — from
        // treating the in-flight history load as stale.
        review.history_head = snapshot.head;
        review.history_refs = Some(snapshot.refs_fingerprint);
        self.snapshot = Some(snapshot);
        self.sidebar_revision += 1;
        self.loading = false;
        // The working tree is read after the graph's first history page; until
        // then the change list is unknown rather than empty.
        self.working_tree_loading = true;
        self.error = None;
    }

    /// Ends the placeholder state of a working-tree scan that failed.
    pub fn finish_working_tree_load(&mut self) {
        self.working_tree_loading = false;
        self.sidebar_revision += 1;
    }

    pub fn apply_snapshot(&mut self, mut snapshot: RepoSnapshot) {
        let had_changes = !self.changes().is_empty();
        self.active_worktree = snapshot.context.work_dir.clone();
        self.parent_stack = snapshot.context.parent_stack.clone();
        if self.common_dir.is_none() {
            self.common_dir = Some(snapshot.context.common_dir.clone());
        }
        self.review_mut().history_visibility.prune(
            &snapshot.branches,
            &snapshot.remote_branches,
            &snapshot.remotes,
        );
        if self.review().history_loaded
            && (self.review().history_head != snapshot.head
                || self.review().history_refs != Some(snapshot.refs_fingerprint)
                || self.review().loaded_history_visibility.as_ref()
                    != Some(&self.review().history_visibility))
        {
            // Keep the previous commits and layout on screen while the
            // refreshed history loads in the background so stash, pop, or
            // commit updates never flash an empty graph frame.
            let review = self.review_mut();
            review.history_loaded = false;
            review.history_loading = false;
            review.history_generation += 1;
        } else if self.review().history_loading
            && (self.review().history_head != snapshot.head
                || self.review().history_refs != Some(snapshot.refs_fingerprint))
        {
            let review = self.review_mut();
            review.history_loading = false;
            review.history_generation += 1;
        }
        snapshot
            .changes
            .sort_by(|a, b| crate::file_order::compare_paths(&a.path, &b.path));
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
                    review.clear_active_diff();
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
                    review.clear_diff_contents();
                }
            }
            None => {}
        }
        let review = self.review_mut();
        review
            .viewed
            .retain(|path| change_paths.contains(path.as_path()));
        self.snapshot = Some(snapshot);
        self.sidebar_revision += 1;
        self.loading = false;
        self.working_tree_loading = false;
        self.error = None;
        if had_changes != !self.changes().is_empty() {
            self.sync_graph_layout_wip_reservation();
        }
    }

    pub fn apply_diff(&mut self, target: ActiveDiff, diff: FileDiff) {
        if !self.accepts_diff_target(&target) || target.path() != diff.path {
            return;
        }
        let fingerprint = diff.fingerprint;
        let path = diff.path.clone();
        let review = self.review_mut();
        if review
            .viewed_hashes
            .get(&path)
            .is_some_and(|old| old != &fingerprint)
        {
            review.viewed.remove(&path);
        }
        review.viewed_hashes.insert(path, fingerprint);
        review.diff_target = Some(target);
        review.diff = Some(diff);
    }

    pub fn clear_diff(&mut self) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.diff = None;
        review.diff_target = None;
        review.diff_request = None;
    }

    pub fn toggle_viewed(&mut self) {
        let Some(path) = self.selected_path().map(ToOwned::to_owned) else {
            return;
        };
        let review = self.review_mut();
        if !review.viewed.remove(&path) {
            review.viewed.insert(path);
        }
    }

    pub fn is_viewed(&self, path: &Path) -> bool {
        self.review().viewed.contains(path)
    }

    pub fn reviewed_count(&self) -> usize {
        self.review().viewed.len()
    }

    pub fn has_staged_changes(&self) -> bool {
        self.changes().iter().any(FileChange::is_staged)
    }

    pub fn can_commit(&self) -> bool {
        let has_commit_target = self.has_staged_changes()
            || (self.amend()
                && self
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.head.is_some()));
        has_commit_target && !self.commit_message().trim().is_empty() && self.busy.is_none()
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
mod tests {
    use super::*;
    use git_core::{ChangeKind, RepoContext};

    fn snapshot(work_dir: &str, file: &str) -> RepoSnapshot {
        RepoSnapshot {
            context: RepoContext {
                work_dir: PathBuf::from(work_dir),
                git_dir: PathBuf::from(format!("{work_dir}/.git")),
                common_dir: PathBuf::from("/repo/.git"),
                parent_stack: Vec::new(),
            },
            branch: "main".into(),
            head: None,
            branches: vec!["main".into()],
            remote_branches: Vec::new(),
            tags: Vec::new(),
            branch_tips: Vec::new(),
            tag_tips: Vec::new(),
            branch_upstreams: Vec::new(),
            remotes: Vec::new(),
            remote_url: None,
            refs_fingerprint: 0,
            sidebar_fingerprint: 0,
            stashes: Vec::new(),
            worktrees: Vec::new(),
            submodules: Vec::new(),
            changes: vec![FileChange {
                path: PathBuf::from(file),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Modified),
            }],
        }
    }

    fn diff(content: &str) -> FileDiff {
        diff_at(Path::new("a.rs"), content)
    }

    fn diff_at(path: &Path, content: &str) -> FileDiff {
        let fingerprint = content.bytes().fold(0_u64, |hash, byte| {
            hash.wrapping_mul(31).wrapping_add(byte as u64)
        });
        FileDiff {
            path: path.to_path_buf(),
            rows: std::sync::Arc::new(vec![review_model::DiffRow::CodeLine {
                old_line: None,
                new_line: Some(1),
                kind: review_model::LineKind::Added,
                content: content.into(),
                word_highlights: Default::default(),
            }]),
            patch: String::new(),
            added: 1,
            removed: 0,
            fingerprint,
        }
    }

    #[test]
    fn snapshot_does_not_open_an_automatic_first_file_diff() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        assert_eq!(tab.center_view(), CenterView::Graph);
        assert!(tab.active_diff().is_none());
        assert!(tab.selected_path().is_none());
        assert!(tab.diff().is_none());

        tab.select("a.rs".into());
        assert_eq!(tab.center_view(), CenterView::Diff);
        tab.show_graph();
        assert_eq!(tab.center_view(), CenterView::Graph);
        assert!(tab.active_diff().is_none());
        assert_eq!(tab.selected_path(), Some(Path::new("a.rs")));
    }

    #[test]
    fn history_load_waits_for_a_snapshot_without_sticking() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        assert!(tab.begin_history_load().is_none());
        assert!(!tab.history_loading());

        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        assert!(tab.begin_history_load().is_some());
        assert!(tab.history_loading());
    }

    #[test]
    fn first_page_keeps_the_history_session_open_until_full_history_arrives() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        let generation = tab.begin_history_load().unwrap();

        tab.apply_history_page(
            CommitHistory {
                head: Some([1; 20]),
                commits: vec![git_core::CommitInfo {
                    oid: [1; 20],
                    parents: Default::default(),
                    author_name: "A".into(),
                    author_email: "a@example.invalid".into(),
                    authored_at: "2026-01-01T00:00:00Z".into(),
                    subject: "first page".into(),
                    refs: Vec::new(),
                }],
                truncated: false,
            },
            GraphLayout::default(),
        );
        assert!(tab.history_loading());
        assert!(tab.accepts_history_result(generation));
        assert_eq!(tab.history().map(|history| history.commits.len()), Some(1));

        tab.apply_history(
            CommitHistory {
                head: Some([1; 20]),
                commits: vec![
                    git_core::CommitInfo {
                        oid: [1; 20],
                        parents: Default::default(),
                        author_name: "A".into(),
                        author_email: "a@example.invalid".into(),
                        authored_at: "2026-01-01T00:00:00Z".into(),
                        subject: "first page".into(),
                        refs: Vec::new(),
                    },
                    git_core::CommitInfo {
                        oid: [2; 20],
                        parents: Default::default(),
                        author_name: "B".into(),
                        author_email: "b@example.invalid".into(),
                        authored_at: "2026-01-01T00:00:00Z".into(),
                        subject: "full history".into(),
                        refs: Vec::new(),
                    },
                ],
                truncated: false,
            },
            GraphLayout::default(),
        );
        assert!(!tab.history_loading());
        assert_eq!(tab.history().map(|history| history.commits.len()), Some(2));
    }

    #[test]
    fn stale_history_result_is_rejected_after_a_snapshot_change() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        let first = tab.begin_history_load().unwrap();
        assert!(tab.accepts_history_result(first));

        let mut snapshot = snapshot("/repo", "a.rs");
        snapshot.refs_fingerprint = 1;
        tab.apply_snapshot(snapshot);
        assert!(!tab.accepts_history_result(first));
        let second = tab.begin_history_load().unwrap();
        assert_ne!(first, second);
        assert!(tab.accepts_history_result(second));
    }

    #[test]
    fn reference_changes_invalidate_history_without_a_head_change() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let mut initial = snapshot("/repo", "a.rs");
        initial.refs_fingerprint = 1;
        tab.apply_snapshot(initial);
        assert!(tab.begin_history_load().is_some());
        tab.finish_history_load();
        tab.apply_history(CommitHistory::default(), GraphLayout::default());
        assert!(!tab.history_needs_load());

        let mut snapshot = snapshot("/repo", "a.rs");
        snapshot.refs_fingerprint = 2;
        tab.apply_snapshot(snapshot);
        assert!(tab.history().is_some());
        assert!(tab.history_needs_load());
    }

    #[test]
    fn refreshes_do_not_discard_operation_results() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let operation = tab.begin_operation();
        tab.generation += 1;
        assert!(tab.accepts_operation(operation));
        let next = tab.begin_operation();
        assert!(!tab.accepts_operation(operation));
        assert!(tab.accepts_operation(next));
        assert!(tab.begin_worktree_switch(PathBuf::from("/linked")));
        assert!(!tab.accepts_operation(next));

        let operation = tab.begin_operation();
        tab.busy = Some("Staging…".into());
        assert!(tab.finish_operation(operation));
        assert!(tab.busy.is_none());
        assert!(!tab.finish_operation(operation));
    }

    #[test]
    fn changed_content_clears_viewed_state() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        tab.select("a.rs".into());
        tab.apply_diff(
            ActiveDiff::Worktree {
                path: "a.rs".into(),
            },
            diff("first"),
        );
        tab.toggle_viewed();
        assert_eq!(tab.reviewed_count(), 1);
        tab.apply_diff(
            ActiveDiff::Worktree {
                path: "a.rs".into(),
            },
            diff("second"),
        );
        assert_eq!(tab.reviewed_count(), 0);
    }

    #[test]
    fn partially_staged_selection_keeps_the_requested_section_and_rejects_stale_results() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let mut snapshot = snapshot("/repo", "a.rs");
        snapshot.changes[0].staged = Some(ChangeKind::Modified);
        tab.apply_snapshot(snapshot);
        tab.select_staged("a.rs".into());
        assert!(tab.selected_change_is_staged());
        let target = ActiveDiff::Worktree {
            path: "a.rs".into(),
        };
        let staged_request = tab.begin_diff_load(target.clone()).unwrap();

        tab.select("a.rs".into());
        assert!(!tab.selected_change_is_staged());
        let unstaged_request = tab.begin_diff_load(target.clone()).unwrap();
        assert!(!tab.accepts_diff_result(target.clone(), staged_request));
        assert!(tab.accepts_diff_result(target, unstaged_request));
    }

    #[test]
    fn snapshot_updates_follow_the_remaining_change_section() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let mut initial = snapshot("/repo", "a.rs");
        initial.changes[0].staged = Some(ChangeKind::Modified);
        tab.apply_snapshot(initial);
        tab.select_staged("a.rs".into());

        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        assert!(!tab.selected_change_is_staged());
        assert_eq!(tab.center_view(), CenterView::Diff);
        assert!(tab.selected_change().is_some());
        assert!(tab.diff().is_none());
    }

    #[test]
    fn stale_diff_result_is_ignored() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        tab.select("other.rs".into());
        tab.apply_diff(
            ActiveDiff::Worktree {
                path: "a.rs".into(),
            },
            diff("stale"),
        );
        assert!(tab.diff().is_none());
    }

    #[test]
    fn newer_diff_request_invalidates_an_earlier_result_for_the_same_path() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        tab.select("a.rs".into());
        let target = ActiveDiff::Worktree {
            path: "a.rs".into(),
        };
        let first = tab.begin_diff_load(target.clone()).unwrap();
        assert!(tab.accepts_diff_result(target.clone(), first));
        tab.select("a.rs".into());
        let second = tab.begin_diff_load(target.clone()).unwrap();
        assert!(!tab.accepts_diff_result(target.clone(), first));
        assert!(tab.accepts_diff_result(target, second));
    }

    #[test]
    fn stale_diff_completion_releases_the_same_target_for_reloading() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        tab.select("a.rs".into());
        let target = ActiveDiff::Worktree {
            path: "a.rs".into(),
        };
        let stale = tab.begin_diff_load(target.clone()).unwrap();
        tab.diff_generation += 1;
        assert!(!tab.accepts_diff_result(target.clone(), stale));

        tab.finish_diff_load(&target, stale);
        let current = tab.begin_diff_load(target.clone()).unwrap();
        assert_ne!(stale, current);
        assert!(tab.accepts_diff_result(target, current));
    }

    #[test]
    fn stale_diff_completion_does_not_clear_a_newer_request() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        tab.select("a.rs".into());
        let target = ActiveDiff::Worktree {
            path: "a.rs".into(),
        };
        let stale = tab.begin_diff_load(target.clone()).unwrap();
        tab.select("a.rs".into());
        let current = tab.begin_diff_load(target.clone()).unwrap();

        tab.finish_diff_load(&target, stale);
        assert!(tab.accepts_diff_result(target, current));
    }

    #[test]
    fn returning_to_the_same_diff_rejects_the_previous_async_request() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        let target = ActiveDiff::Worktree {
            path: "a.rs".into(),
        };
        tab.select("a.rs".into());
        let stale = tab.begin_diff_load(target.clone()).unwrap();
        tab.show_graph();
        assert!(!tab.accepts_diff_result(target.clone(), stale));
        assert!(tab.diff().is_none());

        tab.select("a.rs".into());
        let current = tab.begin_diff_load(target.clone()).unwrap();
        assert!(!tab.accepts_diff_result(target.clone(), stale));
        assert!(tab.accepts_diff_result(target, current));
    }

    #[test]
    fn graph_mode_hides_loaded_diff_and_preserves_file_selection() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        tab.select("a.rs".into());
        tab.apply_diff(
            ActiveDiff::Worktree {
                path: "a.rs".into(),
            },
            diff("loaded"),
        );
        tab.show_graph();
        assert!(tab.active_diff().is_none());
        assert!(tab.diff().is_none());
        assert_eq!(tab.selected_change().unwrap().path, Path::new("a.rs"));
    }

    #[test]
    fn switching_worktrees_preserves_independent_review_state() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "main.rs"));
        tab.select("main.rs".into());
        tab.set_commit_message("main draft".into());
        tab.set_no_verify(true);
        tab.set_amend(true);
        tab.toggle_viewed();

        assert!(tab.begin_worktree_switch(PathBuf::from("/repo-linked")));
        assert!(!tab.begin_worktree_switch(PathBuf::from("/repo-linked")));
        tab.apply_snapshot(snapshot("/repo-linked", "feature.rs"));
        assert!(tab.selected_path().is_none());
        assert!(tab.commit_message().is_empty());
        assert!(!tab.no_verify());
        assert!(!tab.amend());
        assert_eq!(tab.reviewed_count(), 0);

        tab.set_commit_message("feature draft".into());
        tab.begin_worktree_switch(PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "main.rs"));
        assert_eq!(tab.selected_path(), Some(Path::new("main.rs")));
        assert_eq!(tab.commit_message(), "main draft");
        assert!(tab.no_verify());
        assert!(tab.amend());
        assert_eq!(tab.reviewed_count(), 1);
    }

    #[test]
    fn restores_a_cached_worktree_snapshot_without_reloading() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "main.rs"));
        tab.select("main.rs".into());
        tab.toggle_viewed();

        assert!(tab.begin_worktree_switch(PathBuf::from("/repo-linked")));
        assert!(tab.snapshot.is_none());
        assert!(tab.loading);
        assert!(tab.begin_worktree_switch(PathBuf::from("/repo")));
        assert!(tab.snapshot.is_some());
        assert!(!tab.loading);
        assert_eq!(tab.selected_path(), Some(Path::new("main.rs")));
        assert_eq!(tab.reviewed_count(), 1);
    }

    #[test]
    fn sidebar_groups_collapse_independently_and_survive_worktree_switches() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let groups = [
            SidebarGroup::Local,
            SidebarGroup::Remote,
            SidebarGroup::Stashes,
            SidebarGroup::Tags,
            SidebarGroup::Worktrees,
            SidebarGroup::Submodules,
        ];
        for group in groups {
            assert_eq!(
                tab.is_sidebar_group_collapsed(group),
                group.collapsed_by_default(),
            );
        }
        for group in groups {
            tab.toggle_sidebar_group(group);
            for other in groups {
                let expected = if other == group {
                    !other.collapsed_by_default()
                } else {
                    other.collapsed_by_default()
                };
                assert_eq!(
                    tab.is_sidebar_group_collapsed(other),
                    expected,
                    "sidebar groups must collapse independently",
                );
            }
            tab.toggle_sidebar_group(group);
        }

        tab.toggle_sidebar_group(SidebarGroup::Local);
        tab.toggle_sidebar_group(SidebarGroup::Tags);
        assert!(tab.begin_worktree_switch(PathBuf::from("/repo-linked")));
        tab.apply_snapshot(snapshot("/repo-linked", "feature.rs"));
        assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Local));
        assert!(!tab.is_sidebar_group_collapsed(SidebarGroup::Tags));
        assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Worktrees));
        assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Submodules));

        tab.toggle_sidebar_group(SidebarGroup::Tags);
        assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Local));
        assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Tags));
        assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Worktrees));
    }

    #[test]
    fn file_selection_opens_only_the_matching_authoritative_diff() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        assert_eq!(tab.center_view(), CenterView::Graph);
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        tab.select("a.rs".into());
        assert_eq!(tab.center_view(), CenterView::Diff);
        tab.apply_diff(
            ActiveDiff::Worktree {
                path: "a.rs".into(),
            },
            diff("worktree"),
        );
        assert!(tab.diff().is_some());

        let oid = [7; 20];
        tab.apply_history(
            git_core::CommitHistory {
                head: Some(oid),
                commits: vec![git_core::CommitInfo {
                    oid,
                    parents: Default::default(),
                    author_name: "Ada".into(),
                    author_email: "ada@example.com".into(),
                    authored_at: "2026-11-29T00:00:00Z".into(),
                    subject: "Change a".into(),
                    refs: Vec::new(),
                }],
                truncated: false,
            },
            GraphLayout::default(),
        );
        tab.select_commit(oid);
        assert_eq!(tab.center_view(), CenterView::Graph);
        tab.apply_commit_files(
            oid,
            vec![FileChange {
                path: "a.rs".into(),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            }],
        );
        tab.select_commit_path("a.rs".into());
        assert_eq!(tab.center_view(), CenterView::Diff);
        assert_eq!(tab.diff_commit(), Some(oid));
        assert!(tab.diff().is_none());
        tab.apply_diff(
            ActiveDiff::Commit {
                oid,
                path: "a.rs".into(),
            },
            diff("commit"),
        );
        assert!(tab.diff().is_some());

        tab.select_commit([8; 20]);
        tab.apply_diff(
            ActiveDiff::Commit {
                oid,
                path: "a.rs".into(),
            },
            diff("stale"),
        );
        assert!(tab.diff().is_none());
    }

    fn search_history() -> CommitHistory {
        CommitHistory {
            head: Some([3; 20]),
            commits: vec![
                git_core::CommitInfo {
                    oid: [1; 20],
                    parents: Default::default(),
                    author_name: "Ada".into(),
                    author_email: "ada@example.com".into(),
                    authored_at: "2026-11-29T00:00:00Z".into(),
                    subject: "Review graph layout".into(),
                    refs: Vec::new(),
                },
                git_core::CommitInfo {
                    oid: [2; 20],
                    parents: Default::default(),
                    author_name: "Grace".into(),
                    author_email: "grace@example.com".into(),
                    authored_at: "2026-11-29T00:00:00Z".into(),
                    subject: "Fix graph scrolling".into(),
                    refs: Vec::new(),
                },
                git_core::CommitInfo {
                    oid: [3; 20],
                    parents: Default::default(),
                    author_name: "Linus".into(),
                    author_email: "linus@example.com".into(),
                    authored_at: "2026-11-29T00:00:00Z".into(),
                    subject: "Review file tree".into(),
                    refs: Vec::new(),
                },
            ],
            truncated: false,
        }
    }

    #[test]
    fn commit_search_navigates_matches_and_clears_without_filtering_history() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(search_history(), GraphLayout::default());

        assert_eq!(
            tab.set_commit_search_query("example.com".into()),
            Some([1; 20])
        );
        assert_eq!(tab.commit_search_match_count(), 3);
        assert_eq!(tab.commit_search_match_position(), Some(1));
        assert_eq!(tab.commit_search_match_oid(), Some([1; 20]));

        assert_eq!(tab.step_commit_search(true), Some([2; 20]));
        assert_eq!(tab.commit_search_match_position(), Some(2));
        assert_eq!(tab.step_commit_search(true), Some([3; 20]));
        assert_eq!(tab.step_commit_search(false), Some([2; 20]));
        assert_eq!(tab.step_commit_search(false), Some([1; 20]));
        assert_eq!(tab.step_commit_search(false), Some([3; 20]));

        assert_eq!(tab.set_commit_search_query("grace".into()), Some([2; 20]));
        assert_eq!(tab.commit_search_match_count(), 1);
        assert!(tab.set_commit_search_query("missing".into()).is_none());
        assert_eq!(tab.commit_search_match_position(), None);
        assert_eq!(tab.history().unwrap().commits.len(), 3);

        assert!(tab.set_commit_search_query(String::new()).is_none());
        assert_eq!(tab.commit_search_match_count(), 0);
        assert_eq!(tab.selected_commit(), Some([2; 20]));
    }

    #[test]
    fn commit_search_is_isolated_per_worktree() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(search_history(), GraphLayout::default());
        tab.set_commit_search_query("ada".into());

        assert!(tab.begin_worktree_switch(PathBuf::from("/repo-linked")));
        tab.apply_history(search_history(), GraphLayout::default());
        assert_eq!(tab.commit_search_query(), "");
        assert_eq!(tab.commit_search_match_count(), 0);
        tab.set_commit_search_query("linus".into());

        tab.begin_worktree_switch(PathBuf::from("/repo"));
        assert_eq!(tab.commit_search_query(), "ada");
        assert_eq!(tab.commit_search_match_oid(), Some([1; 20]));
        tab.begin_worktree_switch(PathBuf::from("/repo-linked"));
        assert_eq!(tab.commit_search_query(), "linus");
        assert_eq!(tab.commit_search_match_oid(), Some([3; 20]));
    }

    fn author_filter_history() -> CommitHistory {
        let commits = [
            ([1; 20], "Ada", "ADA@example.com"),
            ([2; 20], "Ada Lovelace", "ada@example.com"),
            ([3; 20], "Ada", "other@example.com"),
            ([4; 20], "Ada", ""),
            ([5; 20], "ada", ""),
        ]
        .into_iter()
        .map(|(oid, name, email)| git_core::CommitInfo {
            oid,
            parents: Default::default(),
            author_name: name.into(),
            author_email: email.into(),
            authored_at: "2026-11-29T00:00:00Z".into(),
            subject: format!("Commit {oid:?}"),
            refs: Vec::new(),
        })
        .collect();
        CommitHistory {
            head: Some([5; 20]),
            commits,
            truncated: false,
        }
    }

    #[test]
    fn author_filter_uses_email_identity_and_preserves_graph_rows() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(author_filter_history(), GraphLayout::default());
        let authors = tab.commit_authors();
        let cached_authors = tab.commit_authors();
        assert!(std::sync::Arc::ptr_eq(&authors, &cached_authors));
        assert_eq!(authors.len(), 3);
        assert_eq!(
            authors
                .iter()
                .map(|author| author.commit_count)
                .sum::<usize>(),
            5
        );
        assert_eq!(
            authors
                .iter()
                .filter(|author| author.email.eq_ignore_ascii_case("ada@example.com"))
                .count(),
            1
        );
        assert_eq!(
            authors
                .iter()
                .filter(|author| author.matches_query("OTHER@EXAMPLE"))
                .count(),
            1
        );

        let ada_email = authors
            .iter()
            .find(|author| author.email.eq_ignore_ascii_case("ada@example.com"))
            .unwrap()
            .identity
            .clone();
        let ada_other = authors
            .iter()
            .find(|author| author.email.eq_ignore_ascii_case("other@example.com"))
            .unwrap()
            .identity
            .clone();
        tab.toggle_commit_author_filter(&ada_email);
        assert!(tab.commit_author_filter_active());
        assert!(tab.commit_matches_author_filter([1; 20]));
        assert!(tab.commit_matches_author_filter([2; 20]));
        assert!(!tab.commit_matches_author_filter([3; 20]));
        assert!(!tab.commit_matches_author_filter([4; 20]));

        tab.toggle_commit_author_filter(&ada_other);
        assert!(tab.commit_matches_author_filter([3; 20]));
        tab.toggle_commit_author_filter(&ada_email);
        assert!(tab.commit_matches_author_filter([3; 20]));
        assert!(!tab.commit_matches_author_filter([1; 20]));
        tab.clear_commit_author_filter();
        assert!(!tab.commit_author_filter_active());
        assert_eq!(tab.history().unwrap().commits.len(), 5);
        assert!(tab.selected_commit().is_none());
    }

    #[test]
    fn author_filter_index_is_built_lazily_before_the_author_list_is_read() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(author_filter_history(), GraphLayout::default());
        tab.toggle_commit_author_filter("email:ada@example.com");
        assert!(tab.commit_matches_author_filter([1; 20]));
        assert!(tab.commit_matches_author_filter([2; 20]));
        assert!(!tab.commit_matches_author_filter([3; 20]));
        assert_eq!(tab.commit_authors().len(), 3);
    }

    #[test]
    fn author_filter_survives_reload_prunes_missing_authors_and_is_worktree_local() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let mut current = snapshot("/repo", "file.txt");
        current.head = Some([5; 20]);
        tab.apply_snapshot(current);
        tab.apply_history(author_filter_history(), GraphLayout::default());
        let ada_other = tab
            .commit_authors()
            .iter()
            .find(|author| author.email == "other@example.com")
            .unwrap()
            .identity
            .clone();
        tab.toggle_commit_author_filter(&ada_other);
        let mut refreshed = snapshot("/repo", "file.txt");
        refreshed.head = Some([5; 20]);
        refreshed.refs_fingerprint = 1;
        tab.apply_snapshot(refreshed);
        assert!(tab.commit_author_filter_active());
        tab.apply_history(author_filter_history(), GraphLayout::default());
        assert!(tab.commit_matches_author_filter([3; 20]));

        tab.begin_worktree_switch(PathBuf::from("/repo-linked"));
        tab.apply_history(search_history(), GraphLayout::default());
        assert!(!tab.commit_author_filter_active());
        tab.begin_worktree_switch(PathBuf::from("/repo"));
        assert!(tab.is_commit_author_selected(&ada_other));

        tab.apply_history(search_history(), GraphLayout::default());
        assert!(!tab.commit_author_filter_active());
        assert!(
            tab.commit_authors()
                .iter()
                .all(|author| { !tab.is_commit_author_selected(&author.identity) })
        );
    }

    #[test]
    fn history_reload_preserves_search_and_drops_a_missing_selected_commit() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(search_history(), GraphLayout::default());
        tab.set_commit_search_query("review".into());
        assert_eq!(tab.step_commit_search(true), Some([3; 20]));

        tab.apply_history(
            CommitHistory {
                head: Some([2; 20]),
                commits: search_history().commits[..2].to_vec(),
                truncated: false,
            },
            GraphLayout::default(),
        );
        assert_eq!(tab.commit_search_query(), "review");
        assert_eq!(tab.commit_search_match_count(), 1);
        assert_eq!(tab.commit_search_match_oid(), Some([1; 20]));
        assert!(tab.selected_commit().is_none());
    }

    #[test]
    fn directory_selection_collects_descendants_and_survives_snapshot_refreshes() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let staged = FileChange {
            path: "src/staged.rs".into(),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        };
        let partial = FileChange {
            path: "src/nested/partial.rs".into(),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: Some(ChangeKind::Modified),
        };
        let unstaged = FileChange {
            path: "src/nested/unstaged.rs".into(),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Added),
        };
        let mut initial = snapshot("/repo", "src/staged.rs");
        initial.changes = vec![staged.clone(), partial.clone(), unstaged.clone()];
        tab.apply_snapshot(initial);

        tab.select("src".into());
        assert_eq!(tab.selected_path(), Some(Path::new("src")));
        assert!(!tab.selected_change_is_staged());
        assert_eq!(tab.selected_changes().len(), 2);
        assert_eq!(
            tab.selected_changes(),
            vec![partial.clone(), unstaged.clone()]
        );

        tab.select_staged("src".into());
        assert!(tab.selected_change_is_staged());
        let selected_staged = tab.selected_changes();
        assert_eq!(selected_staged.len(), 2);
        assert!(selected_staged.contains(&staged));
        assert!(selected_staged.contains(&partial));
        assert!(selected_staged.iter().all(|change| change.staged.is_some()));

        let mut refreshed = snapshot("/repo", "src/staged.rs");
        refreshed.changes = vec![staged, unstaged.clone()];
        tab.apply_snapshot(refreshed);
        assert_eq!(tab.selected_path(), Some(Path::new("src")));
        assert!(tab.selected_change_is_staged());
        assert_eq!(tab.selected_changes().len(), 1);

        let mut unstaged_only = snapshot("/repo", "src/nested/unstaged.rs");
        unstaged_only.changes = vec![unstaged];
        tab.apply_snapshot(unstaged_only);
        assert_eq!(tab.selected_path(), Some(Path::new("src")));
        assert!(!tab.selected_change_is_staged());
        assert_eq!(tab.selected_changes().len(), 1);

        let mut removed = snapshot("/repo", "README.md");
        removed.changes[0].path = "README.md".into();
        tab.apply_snapshot(removed);
        assert!(tab.selected_path().is_none());
        assert!(tab.active_diff().is_none());
    }

    #[test]
    fn commit_and_comparison_directory_selections_follow_remaining_descendants() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let oid = [9; 20];
        let first = FileChange {
            path: "src/first.rs".into(),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        };
        let second = FileChange {
            path: "src/nested/second.rs".into(),
            old_path: None,
            staged: Some(ChangeKind::Added),
            unstaged: None,
        };
        tab.select_commit_single(oid);
        tab.apply_commit_files(oid, vec![first.clone(), second.clone()]);
        tab.select_commit_path("src".into());
        tab.select_commit_path("sr".into());
        assert_eq!(tab.selected_commit_path(), Some(Path::new("src")));
        assert_eq!(
            tab.commit_changes(oid, Path::new("src")),
            vec![first.clone(), second.clone()]
        );

        tab.apply_commit_files(oid, vec![second.clone()]);
        assert_eq!(tab.selected_commit_path(), Some(Path::new("src")));
        assert_eq!(
            tab.commit_changes(oid, Path::new("src")),
            vec![second.clone()]
        );
        tab.apply_commit_files(oid, vec![first.clone()]);
        assert_eq!(tab.selected_commit_path(), Some(Path::new("src")));
        assert_eq!(
            tab.commit_changes(oid, Path::new("src")),
            vec![first.clone()]
        );

        tab.apply_commit_files(oid, Vec::new());
        assert!(tab.selected_commit_path().is_none());
        assert!(tab.active_diff().is_none());

        tab.apply_history(search_history(), GraphLayout::default());
        tab.toggle_commit_selection([1; 20]);
        let pair = tab.toggle_commit_selection([3; 20]).unwrap();
        tab.apply_comparison_files(pair, vec![first.clone(), second.clone()]);
        tab.select_comparison_path("src".into());
        assert_eq!(tab.comparison_selected_path(), Some(Path::new("src")));
        tab.select_comparison_preview_path();
        assert_eq!(tab.comparison_selected_path(), Some(Path::new("src")));
        assert_eq!(
            tab.comparison_changes(pair, Path::new("src")),
            vec![first.clone(), second.clone()]
        );
        tab.apply_comparison_files(pair, vec![second]);
        assert_eq!(tab.comparison_selected_path(), Some(Path::new("src")));
        tab.apply_comparison_files(pair, vec![first.clone()]);
        assert_eq!(tab.comparison_selected_path(), Some(Path::new("src")));
        assert_eq!(tab.comparison_changes(pair, Path::new("src")), vec![first]);

        tab.apply_comparison_files(pair, Vec::new());
        assert!(tab.comparison_selected_path().is_none());
        assert!(tab.active_diff().is_none());
    }

    #[test]
    fn commit_file_loading_is_deduplicated_and_selection_is_reconciled() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let oid = [9; 20];
        tab.select_commit(oid);
        assert!(tab.begin_commit_files_load(oid));
        assert!(!tab.begin_commit_files_load(oid));
        assert!(tab.commit_files_loading(oid));

        let files = vec![
            FileChange {
                path: "first.rs".into(),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            },
            FileChange {
                path: "second.rs".into(),
                old_path: None,
                staged: Some(ChangeKind::Added),
                unstaged: None,
            },
        ];
        tab.apply_commit_files(oid, files.clone());
        assert!(!tab.commit_files_loading(oid));
        assert!(tab.selected_commit_path().is_none());
        assert_eq!(tab.commit_files(oid), Some(files.as_slice()));
        assert!(!tab.begin_commit_files_load(oid));

        tab.select_commit_path("first.rs".into());
        tab.select_commit_path("second.rs".into());
        tab.apply_commit_files(oid, vec![files[0].clone()]);
        assert!(tab.selected_commit_path().is_none());
        assert!(tab.commit_changes(oid, Path::new("second.rs")).is_empty());
    }

    #[test]
    fn file_caches_are_bounded_per_worktree() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        for index in 0..=COMMIT_FILES_CACHE_CAPACITY {
            tab.apply_commit_files([index as u8; 20], Vec::new());
        }
        assert!(tab.commit_files([0; 20]).is_none());
        assert!(
            tab.commit_files([COMMIT_FILES_CACHE_CAPACITY as u8; 20])
                .is_some()
        );

        for index in 0..=COMPARISON_FILES_CACHE_CAPACITY {
            tab.apply_comparison_files(
                CommitPair::new([index as u8; 20], [index as u8 + 1; 20]),
                Vec::new(),
            );
        }
        assert!(
            tab.comparison_files(CommitPair::new([0; 20], [1; 20]))
                .is_none()
        );
        assert!(
            tab.comparison_files(CommitPair::new(
                [COMPARISON_FILES_CACHE_CAPACITY as u8; 20],
                [COMPARISON_FILES_CACHE_CAPACITY as u8 + 1; 20],
            ))
            .is_some()
        );
    }

    #[test]
    fn comparison_selection_is_additive_normalized_and_cleared_by_regular_selection() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(search_history(), GraphLayout::default());

        assert_eq!(tab.toggle_commit_selection([3; 20]), None);
        assert_eq!(tab.selected_commits(), &[[3; 20]]);
        assert_eq!(
            tab.toggle_commit_selection([1; 20]),
            Some(CommitPair::new([1; 20], [3; 20]))
        );
        assert_eq!(tab.selected_commits(), &[[3; 20], [1; 20]]);
        assert_eq!(tab.center_view(), CenterView::Graph);

        tab.select_commit([2; 20]);
        assert_eq!(tab.comparison_pair(), None);
        assert_eq!(tab.selected_commits(), &[[2; 20]]);
    }

    #[test]
    fn ctrl_click_adds_to_an_existing_single_selection() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(search_history(), GraphLayout::default());

        tab.select_commit_single([1; 20]);
        assert!(tab.selected_commits().is_empty());
        assert_eq!(tab.selected_commit(), Some([1; 20]));

        assert_eq!(
            tab.toggle_commit_selection([3; 20]),
            Some(CommitPair::new([1; 20], [3; 20]))
        );
        assert_eq!(tab.selected_commits(), &[[1; 20], [3; 20]]);
        assert_eq!(tab.selected_commit(), Some([3; 20]));

        tab.select_commit_single([1; 20]);
        assert_eq!(tab.toggle_commit_selection([1; 20]), None);
        assert_eq!(tab.selected_commits(), &[[1; 20]]);
        assert_eq!(tab.selected_commit(), Some([1; 20]));
    }

    #[test]
    fn comparison_selection_toggles_and_swap_preserves_the_selected_file() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(search_history(), GraphLayout::default());
        tab.toggle_commit_selection([1; 20]);
        assert_eq!(tab.toggle_commit_selection([1; 20]), None);
        assert!(tab.selected_commits().is_empty());

        tab.toggle_commit_selection([3; 20]);
        let pair = tab.toggle_commit_selection([1; 20]).unwrap();
        let files = vec![FileChange {
            path: "src/a.rs".into(),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }];
        tab.apply_comparison_files(pair, files);
        tab.select_comparison_path("src/a.rs".into());
        tab.swap_comparison();

        assert_eq!(tab.comparison_pair(), Some(pair.reversed()));
        assert_eq!(tab.comparison_selected_path(), Some(Path::new("src/a.rs")));
        assert!(tab.comparison_diff().is_none());
    }

    #[test]
    fn comparison_files_are_cached_and_stale_diff_generations_are_rejected() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(search_history(), GraphLayout::default());
        tab.toggle_commit_selection([1; 20]);
        let pair = tab.toggle_commit_selection([3; 20]).unwrap();
        assert!(tab.begin_comparison_files_load(pair));
        assert!(!tab.begin_comparison_files_load(pair));
        assert!(tab.comparison_files_loading(pair));
        tab.apply_comparison_files(
            pair,
            vec![
                FileChange {
                    path: "first.rs".into(),
                    old_path: None,
                    staged: Some(ChangeKind::Modified),
                    unstaged: None,
                },
                FileChange {
                    path: "second.rs".into(),
                    old_path: None,
                    staged: Some(ChangeKind::Added),
                    unstaged: None,
                },
            ],
        );
        assert!(!tab.begin_comparison_files_load(pair));
        assert!(tab.comparison_selected_path().is_none());
        assert_eq!(tab.center_view(), CenterView::Graph);
        tab.select_comparison_path("first.rs".into());

        let first = tab
            .begin_comparison_diff_load(pair, Path::new("first.rs"))
            .expect("first diff request");
        assert!(tab.accepts_comparison_diff_result(pair, Path::new("first.rs"), first));
        assert!(
            tab.begin_comparison_diff_load(pair, Path::new("first.rs"))
                .is_none()
        );
        tab.select_comparison_path("second.rs".into());
        tab.select_comparison_path("missing.rs".into());
        assert_eq!(tab.comparison_selected_path(), Some(Path::new("second.rs")));
        let second = tab
            .begin_comparison_diff_load(pair, Path::new("second.rs"))
            .expect("second diff request");
        assert!(!tab.accepts_comparison_diff_result(pair, Path::new("first.rs"), first));
        assert!(tab.accepts_comparison_diff_result(pair, Path::new("second.rs"), second));
        tab.apply_comparison_diff(pair, Arc::new(diff_at(Path::new("second.rs"), "second")));
        tab.finish_comparison_diff_load(pair.into(), Path::new("second.rs"), second);
        assert!(tab.comparison_diff().is_some());
        tab.swap_comparison();
        assert!(tab.comparison_diff().is_none());
        assert!(!tab.accepts_comparison_diff_result(
            pair.reversed(),
            Path::new("second.rs"),
            second
        ));
    }

    #[test]
    fn comparison_diff_requires_the_active_comparison_and_never_uses_another_diff() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(search_history(), GraphLayout::default());
        tab.toggle_commit_selection([1; 20]);
        let pair = tab.toggle_commit_selection([3; 20]).unwrap();
        tab.apply_comparison_files(
            pair,
            vec![FileChange {
                path: "a.rs".into(),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            }],
        );
        assert!(tab.comparison_selected_path().is_none());
        assert_eq!(tab.center_view(), CenterView::Graph);
        tab.select_comparison_path("a.rs".into());
        tab.apply_comparison_diff(pair, Arc::new(diff("comparison")));
        assert!(tab.comparison_diff().is_some());

        tab.select("a.rs".into());
        tab.apply_diff(
            ActiveDiff::Worktree {
                path: "a.rs".into(),
            },
            diff("worktree"),
        );
        assert!(tab.comparison_diff().is_none());
        assert_eq!(
            tab.diff().unwrap().fingerprint,
            diff("worktree").fingerprint
        );
    }

    #[test]
    fn history_reload_drops_comparisons_with_missing_endpoints() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(search_history(), GraphLayout::default());
        tab.toggle_commit_selection([1; 20]);
        let pair = tab.toggle_commit_selection([3; 20]).unwrap();
        tab.apply_comparison_files(pair, Vec::new());

        tab.apply_history(
            CommitHistory {
                head: Some([2; 20]),
                commits: search_history().commits[..2].to_vec(),
                truncated: false,
            },
            GraphLayout::default(),
        );
        assert_eq!(tab.comparison_pair(), None);
        assert_eq!(tab.comparison_selected_path(), None);
    }

    #[test]
    fn history_reload_normalizes_comparison_direction_and_invalidates_its_diff() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_history(search_history(), GraphLayout::default());
        tab.toggle_commit_selection([1; 20]);
        let pair = tab.toggle_commit_selection([3; 20]).unwrap();
        tab.apply_comparison_files(
            pair,
            vec![FileChange {
                path: "src/a.rs".into(),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            }],
        );
        tab.select_comparison_path("src/a.rs".into());
        tab.apply_comparison_diff(pair, Arc::new(diff_at(Path::new("src/a.rs"), "original")));
        assert!(tab.comparison_diff().is_some());

        let mut reordered = search_history();
        reordered.commits.reverse();
        tab.apply_history(reordered, GraphLayout::default());

        assert_eq!(tab.comparison_pair(), Some(pair.reversed()));
        assert_eq!(tab.comparison_selected_path(), Some(Path::new("src/a.rs")));
        assert!(tab.comparison_diff().is_none());
    }

    #[test]
    fn snapshot_cache_evicts_the_least_recently_used_worktree() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "main.rs"));
        for index in 1..=9 {
            let path = format!("/worktree-{index}");
            assert!(tab.begin_worktree_switch(PathBuf::from(&path)));
            tab.apply_snapshot(snapshot(&path, "feature.rs"));
        }
        assert!(
            !tab.snapshot_cache
                .iter()
                .any(|(path, _)| path == Path::new("/repo"))
        );
        assert!(tab.owns_worktree(Path::new("/worktree-1")));
        assert!(tab.owns_worktree(Path::new("/worktree-9")));
        assert!(tab.owns_worktree(Path::new("/worktree-8")));
        assert!(tab.begin_worktree_switch(PathBuf::from("/worktree-10")));
        assert!(!tab.owns_worktree(Path::new("/worktree-1")));
        assert!(tab.owns_worktree(Path::new("/worktree-8")));
        assert!(tab.begin_worktree_switch(PathBuf::from("/repo")));
        assert!(tab.snapshot.is_none());
        assert!(tab.loading);
    }

    #[test]
    fn snapshot_refresh_does_not_clear_an_active_operation() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let operation = tab.begin_operation();
        tab.busy = Some("Staging…".into());
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        assert_eq!(tab.busy.as_deref(), Some("Staging…"));
        assert!(tab.accepts_operation(operation));
        assert!(tab.finish_operation(operation));
        assert!(tab.busy.is_none());
    }

    #[test]
    fn snapshot_refresh_prunes_removed_selection_and_viewed_files() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        tab.select("a.rs".into());
        tab.toggle_viewed();

        let mut refreshed = snapshot("/repo", "b.rs");
        refreshed.changes.push(FileChange {
            path: "c.rs".into(),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Untracked),
        });
        tab.apply_snapshot(refreshed);
        assert!(tab.selected_path().is_none());
        assert_eq!(tab.reviewed_count(), 0);
        assert!(!tab.is_viewed(Path::new("a.rs")));

        tab.apply_snapshot(RepoSnapshot {
            changes: Vec::new(),
            ..snapshot("/repo", "unused.rs")
        });
        assert!(tab.selected_path().is_none());
        assert!(tab.selected_change().is_none());
    }

    #[test]
    fn commit_requires_staged_changes_a_message_and_no_active_operation() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let mut unstaged = snapshot("/repo", "a.rs");
        unstaged.changes[0].staged = None;
        tab.apply_snapshot(unstaged);
        tab.set_commit_message("message".into());
        assert!(!tab.can_commit());

        tab.apply_snapshot(snapshot("/repo", "a.rs"));
        tab.snapshot.as_mut().unwrap().changes[0].staged = Some(ChangeKind::Modified);
        tab.set_commit_message(String::new());
        assert!(!tab.can_commit());
        tab.set_commit_message("  \n".into());
        assert!(!tab.can_commit());
        tab.set_commit_message("message".into());
        assert!(tab.can_commit());
        tab.begin_operation();
        tab.busy = Some("Committing…".into());
        assert!(!tab.can_commit());
    }

    #[test]
    fn amend_allows_message_only_commits_and_requires_head() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let mut unborn = snapshot("/repo", "a.rs");
        unborn.changes.clear();
        tab.apply_snapshot(unborn);
        tab.set_commit_message("message".into());
        assert!(!tab.can_amend());
        assert!(!tab.set_amend(true));
        assert!(!tab.can_commit());

        let mut with_head = snapshot("/repo", "a.rs");
        with_head.head = Some([1; 20]);
        with_head.changes.clear();
        tab.apply_snapshot(with_head);
        assert!(tab.can_amend());
        assert!(!tab.set_amend(true));
        assert!(tab.can_commit());
    }

    #[test]
    fn amend_message_load_preserves_drafts_and_rejects_stale_results() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let mut with_head = snapshot("/repo", "a.rs");
        with_head.head = Some([1; 20]);
        tab.apply_snapshot(with_head);

        assert!(tab.set_amend(true));
        let generation = tab.begin_amend_message_load().unwrap();
        assert!(tab.apply_amend_message(generation, "HEAD message".into()));
        assert_eq!(tab.commit_message(), "HEAD message");

        tab.set_commit_message("user draft".into());
        assert!(!tab.set_amend(true));
        assert!(tab.begin_amend_message_load().is_none());
        assert_eq!(tab.commit_message(), "user draft");

        tab.set_commit_message(String::new());
        assert!(tab.set_amend(true));
        let stale = tab.begin_amend_message_load().unwrap();
        tab.set_amend(false);
        assert!(!tab.apply_amend_message(stale, "stale HEAD".into()));
        assert!(tab.commit_message().is_empty());

        assert!(tab.set_amend(true));
        let current = tab.begin_amend_message_load().unwrap();
        tab.set_commit_message("typed while loading".into());
        assert!(!tab.apply_amend_message(current, "HEAD message".into()));
        assert_eq!(tab.commit_message(), "typed while loading");
    }

    #[test]
    fn amend_message_load_can_finish_while_the_operation_is_busy() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let mut with_head = snapshot("/repo", "a.rs");
        with_head.head = Some([1; 20]);
        tab.apply_snapshot(with_head);

        tab.set_amend(true);
        let generation = tab.begin_amend_message_load().unwrap();
        tab.busy = Some("Loading HEAD commit message…".into());

        assert!(tab.apply_amend_message(generation, "HEAD message".into()));
        assert!(tab.finish_operation(generation));
        assert_eq!(tab.commit_message(), "HEAD message");
        assert!(tab.busy.is_none());
    }

    #[test]
    fn clearing_the_commit_draft_also_leaves_amend_mode() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let mut with_head = snapshot("/repo", "a.rs");
        with_head.head = Some([1; 20]);
        tab.apply_snapshot(with_head);
        tab.set_amend(true);
        tab.set_commit_message("message".into());

        tab.clear_commit_draft();

        assert!(tab.commit_message().is_empty());
        assert!(!tab.amend());
    }

    #[test]
    fn repository_identity_uses_common_dir() {
        let mut tab = RepoTab::new(1, PathBuf::from("/repo-linked"));
        tab.apply_snapshot(snapshot("/repo-linked", "a.rs"));
        assert!(tab.owns_repository(Path::new("/repo/.git")));
        assert!(tab.owns_worktree(Path::new("/repo-linked")));
        assert!(!tab.owns_repository(Path::new("/other/.git")));
    }

    #[test]
    fn commit_by_oid_and_index_lookup_matches_history_and_resets_on_reload() {
        let make_commit = |oid: [u8; 20], subject: &str, author: &str| CommitInfo {
            oid,
            parents: Default::default(),
            author_name: author.into(),
            author_email: format!("{author}@example.com").into(),
            authored_at: "2026-11-29T00:00:00Z".into(),
            subject: subject.into(),
            refs: Vec::new(),
        };
        let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
        let oid_a = [0x11; 20];
        let oid_b = [0x22; 20];
        let oid_c = [0x33; 20];

        tab.apply_history(
            CommitHistory {
                head: Some(oid_a),
                commits: vec![
                    make_commit(oid_a, "first", "Alice"),
                    make_commit(oid_b, "second", "Bob"),
                ],
                truncated: false,
            },
            GraphLayout::default(),
        );
        assert_eq!(tab.commit_index_by_oid(oid_a), Some(0));
        assert_eq!(tab.commit_index_by_oid(oid_b), Some(1));
        assert_eq!(tab.commit_index_by_oid(oid_c), None);
        assert_eq!(
            tab.commit_by_oid(oid_b)
                .map(|commit| commit.subject.as_str()),
            Some("second")
        );

        tab.apply_history(
            CommitHistory {
                head: Some(oid_c),
                commits: vec![
                    make_commit(oid_c, "third", "Carol"),
                    make_commit(oid_a, "first", "Alice"),
                ],
                truncated: false,
            },
            GraphLayout::default(),
        );
        assert_eq!(tab.commit_index_by_oid(oid_c), Some(0));
        assert_eq!(tab.commit_index_by_oid(oid_a), Some(1));
        assert_eq!(tab.commit_index_by_oid(oid_b), None);
        assert_eq!(
            tab.commit_by_oid(oid_c)
                .map(|commit| commit.subject.as_str()),
            Some("third")
        );
    }
}
