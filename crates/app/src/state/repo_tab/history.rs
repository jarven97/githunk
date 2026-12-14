use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use githunk_git_core::{CommitHistory, CommitInfo, HistoryVisibility, VisibilityTarget};
use githunk_review_model::GraphLayout;

use crate::workspaces::HistoryScopeMode;

use super::*;

pub(crate) fn compute_current_branch_commits(history: &CommitHistory) -> HashSet<[u8; 20]> {
    let Some(head) = history.head else {
        return HashSet::new();
    };
    let index: HashMap<[u8; 20], usize> = history
        .commits
        .iter()
        .enumerate()
        .map(|(idx, commit)| (commit.oid, idx))
        .collect();
    let mut reachable = HashSet::new();
    let mut stack = vec![head];
    while let Some(oid) = stack.pop() {
        if !reachable.insert(oid) {
            continue;
        }
        if let Some(&idx) = index.get(&oid) {
            for &parent in &history.commits[idx].parents {
                if !reachable.contains(&parent) {
                    stack.push(parent);
                }
            }
        }
    }
    reachable
}

impl RepoTab {
    pub(crate) fn history(&self) -> Option<&Arc<CommitHistory>> {
        self.review().history.as_ref()
    }

    pub(crate) fn history_visibility(&self) -> &HistoryVisibility {
        &self.review().history_visibility
    }

    pub(crate) fn history_scope_mode(&self) -> HistoryScopeMode {
        self.review().history_scope_mode
    }

    pub(crate) fn set_history_scope_mode(
        &mut self,
        mode: HistoryScopeMode,
        clear_visibility: bool,
    ) -> bool {
        let current_mode = self.review().history_scope_mode;
        let vis_empty = self.review().history_visibility.is_empty();
        if current_mode == mode && (!clear_visibility || vis_empty) {
            return false;
        }
        if mode != HistoryScopeMode::AllBranches && vis_empty {
            self.ensure_base_commit_colors_captured();
        }
        let review = self.review_mut();
        review.history_scope_mode = mode;
        if clear_visibility {
            review.history_visibility.clear();
        }
        if review.history_scope_mode == HistoryScopeMode::AllBranches
            && review.history_visibility.is_empty()
        {
            review.base_commit_colors = Arc::new(HashMap::new());
        }
        self.retire_history_load_for_visibility();
        true
    }

    /// Computes the effective `HistoryVisibility` passed to `githunk-git-core`.
    /// Explicit per-branch Solo/Hide filters take precedence; otherwise the
    /// repository's persisted `HistoryScopeMode` scopes the walk.
    pub(crate) fn effective_history_visibility(&self) -> HistoryVisibility {
        let review = self.review();
        if !review.history_visibility.is_empty() {
            return review.history_visibility.clone();
        }
        match review.history_scope_mode {
            HistoryScopeMode::AllBranches => HistoryVisibility::default(),
            HistoryScopeMode::CurrentBranch => {
                let Some(snapshot) = self.snapshot.as_ref() else {
                    return HistoryVisibility::default();
                };
                if snapshot.branch.is_empty() || snapshot.branch == "HEAD" {
                    return HistoryVisibility::default();
                }
                HistoryVisibility::single_solo(VisibilityTarget::LocalBranch(
                    snapshot.branch.clone(),
                ))
            }
            HistoryScopeMode::CurrentBranchWithRemote => {
                let Some(snapshot) = self.snapshot.as_ref() else {
                    return HistoryVisibility::default();
                };
                if snapshot.branch.is_empty() || snapshot.branch == "HEAD" {
                    return HistoryVisibility::default();
                }
                let mut solo = vec![VisibilityTarget::LocalBranch(snapshot.branch.clone())];
                if let Some((_, upstream)) = snapshot
                    .branch_upstreams
                    .iter()
                    .find(|(local, _)| local.as_ref() == snapshot.branch.as_str())
                {
                    solo.push(VisibilityTarget::RemoteBranch(upstream.to_string()));
                } else {
                    let suffix = format!("/{}", snapshot.branch);
                    let origin_match = format!("origin/{}", snapshot.branch);
                    if let Some(remote) = snapshot
                        .remote_branches
                        .iter()
                        .find(|rb| rb.as_ref() == origin_match.as_str())
                        .or_else(|| {
                            snapshot
                                .remote_branches
                                .iter()
                                .find(|rb| rb.as_ref().ends_with(&suffix))
                        })
                    {
                        solo.push(VisibilityTarget::RemoteBranch(remote.to_string()));
                    }
                }
                solo.sort();
                solo.dedup();
                HistoryVisibility {
                    solo,
                    hidden: Vec::new(),
                }
            }
        }
    }

