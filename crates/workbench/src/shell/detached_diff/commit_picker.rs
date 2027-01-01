use std::path::PathBuf;

use githunk_core::{CommitHistory, CommitPair, oid_hex};
use githunk_ui::state::repo_tab::{Comparison, RepoTab};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Context, Entity, FontWeight, div, px, rems};

use super::repo_shell::{expand_ancestors_for_commit_tree, expand_ancestors_for_working_tree};
use crate::shell::AppShell;

const MAX_PICKER_COMMITS: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DetachedContextMode {
    WorkingTree,
    Commit([u8; 20]),
    Comparison(Comparison),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DetachedPickerSlot {
    Single,
    CompareBase,
    CompareTarget,
}

fn short_oid(oid: &[u8; 20]) -> String {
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

    fn detached_apply_picker_working_tree(
        &mut self,
        slot: DetachedPickerSlot,
        cx: &mut Context<Self>,
    ) {
        match slot {
            DetachedPickerSlot::Single => self.detached_switch_to_working_tree(cx),
            DetachedPickerSlot::CompareTarget => {
                let base_oid = match self.detached_context_mode(cx) {
                    DetachedContextMode::Comparison(Comparison::Commits(pair)) => Some(pair.base),
                    DetachedContextMode::Comparison(Comparison::WorkingTree { oid }) => Some(oid),
                    DetachedContextMode::Commit(oid) => Some(oid),
                    DetachedContextMode::WorkingTree => None,
                };
                if let Some(oid) = base_oid {
                    self.detached_switch_to_comparison(Comparison::WorkingTree { oid }, cx);
                }
            }
            DetachedPickerSlot::CompareBase => {}
        }
    }

    fn detached_apply_picker_commit(
        &mut self,
        slot: DetachedPickerSlot,
        oid: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        match slot {
            DetachedPickerSlot::Single => self.detached_switch_to_commit(oid, cx),
            DetachedPickerSlot::CompareBase => match self.detached_context_mode(cx) {
                DetachedContextMode::Comparison(Comparison::Commits(pair)) => {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(oid, pair.target)),
                        cx,
                    );
                }
                DetachedContextMode::Comparison(Comparison::WorkingTree { .. }) => {
                    self.detached_switch_to_comparison(Comparison::WorkingTree { oid }, cx);
                }
                _ => self.detached_switch_to_commit(oid, cx),
            },
            DetachedPickerSlot::CompareTarget => match self.detached_context_mode(cx) {
                DetachedContextMode::Comparison(Comparison::Commits(pair)) => {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(pair.base, oid)),
                        cx,
                    );
                }
                DetachedContextMode::Comparison(Comparison::WorkingTree { oid: base }) => {
                    self.detached_switch_to_comparison(
                        Comparison::Commits(CommitPair::new(base, oid)),
                        cx,
                    );
                }
                _ => self.detached_switch_to_commit(oid, cx),
            },
        }
    }

    fn commit_trigger_label(tab: &RepoTab, oid: [u8; 20]) -> String {
        let short = short_oid(&oid);
        if let Some(commit) = tab.commit_by_oid(oid)
            && let Some(first_ref) = commit.refs.iter().next()
        {
            return format!("{short} · {first_ref}");
        }
        short
    }

    fn render_picker_popover(
        &self,
        id: &'static str,
        slot: DetachedPickerSlot,
        trigger: Button,
        tab: Entity<RepoTab>,
        search_input: Entity<InputState>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let app_weak = cx.weak_entity();
        let active_mode = self.detached_context_mode(cx);
        let selected_oid = match (slot, active_mode) {
            (DetachedPickerSlot::Single, DetachedContextMode::Commit(oid)) => Some(oid),
            (
                DetachedPickerSlot::CompareBase,
                DetachedContextMode::Comparison(Comparison::Commits(pair)),
            ) => Some(pair.base),
            (
                DetachedPickerSlot::CompareBase,
                DetachedContextMode::Comparison(Comparison::WorkingTree { oid }),
            ) => Some(oid),
            (
                DetachedPickerSlot::CompareTarget,
                DetachedContextMode::Comparison(Comparison::Commits(pair)),
            ) => Some(pair.target),
            _ => None,
        };
        let working_tree_selected = match (slot, active_mode) {
            (DetachedPickerSlot::Single, DetachedContextMode::WorkingTree) => true,
            (
                DetachedPickerSlot::CompareTarget,
                DetachedContextMode::Comparison(Comparison::WorkingTree { .. }),
            ) => true,
            _ => false,
        };
        let allow_working_tree = !matches!(slot, DetachedPickerSlot::CompareBase);

        Popover::new(id)
            .anchor(Anchor::TopLeft)
            .trigger(trigger)
            .content(move |_popover_state, _window, cx| {
                let colors = cx.theme().colors;
                let mono_font = cx.theme().mono_font_family.clone();
                let popover_entity = cx.entity();
                let query = search_input.read(cx).value().to_string();
                let (history, worktree_change_count) = {
                    let tab_ref = tab.read(cx);
                    (tab_ref.history().cloned(), tab_ref.changes().len())
                };
                let matching_indices: Vec<usize> = history
                    .as_ref()
                    .map(|h| filter_detached_picker_commits(h, &query, MAX_PICKER_COMMITS))
                    .unwrap_or_default();

                let header_label = match slot {
                    DetachedPickerSlot::Single => t!("diff.switcher_title").to_string(),
                    DetachedPickerSlot::CompareBase => t!("diff.switcher_pick_base").to_string(),
                    DetachedPickerSlot::CompareTarget => t!("diff.switcher_pick_target").to_string(),
                };

                let search_for_clear = search_input.clone();
                let app_for_wt = app_weak.clone();
                let popover_for_wt = popover_entity.clone();

                v_flex()
                    .w(rems(28.0))
                    .gap_2()
                    .p_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(header_label),
                    )
                    .child(
                        Input::new(&search_input)
                            .xsmall()
                            .cleanable(true),
                    )
                    .when(allow_working_tree, |panel| {
                        panel.child(
                            div()
                                .id("detached-picker-working-tree")
                                .w_full()
                                .px_2()
                                .py_1p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .when(working_tree_selected, |row| row.bg(colors.list_active))
                                .hover(|s| s.bg(colors.list_hover))
                                .on_click(move |_, window, cx| {
                                    search_for_clear.update(cx, |s, cx| s.set_value("", window, cx));
                                    let _ = app_for_wt.update(cx, |app, cx| {
                                        app.detached_apply_picker_working_tree(slot, cx);
                                    });
                                    popover_for_wt.update(cx, |s, cx| s.dismiss(window, cx));
                                })
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .min_w_0()
                                        .child(
                                            Icon::new(AssetIconName::FolderGit2)
                                                .size_3p5()
                                                .text_color(colors.primary),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(colors.foreground)
                                                .child(t!("diff.context_working_tree").to_string()),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .flex_shrink_0()
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .bg(colors.secondary)
                                                .text_xs()
                                                .text_color(colors.muted_foreground)
                                                .child(format!("{worktree_change_count}")),
                                        )
                                        .when(working_tree_selected, |el| {
                                            el.child(
                                                Icon::new(AssetIconName::Check)
                                                    .size_3()
                                                    .text_color(colors.primary),
                                            )
                                        }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("detached-picker-commit-list")
                            .w_full()
                            .max_h(px(340.0))
                            .overflow_y_scrollbar()
                            .border_t_1()
                            .border_color(colors.border)
                            .pt_1()
                            .child(if let Some(history) = history {
                                if matching_indices.is_empty() {
                                    div()
                                        .px_2()
                                        .py_4()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(t!("diff.switcher_empty").to_string())
                                        .into_any_element()
                                } else {
                                    v_flex()
                                        .w_full()
                                        .gap_0p5()
                                        .children(matching_indices.into_iter().map(|idx| {
                                            let commit = &history.commits[idx];
                                            let oid = commit.oid;
                                            let short = short_oid(&oid);
                                            let subject = commit.subject.as_str().to_owned();
                                            let author = commit.author_name().to_owned();
                                            let refs: Vec<String> = commit
                                                .refs
                                                .iter()
                                                .take(2)
                                                .map(|r| r.as_str().to_owned())
                                                .collect();
                                            let is_selected = selected_oid == Some(oid);
                                            let app_for_row = app_weak.clone();
                                            let search_for_row = search_input.clone();
                                            let popover_for_row = popover_entity.clone();

                                            div()
                                                .id(("detached-picker-commit", idx))
                                                .w_full()
                                                .px_2()
                                                .py_1()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .when(is_selected, |row| row.bg(colors.list_active))
                                                .hover(|s| s.bg(colors.list_hover))
                                                .on_click(move |_, window, cx| {
                                                    search_for_row.update(cx, |s, cx| {
                                                        s.set_value("", window, cx);
                                                    });
                                                    let _ = app_for_row.update(cx, |app, cx| {
                                                        app.detached_apply_picker_commit(
                                                            slot, oid, cx,
                                                        );
                                                    });
                                                    popover_for_row.update(cx, |s, cx| {
                                                        s.dismiss(window, cx);
                                                    });
                                                })
                                                .child(
                                                    v_flex()
                                                        .w_full()
                                                        .gap_0p5()
                                                        .child(
                                                            h_flex()
                                                                .w_full()
                                                                .items_center()
                                                                .justify_between()
                                                                .gap_1p5()
                                                                .child(
                                                                    h_flex()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .items_center()
                                                                        .gap_1p5()
                                                                        .child(
                                                                            div()
                                                                                .text_xs()
                                                                                .font_family(mono_font.clone())
                                                                                .text_color(
                                                                                    colors
                                                                                        .muted_foreground,
                                                                                )
                                                                                .flex_shrink_0()
                                                                                .child(short),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .flex_1()
                                                                                .min_w_0()
                                                                                .text_xs()
                                                                                .text_color(
                                                                                    colors
                                                                                        .foreground,
                                                                                )
                                                                                .truncate()
                                                                                .child(subject),
                                                                        ),
                                                                )
                                                                .when(is_selected, |el| {
                                                                    el.child(
                                                                        Icon::new(
                                                                            AssetIconName::Check,
                                                                        )
                                                                        .size_3()
                                                                        .text_color(colors.primary),
                                                                    )
                                                                }),
                                                        )
                                                        .child(
                                                            h_flex()
                                                                .w_full()
                                                                .items_center()
                                                                .gap_1()
                                                                .overflow_hidden()
                                                                .children(refs.into_iter().map(
                                                                    |r| {
                                                                        div()
                                                                            .px_1()
                                                                            .rounded_sm()
                                                                            .bg(colors
                                                                                .primary
                                                                                .opacity(0.16))
                                                                            .text_xs()
                                                                            .text_color(
                                                                                colors.primary,
                                                                            )
                                                                            .child(r)
                                                                    },
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .text_color(
                                                                            colors.muted_foreground,
                                                                        )
                                                                        .truncate()
                                                                        .child(author),
                                                                ),
                                                        ),
                                                )
                                        }))
                                        .into_any_element()
                                }
                            } else {
                                div()
                                    .px_2()
                                    .py_4()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(t!("diff.switcher_no_history").to_string())
                                    .into_any_element()
                            }),
                    )
            })
            .into_any_element()
    }

    pub(crate) fn render_detached_context_switcher(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let Some(ctx) = self.detached_diff_host.as_ref() else {
            return div().into_any_element();
        };
        let search_input = ctx.picker_search_input.clone();
        let mode = self.detached_context_mode(cx);
        let (has_commits, can_step_newer, can_step_older, single_label, base_label, target_label) = {
            let tab_ref = tab.read(cx);
            let history = tab_ref.history();
            let commit_count = history.map_or(0, |h| h.commits.len());
            let (newer, older) = match (mode, history) {
                (DetachedContextMode::Commit(oid), Some(h)) => h
                    .commits
                    .iter()
                    .position(|c| c.oid == oid)
                    .map(|idx| (idx > 0, idx + 1 < h.commits.len()))
                    .unwrap_or((false, false)),
                _ => (false, false),
            };
            let single = match mode {
                DetachedContextMode::WorkingTree => t!("diff.context_working_tree").to_string(),
                DetachedContextMode::Commit(oid) => Self::commit_trigger_label(tab_ref, oid),
                DetachedContextMode::Comparison(_) => String::new(),
            };
            let (base, target) = match mode {
                DetachedContextMode::Comparison(Comparison::Commits(pair)) => (
                    Self::commit_trigger_label(tab_ref, pair.base),
                    Self::commit_trigger_label(tab_ref, pair.target),
                ),
                DetachedContextMode::Comparison(Comparison::WorkingTree { oid }) => (
                    Self::commit_trigger_label(tab_ref, oid),
                    t!("diff.context_working_tree").to_string(),
                ),
                _ => (String::new(), String::new()),
            };
            (commit_count > 0, newer, older, single, base, target)
        };

        match mode {
            DetachedContextMode::WorkingTree | DetachedContextMode::Commit(_) => {
                let is_commit = matches!(mode, DetachedContextMode::Commit(_));
                let trigger = Button::new("detached-context-switcher-trigger")
                    .secondary()
                    .xsmall()
                    .icon(
                        Icon::new(if is_commit {
                            AssetIconName::GitCommitHorizontal
                        } else {
                            AssetIconName::FolderGit2
                        })
                        .size_3(),
                    )
                    .label(single_label)
                    .tooltip(t!("diff.switcher_tooltip").to_string());

                let picker = self.render_picker_popover(
                    "detached-context-switcher-popover",
                    DetachedPickerSlot::Single,
                    trigger,
                    tab,
                    search_input,
                    cx,
                );

                h_flex()
                    .items_center()
                    .gap_0p5()
                    .flex_shrink_0()
                    .when(is_commit && has_commits, |row| {
                        row.child(
                            Button::new("detached-prev-commit")
                                .icon(Icon::new(AssetIconName::ChevronLeft).size_3())
                                .tooltip(t!("diff.switcher_newer_commit").to_string())
                                .xsmall()
                                .ghost()
                                .disabled(!can_step_newer)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.detached_step_commit(-1, cx);
                                })),
                        )
                    })
                    .child(picker)
                    .when(is_commit && has_commits, |row| {
                        row.child(
                            Button::new("detached-next-commit")
                                .icon(Icon::new(AssetIconName::ChevronRight).size_3())
                                .tooltip(t!("diff.switcher_older_commit").to_string())
                                .xsmall()
                                .ghost()
                                .disabled(!can_step_older)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.detached_step_commit(1, cx);
                                })),
                        )
                    })
                    .when(has_commits, |row| {
                        row.child(
                            Button::new("detached-enter-compare")
                                .icon(Icon::new(AssetIconName::GitCompare).size_3())
                                .tooltip(t!("diff.switcher_enter_compare").to_string())
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.detached_toggle_compare_mode(cx);
                                })),
                        )
                    })
                    .into_any_element()
            }
            DetachedContextMode::Comparison(comparison) => {
                let can_swap = matches!(comparison, Comparison::Commits(_));
                let base_trigger = Button::new("detached-compare-base-trigger")
                    .secondary()
                    .xsmall()
                    .icon(Icon::new(AssetIconName::GitCommitHorizontal).size_3())
                    .label(base_label)
                    .tooltip(t!("diff.switcher_pick_base").to_string());
                let target_trigger = Button::new("detached-compare-target-trigger")
                    .secondary()
                    .xsmall()
                    .icon(
                        Icon::new(if matches!(comparison, Comparison::WorkingTree { .. }) {
                            AssetIconName::FolderGit2
                        } else {
                            AssetIconName::GitCommitHorizontal
                        })
                        .size_3(),
                    )
                    .label(target_label)
                    .tooltip(t!("diff.switcher_pick_target").to_string());

                let base_picker = self.render_picker_popover(
                    "detached-compare-base-popover",
                    DetachedPickerSlot::CompareBase,
                    base_trigger,
                    tab.clone(),
                    search_input.clone(),
                    cx,
                );
                let target_picker = self.render_picker_popover(
                    "detached-compare-target-popover",
                    DetachedPickerSlot::CompareTarget,
                    target_trigger,
                    tab,
                    search_input,
                    cx,
                );

                h_flex()
                    .items_center()
                    .gap_0p5()
                    .flex_shrink_0()
                    .child(base_picker)
                    .child(
                        Button::new("detached-swap-comparison")
                            .icon(Icon::new(AssetIconName::ArrowLeftRight).size_3())
                            .tooltip(t!("commit_detail.swap_comparison").to_string())
                            .xsmall()
                            .ghost()
                            .disabled(!can_swap)
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.detached_swap_comparison(cx);
                            })),
                    )
                    .child(target_picker)
                    .child(
                        Button::new("detached-exit-compare")
                            .icon(Icon::new(AssetIconName::Close).size_3())
                            .tooltip(t!("diff.switcher_exit_compare").to_string())
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.detached_toggle_compare_mode(cx);
                            })),
                    )
                    .into_any_element()
            }
        }
    }
}
