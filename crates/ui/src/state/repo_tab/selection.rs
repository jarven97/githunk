use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_core::{CommitPair, FileChange, FileDiff};

use super::*;

impl RepoTab {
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
        self.clear_active_diff();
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
        self.clear_active_diff();
    }

    pub(super) fn clear_commit_selection_preserving_diff(&mut self) {
        let review = self.review_mut();
        review.selected_commits.clear();
        review.active_commit = None;
        review.selected_commit_path = None;
        review.clear_comparison();
    }

    pub fn toggle_commit_selection(&mut self, oid: [u8; 20]) -> Option<CommitPair> {
        self.diff_generation += 1;
        self.clear_active_diff();
        let review = self.review_mut();
        review.selected_commit_path = None;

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
        review.comparison_working_tree_oid = None;
        pair
    }

    pub fn comparison_pair(&self) -> Option<CommitPair> {
        self.review().comparison_pair
    }

    pub fn comparison_target(&self) -> Option<Comparison> {
        let review = self.review();
        review.comparison_pair.map(Comparison::Commits).or_else(|| {
            review
                .comparison_working_tree_oid
                .map(|oid| Comparison::WorkingTree { oid })
        })
    }

    pub fn compare_commit_with_working_tree(&mut self, oid: [u8; 20]) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.comparison_pair = None;
        review.comparison_working_tree_oid = Some(oid);
        review.comparison_selected_path = None;
        self.clear_active_diff();
    }

    pub fn compare_commit_pair(&mut self, base: [u8; 20], target: [u8; 20]) {
        self.diff_generation += 1;
        let review = self.review_mut();
        review.selected_commits = vec![base, target];
        review.active_commit = Some(target);
        review.selected_commit_path = None;
        review.comparison_pair = Some(CommitPair::new(base, target));
        review.comparison_working_tree_oid = None;
        review.comparison_selected_path = None;
        self.clear_active_diff();
    }

    pub fn swap_comparison(&mut self) {
        self.diff_generation += 1;
        let review = self.review_mut();
        if let Some(pair) = review.comparison_pair {
            review.comparison_pair = Some(pair.reversed());
            self.clear_active_diff();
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

    /// Starts an in-place refresh of `target`'s file list even when cached
    /// files are already present, keeping the existing file list visible until
    /// the refreshed list arrives.
    pub fn begin_comparison_files_refresh(&mut self, target: impl Into<Comparison>) -> bool {
        let target = target.into();
        let review = self.review_mut();
        if review.comparison_files_loading.contains(&target) {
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
        if selection_removed {
            self.restore_sidebar_after_diff();
        }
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

    pub(super) fn accepts_diff_target(&self, target: &ActiveDiff) -> bool {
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
            let mut cleared = false;
            if matches!(review.active_diff, Some(ActiveDiff::Commit { oid: active, .. }) if active == oid)
            {
                review.clear_active_diff();
                cleared = true;
            }
            review.commit_files.put(oid, files);
            if cleared {
                self.restore_sidebar_after_diff();
            }
            return;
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

    /// Selects `path` for an explicit commit revision even when `commit_files`
    /// has not been cached yet (e.g. clicking a row inside File History).
    pub fn select_commit_path_unchecked(&mut self, oid: [u8; 20], path: PathBuf) {
        self.review_mut().selected_commit_path = Some(path.clone());
        self.set_active_diff(ActiveDiff::Commit { oid, path });
    }

    pub fn diff_commit(&self) -> Option<[u8; 20]> {
        match self.active_diff() {
            Some(ActiveDiff::Commit { oid, .. }) => Some(*oid),
            _ => None,
        }
    }
}
