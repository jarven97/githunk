use std::path::PathBuf;

use githunk_core::{FileChange, FileDiff};

use super::*;

impl RepoTab {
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
        self.active_toolbar_op = None;
        true
    }

    pub fn is_pulling(&self) -> bool {
        self.active_toolbar_op == Some(ActiveToolbarOperation::Pull)
    }

    pub fn is_pushing(&self) -> bool {
        self.active_toolbar_op == Some(ActiveToolbarOperation::Push)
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

    pub fn diff_for(&self, target: &ActiveDiff) -> Option<&FileDiff> {
        let review = self.review();
        (self.center_view() == CenterView::Diff && review.diff_target.as_ref() == Some(target))
            .then_some(review.diff.as_ref())
            .flatten()
    }

    pub fn commit_message(&self) -> &str {
        &self.review().commit_message
    }

    pub fn has_commit_tx(&self) -> bool {
        self.merge_head().is_some()
            || self.cherry_pick_head().is_some()
            || self.revert_head().is_some()
    }

    pub fn set_commit_message(&mut self, message: String) {
        let for_tx = !message.trim().is_empty() && self.has_commit_tx();
        let review = self.review_mut();
        review.commit_message = message;
        review.commit_message_for_tx = for_tx;
    }

    pub fn set_tx_commit_message(&mut self, message: String) {
        let for_tx = !message.trim().is_empty();
        let review = self.review_mut();
        review.commit_message = message;
        review.commit_message_for_tx = for_tx;
    }

    pub fn is_tx_commit_message(&self) -> bool {
        self.review().commit_message_for_tx
    }

    /// Clears a commit message that was populated for an in-progress merge,
    /// cherry-pick, or revert once the repository snapshot confirms no such
    /// transaction is active anymore.
    pub fn clear_stale_tx_commit_message(&mut self) -> bool {
        if self.snapshot.is_none() || self.has_commit_tx() || !self.review().commit_message_for_tx {
            return false;
        }
        let review = self.review_mut();
        review.commit_message.clear();
        review.commit_message_for_tx = false;
        true
    }

    pub fn no_verify(&self) -> bool {
        self.review().no_verify
    }

    pub fn set_no_verify(&mut self, no_verify: bool) {
        self.review_mut().no_verify = no_verify;
    }

    pub fn push_after_commit(&self) -> bool {
        self.review().push_after_commit
    }

    pub fn set_push_after_commit(&mut self, push_after_commit: bool) {
        self.review_mut().push_after_commit = push_after_commit;
    }

    pub fn amend(&self) -> bool {
        self.review().amend
    }

    pub fn is_amendable(&self) -> bool {
        self.busy.is_none()
            && self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.head.is_some())
    }

    pub fn set_amend(&mut self, amend: bool) -> bool {
        self.operation_generation += 1;
        self.review_mut().amend = amend;
        amend && self.commit_message().trim().is_empty() && self.is_amendable()
    }

    pub fn begin_amend_message_load(&mut self) -> Option<u64> {
        if !self.amend() || !self.is_amendable() || !self.commit_message().trim().is_empty() {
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
        review.commit_message_for_tx = false;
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

    pub fn select_preserving_diff(&mut self, path: PathBuf, staged: bool) {
        self.clear_commit_selection_preserving_diff();
        let review = self.review_mut();
        review.selected_path = Some(path.clone());
        review.selected_change_staged = staged;
        review.diff_request = None;
        self.set_active_diff_preserving(ActiveDiff::WorkingTree { path });
    }

    fn select_change(&mut self, path: PathBuf, staged: bool) {
        self.clear_commit_selection();
        let review = self.review_mut();
        review.selected_path = Some(path.clone());
        review.selected_change_staged = staged;
        self.set_active_diff(ActiveDiff::WorkingTree { path });
    }

    pub fn apply_diff(&mut self, target: ActiveDiff, mut diff: FileDiff) {
        if !self.accepts_diff_target(&target) || target.path() != diff.path {
            return;
        }
        let review = self.review_mut();
        if let Some(&enc) = review.encoding_overrides.get(&diff.path)
            && let Some(redecoded) = diff.redecode(enc)
        {
            diff = redecoded;
        }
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

    pub fn has_staged_changes(&self) -> bool {
        self.changes().iter().any(FileChange::is_staged)
    }

    pub fn is_committable(&self) -> bool {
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
