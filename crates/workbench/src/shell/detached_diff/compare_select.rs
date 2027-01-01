use std::collections::HashMap;
use std::rc::Rc;

use githunk_core::{CommitHistory, RepoSnapshot, oid_hex};
use githunk_ui::state::repo_tab::Comparison;
use gpui_kit::*;

use super::commit_picker::{DetachedContextMode, short_oid};
use crate::shell::AppShell;

const MAX_LOCAL_BRANCH_RESULTS: usize = 40;
const MAX_REMOTE_BRANCH_RESULTS: usize = 30;
const MAX_TAG_RESULTS: usize = 25;
const MAX_COMMIT_RESULTS: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareSelectSide {
    Base,
    Target,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompareSelectRow {
    SectionHeader {
        title: SharedString,
        count: usize,
    },
    AutoParent {
        parent_short: Option<SharedString>,
        selected: bool,
    },
    WorkingTree {
        change_count: usize,
        selected: bool,
    },
    Head {
        branch: SharedString,
        oid: [u8; 20],
        short_oid: SharedString,
        selected: bool,
    },
    Branch {
        name: SharedString,
        oid: [u8; 20],
        short_oid: SharedString,
        is_current: bool,
        is_remote: bool,
        selected: bool,
    },
    Tag {
        name: SharedString,
        oid: [u8; 20],
        short_oid: SharedString,
        selected: bool,
    },
    Commit {
        oid: [u8; 20],
        short_oid: SharedString,
        subject: SharedString,
        author: SharedString,
        primary_ref: Option<SharedString>,
        selected: bool,
    },
}

impl CompareSelectRow {
    pub fn is_selectable(&self) -> bool {
        !matches!(self, Self::SectionHeader { .. })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CompareSelectCache {
    pub(crate) side: CompareSelectSide,
    pub(crate) query: String,
    pub(crate) refs_fingerprint: u64,
    pub(crate) commit_count: usize,
    pub(crate) head_oid: Option<[u8; 20]>,
    pub(crate) working_tree_changes: usize,
    pub(crate) active_mode: DetachedContextMode,
    pub(crate) rows: Rc<Vec<CompareSelectRow>>,
}

#[inline]
fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    let hb = haystack.as_bytes();
    let nb = needle_lower.as_bytes();
    if nb.len() > hb.len() {
        return false;
    }
    hb.windows(nb.len()).any(|win| {
        win.iter()
            .zip(nb)
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
    })
}

#[inline]
fn oid_starts_with_hex(oid: &[u8; 20], hex_lower: &[u8]) -> bool {
    if hex_lower.is_empty() || hex_lower.len() > 40 {
        return false;
    }
    oid.iter()
        .flat_map(|byte| {
            [
                githunk_util::hex::hex_digit_lower(byte >> 4),
                githunk_util::hex::hex_digit_lower(byte & 0xf),
            ]
        })
        .zip(hex_lower.iter())
        .all(|(a, b)| a == *b)
}

/// Builds a flat, capped, grouped row list for the Base or Target searchable
/// select dropdown. Designed for large repositories: exits each group early as
/// soon as its result cap is reached, with zero full-history allocations.
pub(crate) fn build_compare_select_rows(
    side: CompareSelectSide,
    snapshot: Option<&RepoSnapshot>,
    history: Option<&CommitHistory>,
    active_mode: DetachedContextMode,
    query: &str,
) -> Vec<CompareSelectRow> {
    let trimmed = query.trim();
    let query_lower = trimmed.to_ascii_lowercase();
    let is_searching = !query_lower.is_empty();
    let hex_query: Option<&[u8]> = (is_searching
        && query_lower.len() <= 40
        && query_lower.bytes().all(|b| b.is_ascii_hexdigit()))
    .then_some(query_lower.as_bytes());

    let head_oid = snapshot
        .and_then(|s| s.head)
        .or_else(|| history.and_then(|h| h.head));
    let current_branch = snapshot.map(|s| s.branch.as_str()).unwrap_or("");
    let working_tree_changes = snapshot.map(|s| s.changes.len()).unwrap_or(0);

    let active_side_oid = match (side, active_mode) {
        (CompareSelectSide::Base, DetachedContextMode::WorkingTree) => head_oid,
        (CompareSelectSide::Base, DetachedContextMode::Commit(_)) => None,
        (CompareSelectSide::Base, DetachedContextMode::Comparison(Comparison::Commits(p))) => {
            Some(p.base)
        }
        (
            CompareSelectSide::Base,
            DetachedContextMode::Comparison(Comparison::WorkingTree { oid }),
        ) => Some(oid),
        (CompareSelectSide::Target, DetachedContextMode::WorkingTree) => None,
        (CompareSelectSide::Target, DetachedContextMode::Commit(oid)) => Some(oid),
        (CompareSelectSide::Target, DetachedContextMode::Comparison(Comparison::Commits(p))) => {
            Some(p.target)
        }
        (
            CompareSelectSide::Target,
            DetachedContextMode::Comparison(Comparison::WorkingTree { .. }),
        ) => None,
    };

    let mut rows = Vec::with_capacity(64);

    // 1. Quick group
    let mut quick_items = Vec::new();
    match side {
        CompareSelectSide::Base => {
            let show_auto_parent = !is_searching
                || contains_ascii_case_insensitive("parent", &query_lower)
                || contains_ascii_case_insensitive("父提交", &query_lower)
                || contains_ascii_case_insensitive("auto", &query_lower);
            if show_auto_parent {
                let target_oid = match active_mode {
                    DetachedContextMode::Commit(oid) => Some(oid),
                    DetachedContextMode::Comparison(Comparison::Commits(p)) => Some(p.target),
                    _ => None,
                };
                let parent_short = target_oid.and_then(|oid| {
                    history.and_then(|h| {
                        h.commits
                            .iter()
                            .find(|c| c.oid == oid)
                            .and_then(|c| c.parents.first())
                            .map(|p| SharedString::from(short_oid(p)))
                    })
                });
                quick_items.push(CompareSelectRow::AutoParent {
                    parent_short,
                    selected: matches!(active_mode, DetachedContextMode::Commit(_)),
                });
            }
            if let Some(h_oid) = head_oid {
                let matches_head = !is_searching
                    || contains_ascii_case_insensitive("head", &query_lower)
                    || (!current_branch.is_empty()
                        && contains_ascii_case_insensitive(current_branch, &query_lower))
                    || hex_query.is_some_and(|hex| oid_starts_with_hex(&h_oid, hex));
                if matches_head {
                    quick_items.push(CompareSelectRow::Head {
                        branch: SharedString::from(current_branch.to_owned()),
                        oid: h_oid,
                        short_oid: SharedString::from(short_oid(&h_oid)),
                        selected: matches!(active_mode, DetachedContextMode::WorkingTree)
                            || active_side_oid == Some(h_oid),
                    });
                }
            }
        }
        CompareSelectSide::Target => {
            let matches_wt = !is_searching
                || contains_ascii_case_insensitive("working tree", &query_lower)
                || contains_ascii_case_insensitive("worktree", &query_lower)
                || contains_ascii_case_insensitive("工作区", &query_lower);
            if matches_wt {
                quick_items.push(CompareSelectRow::WorkingTree {
                    change_count: working_tree_changes,
                    selected: matches!(
                        active_mode,
                        DetachedContextMode::WorkingTree
                            | DetachedContextMode::Comparison(Comparison::WorkingTree { .. })
                    ),
                });
            }
        }
    }
    if !quick_items.is_empty() {
        rows.push(CompareSelectRow::SectionHeader {
            title: SharedString::from(t!("diff.compare_group_quick").to_string()),
            count: quick_items.len(),
        });
        rows.extend(quick_items);
    }

    // Build O(1) tip lookup maps once per rebuild (only when snapshot exists).
    if let Some(snap) = snapshot {
        let branch_tip_map: HashMap<&str, [u8; 20]> = snap
            .branch_tips
            .iter()
            .map(|(name, oid)| (name.as_ref(), *oid))
            .collect();

        // 2. Local Branches (current branch first)
        let mut local_items = Vec::new();
        for branch in &snap.branches {
            if local_items.len() >= MAX_LOCAL_BRANCH_RESULTS {
                break;
            }
            let Some(&oid) = branch_tip_map.get(branch.as_ref()) else {
                continue;
            };
            let matches = !is_searching
                || contains_ascii_case_insensitive(branch.as_ref(), &query_lower)
                || hex_query.is_some_and(|hex| oid_starts_with_hex(&oid, hex));
            if !matches {
                continue;
            }
            let is_current = branch.as_ref() == current_branch;
            let row = CompareSelectRow::Branch {
                name: SharedString::from(branch.as_ref().to_owned()),
                oid,
                short_oid: SharedString::from(short_oid(&oid)),
                is_current,
                is_remote: false,
                selected: active_side_oid == Some(oid),
            };
            if is_current {
                local_items.insert(0, row);
            } else {
                local_items.push(row);
            }
        }
        if !local_items.is_empty() {
            rows.push(CompareSelectRow::SectionHeader {
                title: SharedString::from(t!("diff.compare_group_branches").to_string()),
                count: local_items.len(),
            });
            rows.extend(local_items);
        }

        // 3. Remote Branches
        let mut remote_items = Vec::new();
        for branch in &snap.remote_branches {
            if remote_items.len() >= MAX_REMOTE_BRANCH_RESULTS {
                break;
            }
            let Some(&oid) = branch_tip_map.get(branch.as_ref()) else {
                continue;
            };
            let matches = !is_searching
                || contains_ascii_case_insensitive(branch.as_ref(), &query_lower)
                || hex_query.is_some_and(|hex| oid_starts_with_hex(&oid, hex));
            if !matches {
                continue;
            }
            remote_items.push(CompareSelectRow::Branch {
                name: SharedString::from(branch.as_ref().to_owned()),
                oid,
                short_oid: SharedString::from(short_oid(&oid)),
                is_current: false,
                is_remote: true,
                selected: active_side_oid == Some(oid),
            });
        }
        if !remote_items.is_empty() {
            rows.push(CompareSelectRow::SectionHeader {
                title: SharedString::from(t!("diff.compare_group_remote_branches").to_string()),
                count: remote_items.len(),
            });
            rows.extend(remote_items);
        }

        // 4. Tags
        if !snap.tags.is_empty() {
            let tag_tip_map: HashMap<&str, [u8; 20]> = snap
                .tag_tips
                .iter()
                .map(|(name, oid)| (name.as_ref(), *oid))
                .collect();
            let mut tag_items = Vec::new();
            for tag in &snap.tags {
                if tag_items.len() >= MAX_TAG_RESULTS {
                    break;
                }
                let Some(&oid) = tag_tip_map.get(tag.as_ref()) else {
                    continue;
                };
                let matches = !is_searching
                    || contains_ascii_case_insensitive(tag.as_ref(), &query_lower)
                    || hex_query.is_some_and(|hex| oid_starts_with_hex(&oid, hex));
                if !matches {
                    continue;
                }
                tag_items.push(CompareSelectRow::Tag {
                    name: SharedString::from(tag.as_ref().to_owned()),
                    oid,
                    short_oid: SharedString::from(short_oid(&oid)),
                    selected: active_side_oid == Some(oid),
                });
            }
            if !tag_items.is_empty() {
                rows.push(CompareSelectRow::SectionHeader {
                    title: SharedString::from(t!("diff.compare_group_tags").to_string()),
                    count: tag_items.len(),
                });
                rows.extend(tag_items);
            }
        }
    }

    // 5. Commits (single-pass with early exit at MAX_COMMIT_RESULTS)
    if let Some(hist) = history {
        let mut commit_items = Vec::new();
        for commit in &hist.commits {
            if commit_items.len() >= MAX_COMMIT_RESULTS {
                break;
            }
            if is_searching {
                let matches =
                    contains_ascii_case_insensitive(commit.subject.as_str(), &query_lower)
                        || contains_ascii_case_insensitive(commit.author_name(), &query_lower)
                        || commit
                            .refs
                            .iter()
                            .any(|r| contains_ascii_case_insensitive(r.as_str(), &query_lower))
                        || hex_query.is_some_and(|hex| oid_starts_with_hex(&commit.oid, hex));
                if !matches {
                    continue;
                }
            }
            commit_items.push(CompareSelectRow::Commit {
                oid: commit.oid,
                short_oid: SharedString::from(oid_hex(&commit.oid)[..7].to_owned()),
                subject: SharedString::from(commit.subject.as_str().to_owned()),
                author: SharedString::from(commit.author_name().to_owned()),
                primary_ref: commit
                    .refs
                    .first()
                    .map(|r| SharedString::from(r.as_str().to_owned())),
                selected: active_side_oid == Some(commit.oid),
            });
        }
        if !commit_items.is_empty() {
            rows.push(CompareSelectRow::SectionHeader {
                title: SharedString::from(t!("diff.compare_group_commits").to_string()),
                count: commit_items.len(),
            });
            rows.extend(commit_items);
        }
    }

    rows
}

fn first_selectable_index(rows: &[CompareSelectRow]) -> usize {
    rows.iter()
        .position(CompareSelectRow::is_selectable)
        .unwrap_or(0)
}

impl AppShell {
    pub fn open_detached_compare_select(
        &mut self,
        side: CompareSelectSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ctx) = self.detached_diff_host.as_mut() else {
            return;
        };
        if ctx.open_select == Some(side) {
            ctx.open_select = None;
            window.focus(&self.focus_handle, cx);
            cx.notify();
            return;
        }
        ctx.open_select = Some(side);
        ctx.select_highlight = 0;
        let search_input = ctx.picker_search_input.clone();
        search_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub fn close_detached_compare_select(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(ctx) = self.detached_diff_host.as_mut() else {
            return false;
        };
        if ctx.open_select.is_none() {
            return false;
        }
        ctx.open_select = None;
        window.focus(&self.focus_handle, cx);
        cx.notify();
        true
    }

    pub(crate) fn cached_compare_select_rows(
        &mut self,
        side: CompareSelectSide,
        cx: &App,
    ) -> Rc<Vec<CompareSelectRow>> {
        let query = self
            .detached_diff_host
            .as_ref()
            .map(|ctx| ctx.picker_search_input.read(cx).value().to_string())
            .unwrap_or_default();
        let active_mode = self.detached_context_mode(cx);
        let (refs_fingerprint, commit_count, head_oid, working_tree_changes) = self
            .active_tab()
            .map(|tab| {
                let t = tab.read(cx);
                let fp = t.snapshot.as_ref().map(|s| s.refs_fingerprint).unwrap_or(0);
                let cc = t.history().map(|h| h.commits.len()).unwrap_or(0);
                let head = t
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.head)
                    .or_else(|| t.history().and_then(|h| h.head));
                let changes = t.changes().len();
                (fp, cc, head, changes)
            })
            .unwrap_or((0, 0, None, 0));

        if let Some(cache) = self
            .detached_diff_host
            .as_ref()
            .and_then(|ctx| ctx.select_cache.as_ref())
            && cache.side == side
            && cache.query == query
            && cache.refs_fingerprint == refs_fingerprint
            && cache.commit_count == commit_count
            && cache.head_oid == head_oid
            && cache.working_tree_changes == working_tree_changes
            && cache.active_mode == active_mode
        {
            return Rc::clone(&cache.rows);
        }

        let rows = Rc::new(
            self.active_tab()
                .map(|tab| {
                    let t = tab.read(cx);
                    build_compare_select_rows(
                        side,
                        t.snapshot.as_ref(),
                        t.history().map(|h| h.as_ref()),
                        active_mode,
                        &query,
                    )
                })
                .unwrap_or_default(),
        );
        let first_idx = first_selectable_index(&rows);
        if let Some(ctx) = self.detached_diff_host.as_mut() {
            ctx.select_highlight = first_idx;
            ctx.select_cache = Some(CompareSelectCache {
                side,
                query,
                refs_fingerprint,
                commit_count,
                head_oid,
                working_tree_changes,
                active_mode,
                rows: Rc::clone(&rows),
            });
        }
        rows
    }

    pub fn step_detached_compare_highlight(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(side) = self.detached_diff_host.as_ref().and_then(|c| c.open_select) else {
            return;
        };
        let rows = self.cached_compare_select_rows(side, cx);
        if rows.is_empty() {
            return;
        }
        let len = rows.len() as isize;
        let current = self
            .detached_diff_host
            .as_ref()
            .map(|c| c.select_highlight as isize)
            .unwrap_or(0);
        let mut next = current;
        for _ in 0..rows.len() {
            next = (next + delta).rem_euclid(len);
            if rows[next as usize].is_selectable() {
                if let Some(ctx) = self.detached_diff_host.as_mut() {
                    ctx.select_highlight = next as usize;
                    ctx.select_scroll
                        .scroll_to_item(next as usize, ScrollStrategy::Nearest);
                }
                cx.notify();
                return;
            }
        }
    }

    pub fn confirm_detached_compare_highlight(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(side) = self.detached_diff_host.as_ref().and_then(|c| c.open_select) else {
            return;
        };
        let rows = self.cached_compare_select_rows(side, cx);
        let idx = self
            .detached_diff_host
            .as_ref()
            .map(|c| c.select_highlight)
            .unwrap_or(0);
        let chosen = rows
            .get(idx)
            .filter(|r| r.is_selectable())
            .or_else(|| rows.iter().find(|r| r.is_selectable()))
            .cloned();
        if let Some(row) = chosen {
            self.apply_compare_select_row(side, row, window, cx);
        }
    }

    pub(super) fn apply_compare_select_row(
        &mut self,
        side: CompareSelectSide,
        row: CompareSelectRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_detached_compare_select(window, cx);
        match (side, row) {
            (CompareSelectSide::Base, CompareSelectRow::AutoParent { .. }) => {
                self.detached_select_base_auto_parent(cx);
            }
            (
                CompareSelectSide::Base,
                CompareSelectRow::Head { oid, .. }
                | CompareSelectRow::Branch { oid, .. }
                | CompareSelectRow::Tag { oid, .. }
                | CompareSelectRow::Commit { oid, .. },
            ) => {
                self.detached_select_base_oid(oid, cx);
            }
            (CompareSelectSide::Target, CompareSelectRow::WorkingTree { .. }) => {
                self.detached_select_target_working_tree(cx);
            }
            (
                CompareSelectSide::Target,
                CompareSelectRow::Head { oid, .. }
                | CompareSelectRow::Branch { oid, .. }
                | CompareSelectRow::Tag { oid, .. }
                | CompareSelectRow::Commit { oid, .. },
            ) => {
                self.detached_select_target_oid(oid, cx);
            }
            _ => {}
        }
    }
}