    pub(crate) fn should_dim_non_current_branch_commits(&self) -> bool {
        let review = self.review();
        review.history_scope_mode == HistoryScopeMode::AllBranches
            && review.history_visibility.is_empty()
            && review
                .history
                .as_ref()
                .is_some_and(|history| history.head.is_some())
    }

    pub(crate) fn current_branch_commit_oids(&self) -> Arc<HashSet<[u8; 20]>> {
        let review = self.review();
        review
            .current_branch_commits
            .get_or_init(|| {
                let Some(history) = review.history.as_ref() else {
                    return Arc::default();
                };
                Arc::new(compute_current_branch_commits(history))
            })
            .clone()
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
        let keep_full = !self.review().commit_search_query.trim().is_empty()
            || !self.review().commit_author_filter.is_empty();
        let review = self.review_mut();
        review.history_loading = false;
        review.history_generation += 1;
        review.loaded_history_limit = None;
        review.history_target_limit =
            (!keep_full).then_some(githunk_git_core::HISTORY_INITIAL_WINDOW);
    }

    fn ensure_base_commit_colors_captured(&mut self) {
        let review = self.review_mut();
        if !review.base_commit_colors.is_empty() {
            return;
        }
        if let (Some(history), Some(layout)) = (&review.history, &review.graph_layout) {
            let mut colors = HashMap::with_capacity(history.commits.len());
            for (commit, row) in history.commits.iter().zip(layout.rows.iter()) {
                colors.insert(commit.oid, usize::from(row.color));
            }
            review.base_commit_colors = Arc::new(colors);
        }
    }

