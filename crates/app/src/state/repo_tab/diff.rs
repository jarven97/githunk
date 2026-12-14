use std::path::{Path, PathBuf};

use githunk_git_core::{FileChange, FileDiff};

use super::*;

impl RepoTab {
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
        self.active_toolbar_op = None;
        true
    }

    pub(crate) fn is_pulling(&self) -> bool {
        self.active_toolbar_op == Some(ActiveToolbarOperation::Pull)
    }

    pub(crate) fn is_pushing(&self) -> bool {
        self.active_toolbar_op == Some(ActiveToolbarOperation::Push)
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

    pub(crate) fn diff_for(&self, target: &ActiveDiff) -> Option<&FileDiff> {
        let review = self.review();
        (self.center_view() == CenterView::Diff && review.diff_target.as_ref() == Some(target))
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

    pub(crate) fn push_after_commit(&self) -> bool {
        self.review().push_after_commit
    }

    pub(crate) fn set_push_after_commit(&mut self, push_after_commit: bool) {
        self.review_mut().push_after_commit = push_after_commit;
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

    pub(crate) fn select_preserving_diff(&mut self, path: PathBuf, staged: bool) {
        self.clear_commit_selection_preserving_diff();
        let review = self.review_mut();
        review.selected_path = Some(path.clone());
        review.selected_change_staged = staged;
        review.diff_request = None;
        self.set_active_diff_preserving(ActiveDiff::Worktree { path });
    }

    fn select_change(&mut self, path: PathBuf, staged: bool) {
        self.clear_commit_selection();
        let review = self.review_mut();
        review.selected_path = Some(path.clone());
        review.selected_change_staged = staged;
        self.set_active_diff(ActiveDiff::Worktree { path });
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
            && review.viewed.contains(&path)
        {
            Arc::make_mut(&mut review.viewed).remove(&path);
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
        let viewed = Arc::make_mut(&mut self.review_mut().viewed);
        if !viewed.remove(&path) {
            viewed.insert(path);
        }
    }

    pub(crate) fn is_viewed(&self, path: &Path) -> bool {
        self.review().viewed.contains(path)
    }

    pub(crate) fn set_viewed_paths(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let viewed = Arc::make_mut(&mut self.review_mut().viewed);
        viewed.clear();
        viewed.extend(paths);
    }

    pub(crate) fn viewed_paths(&self) -> &Arc<HashSet<PathBuf>> {
        &self.review().viewed
    }

    pub(crate) fn reviewed_count(&self) -> usize {
        self.review().viewed.len()
    }

    pub(crate) fn has_staged_changes(&self) -> bool {
        self.changes().iter().any(FileChange::is_staged)
    }

    pub(crate) fn can_commit(&self) -> bool {
        if self.busy.is_some() || self.commit_message().trim().is_empty() {
            return false;
        }
        if self.merge_head().is_some() {
            return !self.changes().iter().any(FileChange::is_conflict);
        }
        self.has_staged_changes()
            || (self.amend()
                && self
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.head.is_some()))
    }
}
