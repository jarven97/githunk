use githunk_core::{FileChange, RepoOrigin, RepoSnapshot};
use lru::LruCache;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
pub use types::{ActiveDiff, CenterView, Comparison, SidebarFolderId, SidebarGroup};

use super::*;

impl RepoTab {
    pub fn new(id: u64, path: PathBuf) -> Self {
        Self::new_with_origin(id, RepoOrigin::Local, path)
    }

    pub fn new_with_origin(id: u64, origin: RepoOrigin, path: PathBuf) -> Self {
        let root_repo_path = path.clone();
        let active_worktree = path.clone();
        Self {
            id,
            origin,
            session_id: crate::types::new_repo_id(),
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
            in_flight_pushes: Vec::new(),
            next_push_id: 0,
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
            last_active_at: web_time::Instant::now(),
        }
    }

    pub fn with_origin(mut self, origin: RepoOrigin) -> Self {
        self.origin = origin;
        self
    }

    pub fn set_session_id(&mut self, session_id: String) {
        if !session_id.is_empty() {
            self.session_id = session_id;
        }
    }

    pub fn mark_session_confirmed(&mut self) {
        self.session_confirmed = true;
    }

    pub fn set_resolved_root(&mut self, root: PathBuf) {
        self.root_repo_path = root.clone();
        self.path = root;
        self.root_repo_locked = true;
    }