    pub(crate) fn toggle_solo(&mut self, target: VisibilityTarget) -> bool {
        if self.review().history_visibility.is_empty() {
            self.ensure_base_commit_colors_captured();
        }
        let changed = self.review_mut().history_visibility.toggle_solo(target);
        if changed {
            if self.review().history_visibility.is_empty() {
                self.review_mut().base_commit_colors = Arc::new(HashMap::new());
            }
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub(crate) fn add_solo_targets(&mut self, targets: Vec<VisibilityTarget>) -> bool {
        if self.review().history_visibility.is_empty() {
            self.ensure_base_commit_colors_captured();
        }
        let changed = self
            .review_mut()
            .history_visibility
            .add_solo_targets(targets);
        if changed {
            if self.review().history_visibility.is_empty() {
                self.review_mut().base_commit_colors = Arc::new(HashMap::new());
            }
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub(crate) fn toggle_hide(&mut self, target: VisibilityTarget) -> bool {
        if self.review().history_visibility.is_empty() {
            self.ensure_base_commit_colors_captured();
        }
        let changed = self.review_mut().history_visibility.toggle_hide(target);
        if changed {
            if self.review().history_visibility.is_empty() {
                self.review_mut().base_commit_colors = Arc::new(HashMap::new());
            }
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub(crate) fn clear_history_visibility(&mut self) -> bool {
        let changed = self.review_mut().history_visibility.clear();
        if changed {
            self.review_mut().base_commit_colors = Arc::new(HashMap::new());
            self.retire_history_load_for_visibility();
        }
        changed
    }

    pub(crate) fn clear_solo(&mut self) -> bool {
        let changed = self.review_mut().history_visibility.clear_solo();
        if changed {
            if self.review().history_visibility.is_empty() {
                self.review_mut().base_commit_colors = Arc::new(HashMap::new());
            }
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

    pub(crate) fn history_target_limit(&self) -> Option<usize> {
        self.review().history_target_limit
    }

    pub(crate) fn history_is_truncated(&self) -> bool {
        self.review()
            .history
            .as_ref()
            .is_some_and(|history| history.truncated)
    }

    #[cfg(test)]
    pub(crate) fn set_history_target_limit(&mut self, limit: Option<usize>) {
        let review = self.review_mut();
        review.history_target_limit = limit;
    }

    #[cfg(test)]
    pub(crate) fn set_initial_history_window(&mut self, limit: usize) {
        let review = self.review_mut();
        review.initial_history_window = limit;
    }

    pub(crate) fn history_is_expanded_beyond_initial_window(&self) -> bool {
        let review = self.review();
        let window = review.initial_history_window();
        review.history_target_limit != Some(window)
            || review
                .history
                .as_ref()
                .is_some_and(|history| history.commits.len() > window)
    }

    pub(crate) fn can_shrink_history_window(&self, viewport_top_row: usize) -> bool {
        if self.history_needs_expansion() || !self.history_is_expanded_beyond_initial_window() {
            return false;
        }
        let review = self.review();
        if !review.commit_search_query.trim().is_empty() || !review.commit_author_filter.is_empty()
        {
            return false;
        }
        let window = review.initial_history_window();
        let margin = (window / 10).min(200);
        if viewport_top_row >= window.saturating_sub(margin) {
            return false;
        }
        let oid_within_window =
            |oid: [u8; 20]| review.commit_index(oid).is_none_or(|idx| idx < window);
        if !review
            .selected_commits
            .iter()
            .copied()
            .all(oid_within_window)
            || review
                .active_commit
                .is_some_and(|oid| !oid_within_window(oid))
            || review.comparison_pair.is_some_and(|pair| {
                !oid_within_window(pair.base) || !oid_within_window(pair.target)
            })
            || review
                .comparison_worktree_oid
                .is_some_and(|oid| !oid_within_window(oid))
        {
            return false;
        }
        match &review.active_diff {
            Some(ActiveDiff::Commit { oid, .. }) => oid_within_window(*oid),
            Some(ActiveDiff::Comparison {
                comparison: Comparison::Commits(pair),
                ..
            }) => oid_within_window(pair.base) && oid_within_window(pair.target),
            Some(ActiveDiff::Comparison {
                comparison: Comparison::Worktree { oid },
                ..
            }) => oid_within_window(*oid),
            Some(ActiveDiff::Worktree { .. }) | None => true,
        }
    }

    pub(crate) fn request_shrink_to_initial_window(&mut self) -> bool {
        let window = self.review().initial_history_window();
        let needs_reload = self
            .review()
            .history
            .as_ref()
            .is_some_and(|history| history.commits.len() > window)
            || self.review().history_loading;
        let review = self.review_mut();
        review.history_target_limit = Some(window);
        if needs_reload {
            review.history_loaded = false;
            review.history_loading = false;
            review.history_generation += 1;
        }
        needs_reload
    }

    pub(crate) fn reset_history_target_for_refresh(&mut self) {
        let window = self.review().initial_history_window();
        self.review_mut().history_target_limit = Some(window);
    }

    fn history_needs_expansion(&self) -> bool {
        let review = self.review();
        let Some(history) = &review.history else {
            return false;
        };
        if !history.truncated {
            return false;
        }
        match (review.loaded_history_limit, review.history_target_limit) {
            (Some(_), None) => true,
            (Some(loaded), Some(target)) => target > loaded,
            _ => false,
        }
    }

    pub(crate) fn request_more_history(&mut self) -> bool {
        if self
            .review()
            .history
            .as_ref()
            .is_some_and(|history| history.is_complete())
        {
            return false;
        }
        let Some(current_limit) = self.review().history_target_limit else {
            return false;
        };
        let next_limit = githunk_git_core::next_history_window(current_limit);
        let review = self.review_mut();
        review.history_target_limit = next_limit;
        if review.history_loading {
            review.history_loading = false;
            review.history_generation += 1;
        }
        true
    }

    pub(crate) fn request_full_history(&mut self) -> bool {
        if self
            .review()
            .history
            .as_ref()
            .is_some_and(|history| history.is_complete())
        {
            return false;
        }
        if self.review().history_target_limit.is_none() {
            return false;
        }
        let review = self.review_mut();
        review.history_target_limit = None;
        if review.history_loading {
            review.history_loading = false;
            review.history_generation += 1;
        }
        true
    }

    pub(crate) fn history_needs_load(&self) -> bool {
        let review = self.review();
        let snapshot = self.snapshot.as_ref();
        let effective_vis = self.effective_history_visibility();
        !review.history_loading
            && (!review.history_loaded
                || review.history_head != snapshot.and_then(|snapshot| snapshot.head)
                || review.history_refs != snapshot.map(|snapshot| snapshot.refs_fingerprint)
                || review.loaded_history_visibility.as_ref() != Some(&effective_vis)
                || review.loaded_history_scope_mode != Some(review.history_scope_mode)
                || self.history_needs_expansion())
    }

    pub(crate) fn is_visibility_change_pending(&self) -> bool {
        let review = self.review();
        let effective_vis = self.effective_history_visibility();
        review.loaded_history_visibility.as_ref() != Some(&effective_vis)
            || review.loaded_history_scope_mode != Some(review.history_scope_mode)
    }

    pub(crate) fn history_loading(&self) -> bool {
        self.review().history_loading
    }

    pub(crate) fn begin_history_load(&mut self) -> Option<u64> {
        if self.snapshot.is_none() || !self.history_needs_load() {
            return None;
        }
        let review = self.review_mut();
        if review.history_target_limit.is_none()
            && review
                .history
                .as_ref()
                .is_some_and(|history| history.commits.len() > 20_000)
        {
            review.branch_owners_cache.clear();
            review.commit_author_oids = OnceLock::new();
        }
        review.history_loading = true;
        review.history_generation += 1;
        Some(review.history_generation)
    }

    pub(crate) fn accepts_history_result(&self, generation: u64) -> bool {
        self.review().history_loading && self.review().history_generation == generation
    }

    pub(crate) fn finish_history_load(&mut self) {
        let prev_display = self.graph_wip_display();
        let had_transition = {
            let review = self.review_mut();
            review.history_loading = false;
            review.history_generation += 1;
            review.wip_relayout_display_hold = None;
            review.pending_wip_transition.take().is_some()
        };
        if had_transition {
            self.sync_or_defer_graph_layout_wip_reservation_with_hold(prev_display);
        }
    }

    /// Marks the commit graph history stale for a manual refresh while keeping
    /// the previously rendered commits and layout visible until the new load lands.
    pub(crate) fn invalidate_history_for_refresh(&mut self) {
        let review = self.review_mut();
        review.history_loaded = false;
        review.history_loading = false;
        review.history_generation += 1;
    }

    /// Apply a complete history result and end the load session.
    #[cfg(test)]
    pub(crate) fn apply_history(&mut self, history: CommitHistory, graph_layout: GraphLayout) {
        self.apply_history_inner(history, graph_layout, None, None, None);
        let review = self.review_mut();
        review.history_loading = false;
        review.history_generation += 1;
    }

    pub(crate) fn apply_history_with_authors(
        &mut self,
        history: CommitHistory,
        graph_layout: GraphLayout,
        authors: Arc<Vec<CommitAuthor>>,
        commit_index: CompactOidIndex,
        loaded_limit: Option<usize>,
    ) {
        self.apply_history_inner(
            history,
            graph_layout,
            Some(authors),
            Some(commit_index),
            loaded_limit,
        );
        let review = self.review_mut();
        review.history_loading = false;
        review.history_generation += 1;
    }

    /// Apply a fast first page without ending the load session. The full
    /// history is still loading in the background and will be applied on the
    /// same generation guard.
    #[cfg(test)]
    pub(crate) fn apply_history_page(&mut self, history: CommitHistory, graph_layout: GraphLayout) {
        self.apply_history_inner(history, graph_layout, None, None, None);
    }

    pub(crate) fn apply_history_page_with_authors(
        &mut self,
        history: CommitHistory,
        graph_layout: GraphLayout,
        authors: Arc<Vec<CommitAuthor>>,
        commit_index: CompactOidIndex,
    ) {
        self.apply_history_inner(
            history,
            graph_layout,
            Some(authors),
            Some(commit_index),
            None,
        );
    }

    /// Moves `HEAD` and its `HEAD -> <branch>` decoration in-place when only
    /// `HEAD` changed (e.g. switching to an existing local branch) and all
    /// branch/tag/stash tips are unchanged. Avoids a full `git log` + relayout
    /// while keeping every commit's lane and color completely stable.
    pub(super) fn try_repoint_history_head_in_place(
        &mut self,
        next_head: Option<[u8; 20]>,
        next_branch: &str,
        refs_fingerprint: u64,
    ) -> bool {
        let effective_vis = self.effective_history_visibility();
        let (old_idx, new_idx) = {
            let review = self.review();
            if !review.history_loaded
                || review.history_scope_mode != HistoryScopeMode::AllBranches
                || review.history_refs != Some(refs_fingerprint)
                || review.loaded_history_visibility.as_ref() != Some(&effective_vis)
            {
                return false;
            }
            let new_idx = match next_head {
                Some(oid) => match review.commit_index(oid) {
                    Some(idx) => Some(idx),
                    None => return false,
                },
                None => None,
            };
            if review.history_head == next_head {
                let already_matches = match (new_idx, review.history.as_ref()) {
                    (None, _) => true,
                    (Some(idx), Some(history)) => history.commits.get(idx).is_some_and(|commit| {
                        if !next_branch.is_empty() && next_branch != "HEAD" {
                            let expected = format!("HEAD -> {next_branch}");
                            commit.refs.iter().any(|r| r == &expected)
                                && !commit.refs.iter().any(|r| {
                                    r == "HEAD" || (r.starts_with("HEAD -> ") && r != &expected)
                                })
                        } else {
                            commit.refs.iter().any(|r| r == "HEAD")
                                && !commit.refs.iter().any(|r| r.starts_with("HEAD -> "))
                        }
                    }),
                    (Some(_), None) => return false,
                };
                if already_matches {
                    return false;
                }
            }
            let old_idx = review.history_head.and_then(|oid| review.commit_index(oid));
            (old_idx, new_idx)
        };
        let review = self.review_mut();
        let Some(history_arc) = review.history.as_mut() else {
            return false;
        };
        // Always allocate a fresh `Arc` rather than mutating in place via
        // `Arc::make_mut`, so `Arc::ptr_eq` checks in `CommitGraphBodyState`
        // and `CommitTextCache` always observe the updated `HEAD -> ...` badge.
        let mut history = (**history_arc).clone();
        if let Some(old_idx) = old_idx
            && let Some(commit) = history.commits.get_mut(old_idx)
        {
            commit.refs.retain_mut(|reference| {
                if reference == "HEAD" {
                    return false;
                }
                if let Some(branch) = reference.strip_prefix("HEAD -> ") {
                    *reference = branch.to_owned();
                }
                true
            });
        }
        if let Some(new_idx) = new_idx
            && let Some(commit) = history.commits.get_mut(new_idx)
        {
            if !next_branch.is_empty() && next_branch != "HEAD" {
                let head_ref = format!("HEAD -> {next_branch}");
                let full_local_ref = format!("refs/heads/{next_branch}");
                commit.refs.retain(|r| r != "HEAD");
                if let Some(existing) = commit
                    .refs
                    .iter_mut()
                    .find(|r| r.as_str() == next_branch || r.as_str() == full_local_ref)
                {
                    *existing = head_ref;
                } else if !commit.refs.iter().any(|r| r == &head_ref) {
                    commit.refs.insert(0, head_ref);
                }
            } else if !commit.refs.iter().any(|r| r == "HEAD") {
                commit.refs.insert(0, "HEAD".to_owned());
            }
        }
        history.head = next_head;
        *history_arc = Arc::new(history);
        review.history_head = next_head;
        review.history_generation += 1;
        review.branch_owners_cache.clear();
        review.current_branch_commits = OnceLock::new();
        true
    }

    /// Recomputes graph layout immediately for histories up to the initial
    /// window (<=3k commits, ~4ms) or flags an async background relayout for
    /// huge expanded histories (>3k commits) whenever working-tree dirtiness,
    /// `MERGE_HEAD`, or `HEAD` (while dirty) changes.
    pub(crate) fn sync_or_defer_graph_layout_wip_reservation_with_hold(
        &mut self,
        prev_display: (usize, Option<[u8; 20]>),
    ) {
        const SYNC_WIP_RELAYOUT_MAX_COMMITS: usize = 3_000;
        let reserve_wip_lane = !self.changes().is_empty() || self.merge_head().is_some();
        let merge_head = self.merge_head();
        let Some(history) = self.review().history.clone() else {
            let review = self.review_mut();
            review.wip_relayout_pending = false;
            review.wip_relayout_display_hold = None;
            return;
        };
        if history.commits.len() > SYNC_WIP_RELAYOUT_MAX_COMMITS {
            let review = self.review_mut();
            review.wip_relayout_pending = true;
            if review.wip_relayout_display_hold.is_none() {
                review.wip_relayout_display_hold = Some(prev_display);
            }
            return;
        }
        let pinned_colors = (!self.review().base_commit_colors.is_empty())
            .then(|| self.review().base_commit_colors.clone());
        let layout = crate::app::layout_history_graph_with_colors(
            &history,
            history.is_complete(),
            reserve_wip_lane,
            merge_head,
            pinned_colors.as_deref(),
        );
        let review = self.review_mut();
        review.wip_relayout_pending = false;
        review.wip_relayout_display_hold = None;
        review.graph_layout = Some(Arc::new(layout));
        review.branch_owners_cache.clear();
    }

    #[allow(clippy::type_complexity)]
    pub(crate) fn take_pending_wip_relayout(
        &mut self,
    ) -> Option<(
        Arc<CommitHistory>,
        bool,
        Option<[u8; 20]>,
        Option<Arc<HashMap<[u8; 20], usize>>>,
    )> {
        if !self.review().wip_relayout_pending {
            return None;
        }
        let reserve_wip_lane = !self.changes().is_empty() || self.merge_head().is_some();
        let merge_head = self.merge_head();
        let review = self.review_mut();
        review.wip_relayout_pending = false;
        let Some(history) = review.history.clone() else {
            review.wip_relayout_display_hold = None;
            return None;
        };
        let pinned_colors =
            (!review.base_commit_colors.is_empty()).then_some(review.base_commit_colors.clone());
        Some((history, reserve_wip_lane, merge_head, pinned_colors))
    }

    pub(crate) fn apply_async_graph_layout(
        &mut self,
        expected_history: &Arc<CommitHistory>,
        layout: GraphLayout,
    ) -> bool {
        let matches = self
            .review()
            .history
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, expected_history));
        if !matches {
            return false;
        }
        let review = self.review_mut();
        review.wip_relayout_display_hold = None;
        review.graph_layout = Some(Arc::new(layout));
        review.branch_owners_cache.clear();
        true
    }

    pub(crate) fn base_commit_colors(&self) -> Arc<HashMap<[u8; 20], usize>> {
        self.review().base_commit_colors.clone()
    }

    fn apply_history_inner(
        &mut self,
        history: CommitHistory,
        graph_layout: GraphLayout,
        precomputed_authors: Option<Arc<Vec<CommitAuthor>>>,
        precomputed_index: Option<CompactOidIndex>,
        loaded_limit: Option<usize>,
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
        let history_is_complete = history.is_complete();
        let effective_vis = self.effective_history_visibility();
        let review = self.review_mut();
        review.history_loaded = true;
        review.pending_wip_transition = None;
        review.history_head = history.head;
        review.history_refs = refs_fingerprint;
        review.loaded_history_visibility = Some(effective_vis);
        review.loaded_history_scope_mode = Some(review.history_scope_mode);
        review.current_branch_commits = OnceLock::new();
        review.loaded_history_limit = if history_is_complete {
            None
        } else {
            loaded_limit
        };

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
        if let Some(pair) = review.comparison_pair {
            push_needed(pair.base);
            push_needed(pair.target);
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
                    review.commit_files.peek(&oid).is_some_and(|files| {
                        !files
                            .iter()
                            .any(|file| file.path == *selected || file.path.starts_with(selected))
                    })
                })
            })
        {
            review.selected_commit_path = None;
        }
        if review.history_visibility.is_empty() && !review.base_commit_colors.is_empty() {
            review.base_commit_colors = Arc::new(HashMap::new());
        }
        let commit_count = history.commits.len();
        review.graph_layout = Some(Arc::new(graph_layout));
        review.history = Some(Arc::new(history));
        review.commit_index_by_oid = match precomputed_index {
            Some(index) => {
                let cell = OnceLock::new();
                let _ = cell.set(index);
                cell
            }
            None => OnceLock::new(),
        };
        review.branch_owners_cache.clear();
        review.wip_relayout_pending = false;
        review.wip_relayout_display_hold = None;
        review.comparison_pair = match review.comparison_pair {
            Some(pair)
                if oid_exists(&pair.base)
                    && oid_exists(&pair.target)
                    && review.selected_commits.len() == 2
                    && review.selected_commits.contains(&pair.base)
                    && review.selected_commits.contains(&pair.target) =>
            {
                Some(pair)
            }
            _ => review.comparison_for_selection(),
        };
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
        if cfg!(test) || commit_count <= 5_000 || review.commit_search_query.trim().is_empty() {
            review.refresh_commit_search(preferred_search_oid);
            if preferred_search_oid.is_none()
                && !review.commit_search_query.trim().is_empty()
                && review.center_view == CenterView::Graph
                && review.selected_commits.is_empty()
                && review.active_commit.is_none()
                && let Some(oid) = review.active_commit_search_oid()
            {
                self.select_commit(oid);
            }
        }
        let review = self.review_mut();
        review.refresh_commit_author_filter();
        if diff_invalidated {
            self.clear_active_diff();
        }
    }
}

#[cfg(test)]
mod history_scope_tests {
    use super::*;
    use githunk_git_core::{CompactAuthor, RepoContext, RepoSnapshot};

    fn make_commit(oid_byte: u8, parents: &[[u8; 20]]) -> CommitInfo {
        CommitInfo {
            oid: [oid_byte; 20],
            parents: parents.iter().copied().collect(),
            author: CompactAuthor::new("Dev", "dev@example.invalid"),
            authored_at: "2026-12-14T00:00:00Z".into(),
            subject: format!("commit {oid_byte}").into(),
            body: Default::default(),
            refs: Default::default(),
        }
    }

    #[test]
    fn compute_current_branch_commits_walks_head_ancestry_and_excludes_side_branches() {
        // Graph:
        //   base (1) <- main_1 (2) <- main_head (4, merge of 2 and 3)
        //   base (1) <- merged_side (3)
        //   base (1) <- unmerged_side (5) <- unmerged_tip (6)
        let history = CommitHistory {
            head: Some([4; 20]),
            commits: vec![
                make_commit(6, &[[5; 20]]),
                make_commit(5, &[[1; 20]]),
                make_commit(4, &[[2; 20], [3; 20]]),
                make_commit(3, &[[1; 20]]),
                make_commit(2, &[[1; 20]]),
                make_commit(1, &[]),
            ],
            truncated: false,
        };

        let on_head = compute_current_branch_commits(&history);
        assert!(on_head.contains(&[4; 20]));
        assert!(on_head.contains(&[3; 20]));
        assert!(on_head.contains(&[2; 20]));
        assert!(on_head.contains(&[1; 20]));
        assert!(!on_head.contains(&[5; 20]));
        assert!(!on_head.contains(&[6; 20]));

        let detached_none = CommitHistory {
            head: None,
            ..history
        };
        assert!(compute_current_branch_commits(&detached_none).is_empty());
    }

    #[test]
    fn effective_history_visibility_respects_scope_mode_and_explicit_solo_override() {
        let mut tab = RepoTab::new(1, PathBuf::from("/tmp/repo"));
        tab.apply_snapshot(RepoSnapshot {
            context: RepoContext {
                work_dir: PathBuf::from("/tmp/repo"),
                git_dir: PathBuf::from("/tmp/repo/.git"),
                common_dir: PathBuf::from("/tmp/repo/.git"),
                parent_stack: Vec::new(),
            },
            branch: "feature/scope".into(),
            head: Some([1; 20]),
            merge_head: None,
            rebase_in_progress: false,
            bisect_in_progress: false,
            branches: vec!["main".into(), "feature/scope".into()],
            remote_branches: vec!["origin/main".into(), "upstream/feature/scope".into()],
            tags: Vec::new(),
            branch_tips: Vec::new(),
            tag_tips: Vec::new(),
            branch_upstreams: vec![("feature/scope".into(), "upstream/feature/scope".into())],
            remotes: Vec::new(),
            remote_url: None,
            refs_fingerprint: 1,
            sidebar_fingerprint: 1,
            remote_and_tag_refs_stamp: None,
            stashes: Vec::new(),
            worktrees: Vec::new(),
            submodules: Vec::new(),
            changes: Vec::new(),
        });

        assert_eq!(tab.history_scope_mode(), HistoryScopeMode::AllBranches);
        assert!(tab.effective_history_visibility().is_empty());

        tab.set_history_scope_mode(HistoryScopeMode::CurrentBranch, true);
        assert_eq!(
            tab.effective_history_visibility().solo,
            vec![VisibilityTarget::LocalBranch("feature/scope".into())]
        );

        tab.set_history_scope_mode(HistoryScopeMode::CurrentBranchWithRemote, true);
        let mut expected = vec![
            VisibilityTarget::LocalBranch("feature/scope".into()),
            VisibilityTarget::RemoteBranch("upstream/feature/scope".into()),
        ];
        expected.sort();
        assert_eq!(tab.effective_history_visibility().solo, expected);

        // Explicit per-branch Solo overrides the persisted scope mode.
        tab.toggle_solo(VisibilityTarget::LocalBranch("main".into()));
        assert_eq!(
            tab.effective_history_visibility().solo,
            vec![VisibilityTarget::LocalBranch("main".into())]
        );
    }
}
