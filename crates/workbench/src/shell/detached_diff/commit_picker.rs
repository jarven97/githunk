use std::path::PathBuf;

use githunk_core::{CommitPair, oid_hex};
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
                    t.snapshot
                        .as_ref()
                        .and_then(|s| s.head)
                        .or_else(|| t.history().and_then(|h| h.head))
                        .or_else(|| t.history().and_then(|h| h.commits.first().map(|c| c.oid)))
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

    fn detached_head_oid(&self, cx: &App) -> Option<[u8; 20]> {
        self.active_tab().and_then(|tab| {
            let t = tab.read(cx);
            t.snapshot
                .as_ref()
                .and_then(|s| s.head)
                .or_else(|| t.history().and_then(|h| h.head))
        })
    }

    /// Base (left) Select chose "Parent commit (auto)".
    /// - If Target is a commit, switches to single-commit diff for that target.
    /// - If Target is Working Tree, switches to native Working Tree diff.
    pub fn detached_select_base_auto_parent(&mut self, cx: &mut Context<Self>) {
        match self.detached_context_mode(cx) {
            DetachedContextMode::WorkingTree | DetachedContextMode::Commit(_) => {}
            DetachedContextMode::Comparison(Comparison::Commits(pair)) => {
                self.detached_switch_to_commit(pair.target, cx);
            }
            DetachedContextMode::Comparison(Comparison::WorkingTree { .. }) => {
                self.detached_switch_to_working_tree(cx);
            }
        }
    }

    /// Base (left) Select chose a concrete revision (HEAD, branch, tag, or commit).
    pub fn detached_select_base_oid(&mut self, base_oid: [u8; 20], cx: &mut Context<Self>) {
        let head_oid = self.detached_head_oid(cx);
        match self.detached_context_mode(cx) {
            DetachedContextMode::WorkingTree => {
                if head_oid == Some(base_oid) {
                    return;
                }
                self.detached_switch_to_comparison(Comparison::WorkingTree { oid: base_oid }, cx);
            }
            DetachedContextMode::Comparison(Comparison::WorkingTree { .. }) => {
                if head_oid == Some(base_oid) {
                    self.detached_switch_to_working_tree(cx);
                } else {
                    self.detached_switch_to_comparison(
                        Comparison::WorkingTree { oid: base_oid },
                        cx,
                    );
                }
            }
            DetachedContextMode::Commit(target_oid) => {
                if base_oid == target_oid {
                    return;
                }
                self.detached_switch_to_comparison(
                    Comparison::Commits(CommitPair::new(base_oid, target_oid)),
                    cx,
                );
            }
            DetachedContextMode::Comparison(Comparison::Commits(pair)) => {
                if base_oid == pair.base {
                    return;
                }
                if base_oid == pair.target {
                    self.detached_swap_comparison(cx);
                } else {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(base_oid, pair.target)),
                        cx,
                    );
                }
            }
        }
    }

    /// Target (right) Select chose "Working Tree".
    pub fn detached_select_target_working_tree(&mut self, cx: &mut Context<Self>) {
        let head_oid = self.detached_head_oid(cx);
        match self.detached_context_mode(cx) {
            DetachedContextMode::WorkingTree => {}
            DetachedContextMode::Commit(_) => {
                self.detached_switch_to_working_tree(cx);
            }
            DetachedContextMode::Comparison(Comparison::WorkingTree { .. }) => {}
            DetachedContextMode::Comparison(Comparison::Commits(pair)) => {
                if head_oid == Some(pair.base) {
                    self.detached_switch_to_working_tree(cx);
                } else {
                    self.detached_switch_to_comparison(
                        Comparison::WorkingTree { oid: pair.base },
                        cx,
                    );
                }
            }
        }
    }

    /// Target (right) Select chose a concrete revision (HEAD, branch, tag, or commit).
    pub fn detached_select_target_oid(&mut self, target_oid: [u8; 20], cx: &mut Context<Self>) {
        match self.detached_context_mode(cx) {
            DetachedContextMode::WorkingTree | DetachedContextMode::Commit(_) => {
                self.detached_switch_to_commit(target_oid, cx);
            }
            DetachedContextMode::Comparison(Comparison::WorkingTree { oid: base }) => {
                if target_oid == base {
                    self.detached_switch_to_commit(target_oid, cx);
                } else {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(base, target_oid)),
                        cx,
                    );
                }
            }
            DetachedContextMode::Comparison(Comparison::Commits(pair)) => {
                if target_oid == pair.target {
                    return;
                }
                if target_oid == pair.base {
                    self.detached_swap_comparison(cx);
                } else {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(pair.base, target_oid)),
                        cx,
                    );
                }
            }
        }
    }

    /// Concise, human-readable context summary for tests and accessibility.
    #[cfg_attr(not(test), allow(dead_code))]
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
