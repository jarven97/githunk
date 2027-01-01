use std::path::PathBuf;

use githunk_core::{CommitHistory, CommitPair, oid_hex};
use githunk_ui::state::repo_tab::{Comparison, RepoTab};
use gpui_kit::{App, Context, Entity};

use super::repo_shell::{expand_ancestors_for_commit_tree, expand_ancestors_for_working_tree};
use crate::shell::AppShell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DetachedContextMode {
    WorkingTree,
    Commit([u8; 20]),
    Comparison(Comparison),
}

pub(super) fn short_oid(oid: &[u8; 20]) -> String {
    let hex = oid_hex(oid);
    hex.chars().take(7).collect()
}

pub(crate) fn filter_detached_picker_commits(
    history: &CommitHistory,
    query: &str,
    max_items: usize,
) -> Vec<usize> {
    if query.trim().is_empty() {
        return (0..history.commits.len().min(max_items)).collect();
    }
    let mut matches = githunk_core::matching_commit_indexes(history, query);
    matches.truncate(max_items);
    matches
}

impl AppShell {
    pub(crate) fn detached_context_mode(&self, cx: &App) -> DetachedContextMode {
        let Some(tab) = self.active_tab() else {
            return DetachedContextMode::WorkingTree;
        };
        let tab_ref = tab.read(cx);
        if let Some(comparison) = tab_ref.comparison_target() {
            DetachedContextMode::Comparison(comparison)
        } else if let Some(oid) = tab_ref.selected_commit() {
            DetachedContextMode::Commit(oid)
        } else {
            DetachedContextMode::WorkingTree
        }
    }

