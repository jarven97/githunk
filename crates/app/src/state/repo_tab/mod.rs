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
pub(crate) struct SidebarFolderId {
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
pub(crate) enum CenterView {
    #[default]
    Graph,
    Diff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Comparison {
    Commits(CommitPair),
    Worktree { oid: [u8; 20] },
}

impl From<CommitPair> for Comparison {
    fn from(pair: CommitPair) -> Self {
        Self::Commits(pair)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ActiveDiff {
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
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::Worktree { path } | Self::Commit { path, .. } | Self::Comparison { path, .. } => {
                path
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SidebarGroup {
    Local,
    Remote,
    Stashes,
    Tags,
    Worktrees,
    Submodules,
}

impl SidebarGroup {
    pub(crate) const ALL: [Self; 6] = [
        Self::Local,
        Self::Remote,
        Self::Stashes,
        Self::Tags,
        Self::Worktrees,
        Self::Submodules,
    ];

    pub(crate) const fn collapsed_by_default(self) -> bool {
        !matches!(self, Self::Local)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RepoTab {
    pub(crate) id: u64,
    pub(crate) path: PathBuf,
    pub(crate) active_worktree: PathBuf,
    pub(crate) parent_stack: Vec<PathBuf>,
    pub(crate) common_dir: Option<PathBuf>,
    pub(crate) snapshot: Option<RepoSnapshot>,
    snapshot_cache: LruCache<PathBuf, RepoSnapshot>,
    pub(crate) loading: bool,
    /// True between the refs-only snapshot and the working-tree scan. The
    /// sidebar shows placeholder rows for the change list while it is set, so
    /// the graph can be used before status has finished walking the checkout.
    working_tree_loading: bool,
    pub(crate) busy: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) notice: Option<String>,
    pub(crate) generation: u64,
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
pub(crate) struct CommitAuthor {
    pub(crate) identity: String,
    pub(crate) name: String,
    pub(crate) email: String,
    pub(crate) commit_count: usize,
    name_search: String,
    email_search: String,
}

impl CommitAuthor {
    pub(crate) fn matches_query(&self, query: &str) -> bool {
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

pub(crate) fn compute_commit_authors(history: &CommitHistory) -> Vec<CommitAuthor> {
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
    pub(crate) fn new(id: u64, path: PathBuf) -> Self {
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

    pub(crate) fn is_sidebar_collapsed(&self) -> bool {
        self.sidebar_collapsed
    }

    pub(crate) fn set_sidebar_collapsed(&mut self, collapsed: bool) {
        self.sidebar_collapsed = collapsed;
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
        self.review_mut().clear_active_diff();
    }

    fn set_active_diff(&mut self, target: ActiveDiff) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.center_view = CenterView::Diff;
        review.active_diff = Some(target);
        review.clear_diff_contents();
    }

    pub(crate) fn history(&self) -> Option<&Arc<CommitHistory>> {
        self.review().history.as_ref()
    }

    pub(crate) fn history_visibility(&self) -> &HistoryVisibility {
        &self.review().history_visibility
    }

    /// The single branch the graph is narrowed to, when exactly one solo
    /// target is active and nothing is hidden.
    #[cfg(test)]
    pub(crate) fn solo(&self) -> Option<&str> {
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

    pub(crate) fn toggle_solo(&mut self, target: VisibilityTarget) -> bool {
        let changed = self.review_mut().history_visibility.toggle_solo(target);
        if changed {
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub(crate) fn add_solo_targets(&mut self, targets: Vec<VisibilityTarget>) -> bool {
        let changed = self
            .review_mut()
            .history_visibility
            .add_solo_targets(targets);
        if changed {
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub(crate) fn toggle_hide(&mut self, target: VisibilityTarget) -> bool {
        let changed = self.review_mut().history_visibility.toggle_hide(target);
        if changed {
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub(crate) fn clear_history_visibility(&mut self) -> bool {
        let changed = self.review_mut().history_visibility.clear();
        if changed {
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub(crate) fn rename_remote_visibility(&mut self, old: &str, new: &str) {
        if self.review_mut().history_visibility.rename_remote(old, new) {
            self.retire_history_load_for_visibility();
        }
    }

    pub(crate) fn commit_index_by_oid(&self, oid: [u8; 20]) -> Option<usize> {
        self.review().commit_index(oid)
    }

    pub(crate) fn commit_by_oid(&self, oid: [u8; 20]) -> Option<&CommitInfo> {
        let index = self.commit_index_by_oid(oid)?;
        self.review().history.as_ref()?.commits.get(index)
    }

    pub(crate) fn graph_layout(&self) -> Option<&Arc<GraphLayout>> {
        self.review().graph_layout.as_ref()
    }

    pub(crate) fn selected_commit(&self) -> Option<[u8; 20]> {
        let review = self.review();
        review
            .selected_commits
            .last()
            .copied()
            .or(review.active_commit)
    }

    pub(crate) fn selected_commits(&self) -> &[[u8; 20]] {
        &self.review().selected_commits
    }

    pub(crate) fn select_commit(&mut self, oid: [u8; 20]) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.selected_commits = vec![oid];
        review.active_commit = Some(oid);
        review.selected_commit_path = None;
        review.clear_comparison();
        review.clear_active_diff();
    }

    pub(crate) fn select_commit_single(&mut self, oid: [u8; 20]) {
        self.select_commit(oid);
        self.review_mut().selected_commits.clear();
    }

    pub(crate) fn clear_commit_selection(&mut self) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.selected_commits.clear();
        review.active_commit = None;
        review.selected_commit_path = None;
        review.clear_comparison();
        review.clear_active_diff();
    }

    pub(crate) fn toggle_commit_selection(&mut self, oid: [u8; 20]) -> Option<CommitPair> {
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

    pub(crate) fn comparison_pair(&self) -> Option<CommitPair> {
        self.review().comparison_pair
    }

    pub(crate) fn comparison_target(&self) -> Option<Comparison> {
        let review = self.review();
        review.comparison_pair.map(Comparison::Commits).or_else(|| {
            review
                .comparison_worktree_oid
                .map(|oid| Comparison::Worktree { oid })
        })
    }

    pub(crate) fn compare_commit_with_worktree(&mut self, oid: [u8; 20]) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.comparison_pair = None;
        review.comparison_worktree_oid = Some(oid);
        review.comparison_selected_path = None;
        review.clear_active_diff();
    }

    pub(crate) fn swap_comparison(&mut self) {
        self.diff_generation += 1;
        let review = self.review_mut();
        if let Some(pair) = review.comparison_pair {
            review.comparison_pair = Some(pair.reversed());
            review.clear_active_diff();
        }
    }

    pub(crate) fn comparison_files(&self, target: impl Into<Comparison>) -> Option<&[FileChange]> {
        self.reviews
            .get(&self.active_worktree)?
            .comparison_files
            .peek(&target.into())
            .map(Vec::as_slice)
    }

    pub(crate) fn comparison_files_loading(&self, target: impl Into<Comparison>) -> bool {
        self.review()
            .comparison_files_loading
            .contains(&target.into())
    }

    pub(crate) fn begin_comparison_files_load(&mut self, target: impl Into<Comparison>) -> bool {
        let target = target.into();
        let review = self.review_mut();
        if review.comparison_files.contains(&target)
            || review.comparison_files_loading.contains(&target)
        {
            return false;
        }
        review.comparison_files_loading.insert(target)
    }

    pub(crate) fn finish_comparison_files_load(&mut self, worktree: &Path, target: Comparison) {
        if let Some(review) = self.reviews.get_mut(worktree) {
            review.comparison_files_loading.remove(&target);
        }
    }

    pub(crate) fn apply_comparison_files(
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

    pub(crate) fn select_comparison_preview_path(&mut self) {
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

    pub(crate) fn comparison_changes(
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

    pub(crate) fn comparison_selected_path(&self) -> Option<&Path> {
        self.review().comparison_selected_path.as_deref()
    }

    pub(crate) fn select_comparison_path(&mut self, path: PathBuf) {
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

    pub(crate) fn comparison_diff(&self) -> Option<&FileDiff> {
        let review = self.review();
        (review.diff_target.is_some() && review.diff_target == self.comparison_diff_target())
            .then_some(review.diff.as_ref())
            .flatten()
    }

    pub(crate) fn clear_comparison_diff(&mut self) {
        if matches!(
            self.review().active_diff,
            Some(ActiveDiff::Comparison { .. })
        ) || self.comparison_diff_target().is_some()
        {
            self.clear_diff();
        }
    }

    pub(crate) fn begin_comparison_diff_load(
        &mut self,
        target: impl Into<Comparison>,
        path: &Path,
    ) -> Option<u64> {
        self.begin_diff_load(ActiveDiff::Comparison {
            comparison: target.into(),
            path: path.to_path_buf(),
        })
    }

    pub(crate) fn finish_comparison_diff_load(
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

    pub(crate) fn accepts_comparison_diff_result(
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

    pub(crate) fn apply_comparison_diff(
        &mut self,
        target: impl Into<Comparison>,
        diff: Arc<FileDiff>,
    ) {
        self.apply_diff(
            ActiveDiff::Comparison {
                comparison: target.into(),
                path: diff.path.clone(),
            },
            (*diff).clone(),
        );
    }

    pub(crate) fn commit_search_query(&self) -> &str {
        &self.review().commit_search_query
    }

    pub(crate) fn sidebar_search_query(&self) -> &str {
        &self.review().sidebar_search_query
    }

    pub(crate) fn set_sidebar_search_query(&mut self, query: String) {
        self.review_mut().sidebar_search_query = query;
    }

    pub(crate) fn commit_search_match_count(&self) -> usize {
        self.review().commit_search_matches.len()
    }

    pub(crate) fn commit_search_match_position(&self) -> Option<usize> {
        (self.commit_search_match_count() > 0)
            .then_some(self.review().commit_search_match_index + 1)
    }

    pub(crate) fn commit_search_match_oid(&self) -> Option<[u8; 20]> {
        self.review().active_commit_search_oid()
    }

    pub(crate) fn set_commit_search_query(&mut self, query: String) -> Option<[u8; 20]> {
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

    pub(crate) fn step_commit_search(&mut self, forward: bool) -> Option<[u8; 20]> {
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

    pub(crate) fn commit_author_filter_active(&self) -> bool {
        !self.review().commit_author_filter.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn is_commit_author_selected(&self, identity: &str) -> bool {
        self.review().commit_author_filter.contains(identity)
    }

    #[cfg(test)]
    pub(crate) fn commit_matches_author_filter(&self, oid: [u8; 20]) -> bool {
        self.review().commit_author_matches.contains(&oid)
    }

    pub(crate) fn commit_author_match_oids(&self) -> Arc<HashSet<[u8; 20]>> {
        self.review().commit_author_matches.clone()
    }

    pub(crate) fn commit_authors(&self) -> Arc<Vec<CommitAuthor>> {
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

    pub(crate) fn selected_commit_author_identities(&self) -> Vec<String> {
        self.review().commit_author_filter.iter().cloned().collect()
    }

    pub(crate) fn set_commit_author_filter(&mut self, identities: &[String]) {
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
    pub(crate) fn toggle_commit_author_filter(&mut self, identity: &str) {
        let review = self.review_mut();
        let index = review.commit_author_index();
        if !review.commit_author_filter.remove(identity) && index.contains_key(identity) {
            review.commit_author_filter.insert(identity.to_owned());
        }
        review.refresh_commit_author_filter();
    }

    #[cfg(test)]
    pub(crate) fn clear_commit_author_filter(&mut self) {
        let review = self.review_mut();
        review.commit_author_filter.clear();
        review.commit_author_matches = Arc::default();
    }

    pub(crate) fn commit_changes(&self, oid: [u8; 20], path: &Path) -> Vec<FileChange> {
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

    pub(crate) fn commit_files(&self, oid: [u8; 20]) -> Option<&[FileChange]> {
        self.reviews
            .get(&self.active_worktree)?
            .commit_files
            .peek(&oid)
            .map(Vec::as_slice)
    }

    pub(crate) fn commit_files_loading(&self, oid: [u8; 20]) -> bool {
        self.review().commit_files_loading.contains(&oid)
    }

    pub(crate) fn begin_commit_files_load(&mut self, oid: [u8; 20]) -> bool {
        let review = self.review_mut();
        if review.commit_files.contains(&oid) || review.commit_files_loading.contains(&oid) {
            return false;
        }
        review.commit_files_loading.insert(oid)
    }

    pub(crate) fn clear_commit_files_loading(&mut self) {
        self.review_mut().commit_files_loading.clear();
        self.review_mut().comparison_files_loading.clear();
        self.review_mut().diff_request = None;
    }

    pub(crate) fn finish_commit_files_load(&mut self, oid: [u8; 20]) {
        self.review_mut().commit_files_loading.remove(&oid);
    }

    pub(crate) fn apply_commit_files(&mut self, oid: [u8; 20], files: Vec<FileChange>) {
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

    pub(crate) fn selected_commit_path(&self) -> Option<&Path> {
        self.review().selected_commit_path.as_deref()
    }

    pub(crate) fn select_commit_path(&mut self, path: PathBuf) {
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

    pub(crate) fn diff_commit(&self) -> Option<[u8; 20]> {
        match self.active_diff() {
            Some(ActiveDiff::Commit { oid, .. }) => Some(*oid),
            _ => None,
        }
    }

    pub(crate) fn begin_diff_load(&mut self, target: ActiveDiff) -> Option<u64> {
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

    pub(crate) fn finish_diff_load(&mut self, target: &ActiveDiff, generation: u64) {
        let review = self.review_mut();
        if review
            .diff_request
            .as_ref()
            .is_some_and(|request| request == &(target.clone(), generation))
        {
            review.diff_request = None;
        }
    }

    pub(crate) fn begin_operation(&mut self) -> u64 {
        self.operation_generation += 1;
        self.operation_generation
    }

    pub(crate) fn accepts_operation(&self, generation: u64) -> bool {
        self.operation_generation == generation
    }

    pub(crate) fn finish_operation(&mut self, generation: u64) -> bool {
        if !self.accepts_operation(generation) {
            return false;
        }
        self.operation_generation += 1;
        self.busy = None;
        true
    }

    pub(crate) fn accepts_diff_result(&self, target: ActiveDiff, generation: u64) -> bool {
        self.diff_generation == generation
            && self
                .review()
                .diff_request
                .as_ref()
                .is_some_and(|request| request == &(target.clone(), generation))
            && self.accepts_diff_target(&target)
    }

    pub(crate) fn accepts_diff(&self, target: &ActiveDiff) -> bool {
        self.active_diff() == Some(target)
    }

    pub(crate) fn history_needs_load(&self) -> bool {
        let review = self.review();
        let snapshot = self.snapshot.as_ref();
        !review.history_loading
            && (!review.history_loaded
                || review.history_head != snapshot.and_then(|snapshot| snapshot.head)
                || review.history_refs != snapshot.map(|snapshot| snapshot.refs_fingerprint)
                || review.loaded_history_visibility.as_ref() != Some(&review.history_visibility))
    }

    pub(crate) fn history_loading(&self) -> bool {
        self.review().history_loading
    }

    pub(crate) fn begin_history_load(&mut self) -> Option<u64> {
        if self.snapshot.is_none() || !self.history_needs_load() {
            return None;
        }
        let review = self.review_mut();
        review.history_loading = true;
        review.history_generation += 1;
        Some(review.history_generation)
    }

    pub(crate) fn accepts_history_result(&self, generation: u64) -> bool {
        self.review().history_loading && self.review().history_generation == generation
    }

    pub(crate) fn finish_history_load(&mut self) {
        let review = self.review_mut();
        review.history_loading = false;
        review.history_generation += 1;
    }

    /// Apply a complete history result and end the load session.
    #[cfg(test)]
    pub(crate) fn apply_history(&mut self, history: CommitHistory, graph_layout: GraphLayout) {
        self.apply_history_inner(history, graph_layout, None);
        let review = self.review_mut();
        review.history_loading = false;
        review.history_generation += 1;
    }

    pub(crate) fn apply_history_with_authors(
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
    pub(crate) fn apply_history_page(&mut self, history: CommitHistory, graph_layout: GraphLayout) {
        self.apply_history_inner(history, graph_layout, None);
    }

    pub(crate) fn apply_history_page_with_authors(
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
    pub(crate) fn sync_graph_layout_wip_reservation(&mut self) {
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

    pub(crate) fn selected_change(&self) -> Option<&FileChange> {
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

    pub(crate) fn selected_changes(&self) -> Vec<FileChange> {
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

    pub(crate) fn selected_change_is_staged(&self) -> bool {
        self.review().selected_change_staged
    }

    pub(crate) fn diff(&self) -> Option<&FileDiff> {
        let review = self.review();
        (self.center_view() == CenterView::Diff && review.diff_target == review.active_diff)
            .then_some(review.diff.as_ref())
            .flatten()
    }

    pub(crate) fn commit_message(&self) -> &str {
        &self.review().commit_message
    }

    pub(crate) fn set_commit_message(&mut self, message: String) {
        self.review_mut().commit_message = message;
    }

    pub(crate) fn no_verify(&self) -> bool {
        self.review().no_verify
    }

    pub(crate) fn set_no_verify(&mut self, no_verify: bool) {
        self.review_mut().no_verify = no_verify;
    }

    pub(crate) fn amend(&self) -> bool {
        self.review().amend
    }

    pub(crate) fn can_amend(&self) -> bool {
        self.busy.is_none()
            && self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.head.is_some())
    }

    pub(crate) fn set_amend(&mut self, amend: bool) -> bool {
        self.operation_generation += 1;
        self.review_mut().amend = amend;
        amend && self.commit_message().trim().is_empty() && self.can_amend()
    }

    pub(crate) fn begin_amend_message_load(&mut self) -> Option<u64> {
        if !self.amend() || !self.can_amend() || !self.commit_message().trim().is_empty() {
            return None;
        }
        Some(self.begin_operation())
    }

    pub(crate) fn apply_amend_message(&mut self, generation: u64, message: String) -> bool {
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

    pub(crate) fn clear_commit_draft(&mut self) {
        self.operation_generation += 1;
        let review = self.review_mut();
        review.commit_message.clear();
        review.amend = false;
    }

    pub(crate) fn select(&mut self, path: PathBuf) {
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

    pub(crate) fn select_staged(&mut self, path: PathBuf) {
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

    pub(crate) fn navigation_root(&self) -> PathBuf {
        self.parent_stack
            .first()
            .cloned()
            .unwrap_or_else(|| self.active_worktree.clone())
    }

    pub(crate) fn owns_worktree(&self, path: &Path) -> bool {
        self.path == path
            || self.active_worktree == path
            || self.snapshot_cache.iter().any(|(cached, _)| cached == path)
            || self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.context.work_dir == path)
    }

    pub(crate) fn owns_repository(&self, common_dir: &Path) -> bool {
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
    pub(crate) fn apply_fast_snapshot(&mut self, snapshot: RepoSnapshot) {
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
    pub(crate) fn is_working_tree_loading(&self) -> bool {
        self.working_tree_loading
    }

    pub(crate) fn finish_working_tree_load(&mut self) {
        self.working_tree_loading = false;
        self.sidebar_revision += 1;
    }

    pub(crate) fn apply_snapshot(&mut self, mut snapshot: RepoSnapshot) {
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

    pub(crate) fn apply_diff(&mut self, target: ActiveDiff, diff: FileDiff) {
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

    pub(crate) fn clear_diff(&mut self) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.diff = None;
        review.diff_target = None;
        review.diff_request = None;
    }

    pub(crate) fn toggle_viewed(&mut self) {
        let Some(path) = self.selected_path().map(ToOwned::to_owned) else {
            return;
        };
        let review = self.review_mut();
        if !review.viewed.remove(&path) {
            review.viewed.insert(path);
        }
    }

    pub(crate) fn is_viewed(&self, path: &Path) -> bool {
        self.review().viewed.contains(path)
    }

    pub(crate) fn reviewed_count(&self) -> usize {
        self.review().viewed.len()
    }

    pub(crate) fn has_staged_changes(&self) -> bool {
        self.changes().iter().any(FileChange::is_staged)
    }

    pub(crate) fn can_commit(&self) -> bool {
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
mod tests;