    pub fn prepare_for_unpark_target(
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
    pub fn is_parked(&self) -> bool {
        self.snapshot.is_none() && !self.loading
    }

    /// True if any worktree in this tab has an unsaved commit message draft.
    pub fn has_unsaved_commit_draft(&self) -> bool {
        self.reviews
            .values()
            .any(|review| !review.commit_message.trim().is_empty())
    }

    /// Safety guard before parking an inactive tab: only park idle tabs with a
    /// loaded snapshot, no in-flight Git operation or load, and no unsaved
    /// commit message draft.
    pub fn is_parkable(&self) -> bool {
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
    pub fn shows_titlebar_progress(&self) -> bool {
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
    pub fn ref_slot_metadata(&self) -> Arc<crate::ui::commit_graph::RefSlotMetadata> {
        Arc::clone(self.ref_metadata_cache.get_or_init(|| {
            Arc::new(crate::ui::commit_graph::RefSlotMetadata::from_snapshot(
                self.snapshot.as_ref(),
            ))
        }))
    }

    pub fn commit_branch_owners(&self) -> Option<Arc<Vec<Option<usize>>>> {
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

    pub fn park(&mut self) {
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
        let active_worktree = &self.active_worktree;
        self.reviews
            .retain(|wt, review| wt == active_worktree || !review.commit_message.trim().is_empty());
        self.loading = false;
        self.refreshing = false;
        self.manual_refreshing = false;
        self.working_tree_loading = false;
        self.local_refs_loading = false;
        self.remote_refs_loading = false;
        self.last_git_stamp = None;
        self.last_git_meta_stamp = None;
        self.active_toolbar_op = None;
        self.in_flight_pushes.clear();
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
    pub fn trim_inactive(&mut self) {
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
    pub fn begin_unpark(&mut self) {
        self.loading = true;
        self.error = None;
    }

    pub fn is_sidebar_collapsed(&self) -> bool {
        self.sidebar_collapsed
    }

    pub fn set_sidebar_collapsed(&mut self, collapsed: bool) {
        self.sidebar_collapsed = collapsed;
        self.auto_collapsed_sidebar_for_diff = false;
    }

    pub(super) fn restore_sidebar_after_diff(&mut self) {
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
        self.root_repo_path
            .file_name()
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

    pub fn merge_head(&self) -> Option<[u8; 20]> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.merge_head)
    }

    pub fn cherry_pick_head(&self) -> Option<[u8; 20]> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.cherry_pick_head)
    }

    pub fn revert_head(&self) -> Option<[u8; 20]> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.revert_head)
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
        self.clear_active_diff();
    }

    pub(super) fn set_active_diff(&mut self, target: ActiveDiff) {
        self.set_active_diff_inner(target, true);
    }

    pub(super) fn set_active_diff_preserving(&mut self, target: ActiveDiff) {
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

    pub fn begin_worktree_switch(&mut self, path: PathBuf) -> bool {
        self.begin_context_switch(path, Vec::new())
    }

    pub fn begin_context_switch(&mut self, path: PathBuf, parent_stack: Vec<PathBuf>) -> bool {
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
        self.clear_stale_tx_commit_message();
        self.ref_metadata_cache = OnceLock::new();
        self.parked_wip_hint = None;
        self.loading = self.snapshot.is_none();
        self.working_tree_loading = false;
        self.local_refs_loading = false;
        self.remote_refs_loading = false;
        self.refreshing = false;
        self.manual_refreshing = false;
        self.last_git_stamp = None;
        self.last_git_meta_stamp = None;
        self.busy = None;
        self.active_toolbar_op = None;
        self.in_flight_pushes.clear();
        self.error = None;
        self.notice = None;
        self.generation += 1;
        self.diff_generation += 1;
        true
    }

    pub fn evict_inactive_review_histories(&mut self) {
        let active = self.active_worktree.clone();
        let ancestors = self.parent_stack.clone();
        for (path, review) in &mut self.reviews {
            if path != &active && !ancestors.iter().any(|ancestor| ancestor == path) {
                review.evict_reloadable_caches(true, false);
            }
        }
    }

    pub fn owns_worktree(&self, path: &Path) -> bool {
        self.root_repo_path == path
            || self.path == path
            || self.active_worktree == path
            || self.snapshot_cache.iter().any(|(cached, _)| cached == path)
            || self.snapshot.as_ref().is_some_and(|snapshot| {
                snapshot.context.work_dir == path
                    || snapshot.worktrees.iter().any(|wt| wt.path == path)
            })
    }

    pub fn owns_repository(&self, common_dir: &Path) -> bool {
        self.common_dir.as_deref() == Some(common_dir)
            || self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.context.common_dir == common_dir)
    }

    pub fn owns_origin_and_repository(&self, origin: &RepoOrigin, common_dir: &Path) -> bool {
        self.origin.connection_key() == origin.connection_key() && self.owns_repository(common_dir)
    }

    pub fn owns_origin_and_worktree(&self, origin: &RepoOrigin, path: &Path) -> bool {
        self.origin.connection_key() == origin.connection_key() && self.owns_worktree(path)
    }

    /// Applies the minimal head-only bootstrap snapshot (< 5ms even on 100k+ ref
    /// repos) so the commit graph can start immediately while local refs,
    /// remote/tag refs, and working-tree status load behind skeleton placeholders.
    pub fn apply_head_only_snapshot(&mut self, snapshot: RepoSnapshot) {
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

    pub fn clear_loading_flags(&mut self) {
        self.loading = false;
        self.working_tree_loading = false;
        self.local_refs_loading = false;
        self.remote_refs_loading = false;
    }

    pub fn is_local_refs_loading(&self) -> bool {
        self.local_refs_loading
    }

    pub fn is_remote_refs_loading(&self) -> bool {
        self.remote_refs_loading
    }

    pub fn apply_local_refs(&mut self, local: githunk_core::LocalRefsSnapshot) {
        let should_prune = !self.remote_refs_loading;
        if let Some(snapshot) = self.snapshot.as_mut() {
            githunk_core::apply_local_refs(snapshot, local);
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

    pub fn finish_local_refs_load(&mut self) {
        self.local_refs_loading = false;
        self.sidebar_revision += 1;
    }

    pub fn apply_remote_and_tag_refs(
        &mut self,
        remote_tags: githunk_core::RemoteAndTagRefsSnapshot,
    ) {
        let should_prune = !self.local_refs_loading;
        if let Some(snapshot) = self.snapshot.as_mut() {
            githunk_core::apply_remote_and_tag_refs(snapshot, remote_tags);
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

    pub fn finish_remote_refs_load(&mut self) {
        self.remote_refs_loading = false;
        self.sidebar_revision += 1;
    }

    /// Merges the working-tree half into the live snapshot without clobbering
    /// local/remote/tag refs loaded concurrently.
    pub fn merge_working_tree_snapshot(&mut self, working_tree: RepoSnapshot) {
        let merged = if let Some(mut existing) = self.snapshot.clone() {
            githunk_core::merge_working_tree_into(&mut existing, working_tree);
            existing
        } else {
            working_tree
        };
        self.apply_snapshot_inner(merged, false, false);
    }

    /// Ends the placeholder state of a working-tree scan that failed.
    pub fn is_working_tree_loading(&self) -> bool {
        self.working_tree_loading
    }

    pub fn finish_working_tree_load(&mut self) {
        let prev_display = self.graph_wip_display();
        let had_hint = self.parked_wip_hint.take().is_some();
        self.working_tree_loading = false;
        self.sidebar_revision += 1;
        if had_hint {
            self.sync_or_defer_graph_layout_wip_reservation_with_hold(prev_display);
        }
    }

    pub fn graph_wip_display(&self) -> (usize, Option<[u8; 20]>) {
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

    pub fn apply_snapshot(&mut self, snapshot: RepoSnapshot) {
        self.apply_snapshot_inner(snapshot, true, false);
    }

    /// Applies a refs-only refresh (such as background auto-fetch) without
    /// clearing active worktree comparison diffs when `HEAD`, merge/rebase
    /// state, and working-tree changes did not change.
    pub fn apply_refs_only_snapshot(&mut self, snapshot: RepoSnapshot) {
        self.apply_snapshot_inner(snapshot, true, true);
    }

    fn apply_snapshot_inner(
        &mut self,
        mut snapshot: RepoSnapshot,
        clear_refs_loading: bool,
        preserve_worktree_comparisons_if_unchanged: bool,
    ) {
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
        if clear_refs_loading {
            self.local_refs_loading = false;
            self.remote_refs_loading = false;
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
        if prev_branch
            .as_deref()
            .is_some_and(|prev| prev != snapshot.branch.as_str())
        {
            self.clear_solo_for_branch_switch(&snapshot.worktrees);
        }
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
        let head_or_op_changed = self.snapshot.as_ref().is_none_or(|existing| {
            existing.head != snapshot.head
                || existing.merge_head != snapshot.merge_head
                || existing.cherry_pick_head != snapshot.cherry_pick_head
                || existing.revert_head != snapshot.revert_head
                || existing.rebase_in_progress != snapshot.rebase_in_progress
        });
        let worktree_changed = head_or_op_changed
            || self
                .snapshot
                .as_ref()
                .is_none_or(|existing| existing.changes != snapshot.changes);
        if !preserve_worktree_comparisons_if_unchanged || worktree_changed {
            let review = self.review_mut();
            let active_wt_comparison = review
                .comparison_working_tree_oid
                .filter(|_| !head_or_op_changed)
                .map(|oid| Comparison::WorkingTree { oid });
            let worktree_comparisons = review
                .comparison_files
                .iter()
                .filter(|(target, _)| {
                    matches!(target, Comparison::WorkingTree { .. })
                        && active_wt_comparison != Some(**target)
                })
                .map(|(target, _)| *target)
                .collect::<Vec<_>>();
            for target in worktree_comparisons {
                review.comparison_files.pop(&target);
            }
            review
                .comparison_files_loading
                .retain(|target| !matches!(target, Comparison::WorkingTree { .. }));
            if review.comparison_working_tree_oid.is_some() {
                if head_or_op_changed {
                    review.clear_diff_contents();
                } else {
                    // Keep the currently visible comparison diff & file list on
                    // screen until the refreshed data arrives so file-watcher
                    // edits do not flash "Loading diff..." or drop out of
                    // multi-file comparison mode.
                    review.diff_request = None;
                }
            }
        }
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
                if matches!(review.active_diff, Some(ActiveDiff::WorkingTree { .. })) {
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
        let next_head = snapshot.head;
        self.snapshot = Some(snapshot);
        self.clear_stale_tx_commit_message();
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

    pub(super) fn review(&self) -> &WorktreeReview {
        self.reviews.get(&self.active_worktree).unwrap_or_else(|| {
            static EMPTY: OnceLock<WorktreeReview> = OnceLock::new();
            EMPTY.get_or_init(WorktreeReview::default)
        })
    }

    pub(super) fn review_mut(&mut self) -> &mut WorktreeReview {
        self.reviews
            .entry(self.active_worktree.clone())
            .or_default()
    }
}