    fn reset_detached_view_overlays(&mut self, cx: &mut Context<Self>) {
        self.reset_blame_view();
        self.reset_code_pointer_state();
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::DiffViewCleared, cx);
        self.file_tree_diff.file_history_range = None;
        self.file_tree_diff.file_history_expanded_oid = None;
    }

    fn remember_detached_preferred_path(&mut self, cx: &App) -> Option<PathBuf> {
        let current = self
            .active_tab()
            .and_then(|t| t.read(cx).active_diff_target())
            .map(|t| t.path().to_path_buf());
        if let Some(ctx) = self.detached_diff_host.as_mut() {
            ctx.pending_preferred_path = current.clone();
        }
        current
    }

    pub fn detached_switch_to_working_tree(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.reset_detached_view_overlays(cx);
        let preferred = self.remember_detached_preferred_path(cx);
        let chosen = tab.update(cx, |tab, cx| {
            tab.clear_commit_selection();
            let chosen = preferred
                .as_ref()
                .and_then(|p| tab.changes().iter().find(|c| c.path == *p))
                .or_else(|| tab.changes().first())
                .map(|c| (c.path.clone(), c.is_staged()));
            if let Some((path, staged)) = chosen.clone() {
                if staged {
                    tab.select_staged(path);
                } else {
                    tab.select(path);
                }
            }
            tab.error = None;
            cx.notify();
            chosen
        });
        if let Some((path, staged)) = chosen {
            expand_ancestors_for_working_tree(
                &mut self.file_tree_diff.expanded_tree_items,
                &path,
                staged,
            );
            if let Some(ctx) = self.detached_diff_host.as_mut() {
                ctx.pending_preferred_path = None;
            }
        }
        self.sync_file_tree(cx);
        self.sync_commit_file_tree(cx);
        self.load_active_diff(tab, cx);
        cx.notify();
    }

    pub fn detached_switch_to_commit(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.reset_detached_view_overlays(cx);
        self.remember_detached_preferred_path(cx);
        let has_cached_files = tab.update(cx, |tab, cx| {
            tab.select_commit_single(oid);
            tab.error = None;
            cx.notify();
            tab.commit_files(oid).is_some()
        });
        if has_cached_files {
            self.detached_auto_select_commit_file(tab, oid, cx);
        } else {
            self.load_commit_files(tab, oid, cx);
            self.sync_commit_file_tree(cx);
        }
        cx.notify();
    }

    pub(crate) fn detached_auto_select_commit_file(
        &mut self,
        tab: Entity<RepoTab>,
        oid: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        let matches_active = {
            let t = tab.read(cx);
            t.selected_commit() == Some(oid) && t.comparison_target().is_none()
        };
        if !matches_active {
            return;
        }
        let preferred = self
            .detached_diff_host
            .as_mut()
            .and_then(|ctx| ctx.pending_preferred_path.take());
        let chosen = tab.update(cx, |tab, cx| {
            let chosen = tab.commit_files(oid).and_then(|files| {
                preferred
                    .as_ref()
                    .and_then(|p| files.iter().find(|f| f.path == *p))
                    .or_else(|| files.first())
                    .map(|f| f.path.clone())
            });
            if let Some(path) = chosen.clone() {
                tab.select_commit_path(path);
                cx.notify();
            }
            chosen
        });
        if let Some(path) = chosen {
            expand_ancestors_for_commit_tree(&mut self.file_tree_diff.expanded_tree_items, &path);
        }
        self.sync_commit_file_tree(cx);
        if tab.read(cx).active_diff_target().is_some() {
            self.load_active_diff(tab, cx);
        }
        cx.notify();
    }

    pub fn detached_switch_to_comparison(
        &mut self,
        comparison: Comparison,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.reset_detached_view_overlays(cx);
        self.remember_detached_preferred_path(cx);
        let has_cached_files = tab.update(cx, |tab, cx| {
            match comparison {
                Comparison::Commits(pair) => tab.compare_commit_pair(pair.base, pair.target),
                Comparison::WorkingTree { oid } => tab.compare_commit_with_working_tree(oid),
            }
            tab.error = None;
            cx.notify();
            tab.comparison_files(comparison).is_some()
        });
        if has_cached_files {
            self.detached_auto_select_comparison_file(tab, comparison, cx);
        } else {
            self.load_comparison_files(tab, comparison, cx);
            self.sync_commit_file_tree(cx);
        }
        cx.notify();
    }

    pub(crate) fn detached_auto_select_comparison_file(
        &mut self,
        tab: Entity<RepoTab>,
        comparison: Comparison,
        cx: &mut Context<Self>,
    ) {
        if tab.read(cx).comparison_target() != Some(comparison) {
            return;
        }
        let preferred = self
            .detached_diff_host
            .as_mut()
            .and_then(|ctx| ctx.pending_preferred_path.take());
        let chosen = tab.update(cx, |tab, cx| {
            let chosen = tab.comparison_files(comparison).and_then(|files| {
                preferred
                    .as_ref()
                    .and_then(|p| files.iter().find(|f| f.path == *p))
                    .or_else(|| files.first())
                    .map(|f| f.path.clone())
            });
            if let Some(path) = chosen.clone() {
                tab.select_comparison_path(path);
                cx.notify();
            }
            chosen
        });
        if let Some(path) = chosen {
            expand_ancestors_for_commit_tree(&mut self.file_tree_diff.expanded_tree_items, &path);
        }
        self.sync_commit_file_tree(cx);
        if tab.read(cx).active_diff_target().is_some() {
            self.load_active_diff(tab, cx);
        }
        cx.notify();
    }

    /// Steps to an adjacent commit in the loaded history (`-1` = newer commit,
    /// `+1` = older commit) while in single-commit mode.
    pub fn detached_step_commit(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let DetachedContextMode::Commit(current_oid) = self.detached_context_mode(cx) else {
            return false;
        };
        let next_oid = self.active_tab().and_then(|tab| {
            let tab_ref = tab.read(cx);
            let history = tab_ref.history()?;
            let idx = history.commits.iter().position(|c| c.oid == current_oid)?;
            let next_idx = idx as isize + delta;
            if next_idx < 0 || (next_idx as usize) >= history.commits.len() {
                return None;
            }
            Some(history.commits[next_idx as usize].oid)
        });
        let Some(oid) = next_oid else {
            return false;
        };
        self.detached_switch_to_commit(oid, cx);
        true
    }

    /// Toggles into two-point comparison mode from single mode, or exits
    /// comparison mode back to a single commit / working tree.
    pub fn detached_toggle_compare_mode(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        match self.detached_context_mode(cx) {
            DetachedContextMode::WorkingTree => {
                let head_oid = {
                    let t = tab.read(cx);
                    t.history()
                        .and_then(|h| h.head.or_else(|| h.commits.first().map(|c| c.oid)))
                };
                if let Some(oid) = head_oid {
                    self.detached_switch_to_comparison(Comparison::WorkingTree { oid }, cx);
                }
            }
            DetachedContextMode::Commit(oid) => {
                let parent_oid = {
                    let t = tab.read(cx);
                    t.commit_by_oid(oid)
                        .and_then(|c| c.parents.first().copied())
                };
                let comparison = match parent_oid {
                    Some(base) => Comparison::Commits(CommitPair::new(base, oid)),
                    None => Comparison::WorkingTree { oid },
                };
                self.detached_switch_to_comparison(comparison, cx);
            }
            DetachedContextMode::Comparison(comparison) => match comparison {
                Comparison::Commits(pair) => self.detached_switch_to_commit(pair.target, cx),
                Comparison::WorkingTree { .. } => self.detached_switch_to_working_tree(cx),
            },
        }
    }

    pub fn detached_swap_comparison(&mut self, cx: &mut Context<Self>) {
        if let DetachedContextMode::Comparison(Comparison::Commits(pair)) =
            self.detached_context_mode(cx)
        {
            self.detached_switch_to_comparison(Comparison::Commits(pair.reversed()), cx);
        }
    }

    /// Kaleidoscope-style `A` (base) assignment:
    /// - In `A ↔ B` commit comparison: clicking `A` on the already-marked `A` or `B` swaps sides;
    ///   otherwise replaces `A` while keeping `B`.
    /// - In `A ↔ WorkingTree`: replaces `A` while keeping `WorkingTree` as `B`.
    /// - In single-commit view: compares `oid` (as `A`) against the current commit (as `B`),
    ///   or if clicking `A` on the current commit, compares it against the next newer commit or WorkingTree.
    /// - In WorkingTree view: compares `oid` (as `A`) against `WorkingTree` (as `B`).
    pub fn detached_assign_side_a(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        match self.detached_context_mode(cx) {
            DetachedContextMode::Comparison(Comparison::Commits(pair)) => {
                if pair.base == oid || pair.target == oid {
                    self.detached_swap_comparison(cx);
                } else {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(oid, pair.target)),
                        cx,
                    );
                }
            }
            DetachedContextMode::Comparison(Comparison::WorkingTree { .. }) => {
                self.detached_switch_to_comparison(Comparison::WorkingTree { oid }, cx);
            }
            DetachedContextMode::Commit(current_oid) => {
                if current_oid != oid {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(oid, current_oid)),
                        cx,
                    );
                } else {
                    let newer_oid = tab.read(cx).history().and_then(|h| {
                        let idx = h.commits.iter().position(|c| c.oid == oid)?;
                        idx.checked_sub(1).map(|i| h.commits[i].oid)
                    });
                    let comparison = match newer_oid {
                        Some(target) => Comparison::Commits(CommitPair::new(oid, target)),
                        None => Comparison::WorkingTree { oid },
                    };
                    self.detached_switch_to_comparison(comparison, cx);
                }
            }
            DetachedContextMode::WorkingTree => {
                self.detached_switch_to_comparison(Comparison::WorkingTree { oid }, cx);
            }
        }
    }

    /// Kaleidoscope-style `B` (target) assignment:
    /// - In `A ↔ B` commit comparison: clicking `B` on the already-marked `A` or `B` swaps sides;
    ///   otherwise replaces `B` while keeping `A`.
    /// - In `A ↔ WorkingTree`: if `oid == A`, exits to single commit `oid`; otherwise compares `A → oid`.
    /// - In single-commit view: compares the current commit (as `A`) against `oid` (as `B`),
    ///   or if clicking `B` on the current commit, compares its parent (as `A`) against `oid` (as `B`).
    /// - In WorkingTree view: compares `oid`'s parent (as `A`) against `oid` (as `B`).
    pub fn detached_assign_side_b(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        match self.detached_context_mode(cx) {
            DetachedContextMode::Comparison(Comparison::Commits(pair)) => {
                if pair.target == oid || pair.base == oid {
                    self.detached_swap_comparison(cx);
                } else {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(pair.base, oid)),
                        cx,
                    );
                }
            }
            DetachedContextMode::Comparison(Comparison::WorkingTree { oid: base }) => {
                if base == oid {
                    self.detached_switch_to_commit(oid, cx);
                } else {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(base, oid)),
                        cx,
                    );
                }
            }
            DetachedContextMode::Commit(current_oid) => {
                if current_oid != oid {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(current_oid, oid)),
                        cx,
                    );
                } else {
                    let parent_oid = {
                        let t = tab.read(cx);
                        t.commit_by_oid(oid)
                            .and_then(|c| c.parents.first().copied())
                            .or_else(|| {
                                let h = t.history()?;
                                let idx = h.commits.iter().position(|c| c.oid == oid)?;
                                h.commits.get(idx + 1).map(|c| c.oid)
                            })
                    };
                    if let Some(base) = parent_oid {
                        self.detached_switch_to_comparison(
                            Comparison::Commits(CommitPair::new(base, oid)),
                            cx,
                        );
                    }
                }
            }
            DetachedContextMode::WorkingTree => {
                let parent_oid = {
                    let t = tab.read(cx);
                    t.commit_by_oid(oid)
                        .and_then(|c| c.parents.first().copied())
                        .or_else(|| {
                            let h = t.history()?;
                            let idx = h.commits.iter().position(|c| c.oid == oid)?;
                            h.commits.get(idx + 1).map(|c| c.oid)
                        })
                };
                if let Some(base) = parent_oid {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(base, oid)),
                        cx,
                    );
                } else {
                    self.detached_switch_to_commit(oid, cx);
                }
            }
        }
    }

    /// Assigns Working Tree as side `B` (target), comparing the current base
    /// commit (or HEAD) against local changes.
    pub fn detached_assign_working_tree_as_b(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let base_oid = match self.detached_context_mode(cx) {
            DetachedContextMode::Comparison(Comparison::Commits(pair)) => Some(pair.base),
            DetachedContextMode::Comparison(Comparison::WorkingTree { .. }) => {
                self.detached_switch_to_working_tree(cx);
                return;
            }
            DetachedContextMode::Commit(oid) => Some(oid),
            DetachedContextMode::WorkingTree => {
                let t = tab.read(cx);
                t.history()
                    .and_then(|h| h.head.or_else(|| h.commits.first().map(|c| c.oid)))
            }
        };
        if let Some(oid) = base_oid {
            self.detached_switch_to_comparison(Comparison::WorkingTree { oid }, cx);
        }
    }

    /// Fork-style `Cmd/Ctrl + click` on a commit row: compares the currently
    /// selected commit (or base) with the clicked commit, automatically ordering
    /// older → newer when both appear in loaded history.
    pub fn detached_cmd_click_commit(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let anchor_oid = match self.detached_context_mode(cx) {
            DetachedContextMode::Commit(cur) if cur != oid => Some(cur),
            DetachedContextMode::Comparison(Comparison::Commits(pair)) if pair.base != oid => {
                Some(pair.base)
            }
            DetachedContextMode::Comparison(Comparison::WorkingTree { oid: base })
                if base != oid =>
            {
                Some(base)
            }
            DetachedContextMode::WorkingTree => {
                self.detached_switch_to_comparison(Comparison::WorkingTree { oid }, cx);
                return;
            }
            _ => None,
        };
        let Some(anchor) = anchor_oid else {
            self.detached_switch_to_commit(oid, cx);
            return;
        };
        let pair = {
            let tab_ref = tab.read(cx);
            let ordered = tab_ref.history().and_then(|h| {
                let a_idx = h.commits.iter().position(|c| c.oid == anchor)?;
                let b_idx = h.commits.iter().position(|c| c.oid == oid)?;
                // History is newest-first (smaller index = newer), so older has larger index.
                if a_idx > b_idx {
                    Some(CommitPair::new(anchor, oid))
                } else {
                    Some(CommitPair::new(oid, anchor))
                }
            });
            ordered.unwrap_or_else(|| CommitPair::new(anchor, oid))
        };
        self.detached_switch_to_comparison(Comparison::Commits(pair), cx);
    }

    /// Concise, human-readable context summary shown in the detached window's
    /// TitleBar (includes commit subject rather than just a bare 7-char hash).
    pub(crate) fn detached_titlebar_context_summary(&self, cx: &App) -> String {
        let Some(tab) = self.active_tab() else {
            return t!("diff.context_working_tree").to_string();
        };
        let tab_ref = tab.read(cx);
        match self.detached_context_mode(cx) {
            DetachedContextMode::WorkingTree => t!("diff.context_working_tree").to_string(),
            DetachedContextMode::Commit(oid) => {
                let short = short_oid(&oid);
                if let Some(commit) = tab_ref.commit_by_oid(oid) {
                    format!("{short} · {}", commit.subject.as_str())
                } else {
                    short
                }
            }
            DetachedContextMode::Comparison(Comparison::Commits(pair)) => {
                format!("{} → {}", short_oid(&pair.base), short_oid(&pair.target))
            }
            DetachedContextMode::Comparison(Comparison::WorkingTree { oid }) => {
                format!("{} → {}", short_oid(&oid), t!("diff.context_working_tree"))
            }
        }
    }
}
