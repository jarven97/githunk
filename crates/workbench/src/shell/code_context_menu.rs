use std::path::PathBuf;

use githunk_git_types::{
    ParsedPatch, PartialPatchMode, PatchLineKind, PatchSelectionSide, build_hunk_patch,
    build_line_selection_patch, has_line_selection_changes,
};
use gpui_kit::component::diff::{DiffFile, DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{Context, Focusable as _, Window};

use crate::shell::diff_trees::{format_line_range_label, normalize_diff_line_range};
use crate::shell::{AppShell, BlameCacheEntry, PartialPatchKind};
use crate::shell_ui::{ConflictHunkChoice, ConflictSide};
use githunk_ui::state::repo_tab::{ActiveDiff, CenterView};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeContextTarget {
    pub range: DiffLineRange,
    pub preserve_selection: bool,
}

pub fn format_line_reference(path: &str, start: usize, end: usize) -> String {
    format!("{path}:{}", format_line_range_label(start, end))
}

pub fn resolve_context_menu_target(
    active_selection: Option<DiffLineRange>,
    hovered: Option<DiffLinePosition>,
    cursor: Option<DiffLinePosition>,
) -> Option<CodeContextTarget> {
    if let Some(sel) = active_selection {
        let lo = sel.start().min(sel.end());
        let hi = sel.start().max(sel.end());
        let outside = hovered.as_ref().is_some_and(|pos| {
            pos.path() != sel.path()
                || pos.side() != sel.side()
                || pos.line() < lo
                || pos.line() > hi
        });
        if !outside {
            return Some(CodeContextTarget {
                range: DiffLineRange::new(sel.path().clone(), sel.side(), lo.max(1), hi.max(1)),
                preserve_selection: true,
            });
        }
        let pos = hovered?;
        return Some(CodeContextTarget {
            range: DiffLineRange::new(pos.path().clone(), pos.side(), pos.line(), pos.line()),
            preserve_selection: false,
        });
    }
    let pos = hovered.or(cursor)?;
    Some(CodeContextTarget {
        range: DiffLineRange::new(pos.path().clone(), pos.side(), pos.line(), pos.line()),
        preserve_selection: false,
    })
}

pub fn hunk_index_for_line(
    parsed: &ParsedPatch,
    side: PatchSelectionSide,
    line: usize,
) -> Option<usize> {
    parsed.hunks.iter().enumerate().find_map(|(ix, hunk)| {
        let line_hit = hunk.lines.iter().any(|entry| {
            if matches!(entry.kind, PatchLineKind::NoNewline) {
                return false;
            }
            match side {
                PatchSelectionSide::Original => entry.old_line == Some(line),
                PatchSelectionSide::Modified => entry.new_line == Some(line),
            }
        });
        if line_hit {
            return Some(ix);
        }
        let (start, count) = match side {
            PatchSelectionSide::Original => (hunk.old_start, hunk.old_count),
            PatchSelectionSide::Modified => (hunk.new_start, hunk.new_count),
        };
        (count > 0 && line >= start && line < start.saturating_add(count)).then_some(ix)
    })
}

fn diff_line_text_at(
    files: &[DiffFile],
    path: &str,
    side: DiffSide,
    line: usize,
) -> Option<String> {
    let file = files.iter().find(|f| f.path().as_str() == path)?;
    file.source_lines().find_map(|(pos, text)| {
        (pos.side() == side && pos.line() == line).then(|| text.to_string())
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffPartialMenuAction {
    StageLines { lo: usize, hi: usize, patch: String },
    UnstageLines { lo: usize, hi: usize, patch: String },
    DiscardLines { lo: usize, hi: usize, patch: String },
    StageHunk(String),
    UnstageHunk(String),
    DiscardHunk(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffContextMenuSnapshot {
    pub path: Option<String>,
    pub target: Option<DiffLineRange>,
    pub range_label: Option<String>,
    pub can_review: bool,
    pub copy_text: Option<String>,
    pub copy_is_selection: bool,
    pub line_ref: Option<String>,
    pub can_history: bool,
    pub can_blame: bool,
    pub can_open_default: bool,
    pub partial_actions: Vec<DiffPartialMenuAction>,
    pub plugin_items: Vec<crate::plugin::UiItemContribution>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewContextMenuSnapshot {
    pub path: Option<String>,
    pub target: Option<DiffLineRange>,
    pub range_label: Option<String>,
    pub copy_text: Option<String>,
    pub copy_is_selection: bool,
    pub line_ref: Option<String>,
    pub can_open_default: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameContextMenuSnapshot {
    pub path: String,
    pub line_no: usize,
    pub range_label: String,
    pub can_review: bool,
    pub line_text: String,
    pub line_ref: String,
    pub oid: Option<[u8; 20]>,
    pub prev_target: Option<(PathBuf, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictLineMenuTarget {
    pub side: ConflictSide,
    pub line_no: usize,
    pub line_text: String,
    pub hunk_index: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictContextMenuSnapshot {
    pub path: String,
    pub line_no: usize,
    pub line_text: String,
    pub line_ref: String,
    pub hunk_index: Option<usize>,
    pub busy: bool,
    pub has_unresolved: bool,
    pub plugin_items: Vec<crate::plugin::UiItemContribution>,
}

impl AppShell {
    pub fn prepare_diff_context_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<DiffContextMenuSnapshot> {
        let tab = self.active_tab()?;
        let target_kind = tab.read(cx).active_diff_target()?;
        let path_buf = target_kind.path().to_path_buf();
        let path = path_buf.display().to_string();
        let is_worktree = matches!(target_kind, ActiveDiff::Worktree { .. });
        let change = is_worktree
            .then(|| tab.read(cx).selected_change().cloned())
            .flatten();
        let change_is_staged = change.as_ref().is_some_and(|c| c.is_staged());
        let change_is_conflict = change.as_ref().is_some_and(|c| c.is_conflict());
        let busy = tab.read(cx).busy.is_some();

        let active_diff = match target_kind {
            ActiveDiff::Comparison { .. } => tab.read(cx).comparison_diff().cloned(),
            _ => tab.read(cx).diff().cloned(),
        };
        let active_diff_state = self.active_diff_state(cx);
        let active_selection = self.active_code_selection_range(cx);
        let hovered = self
            .file_tree_diff
            .hovered_code_line
            .clone()
            .filter(|pos| pos.path().as_str() == path);
        let cursor = self
            .active_code_cursor(cx)
            .filter(|pos| pos.path().as_str() == path);

        let context_target = resolve_context_menu_target(active_selection, hovered, cursor);
        if let Some(target) = context_target.as_ref()
            && !target.preserve_selection
        {
            if let Some(state) = active_diff_state.as_ref() {
                state.update(cx, |state, cx| state.set_selected_lines(None, cx));
            }
            let pos = DiffLinePosition::new(
                target.range.path().clone(),
                target.range.side(),
                target.range.start(),
            );
            self.set_code_cursor(pos, cx);
        }
        if let Some(state) = active_diff_state.as_ref() {
            state.read(cx).focus_handle(cx).focus(window, cx);
        }

        let (selected_text, files) = active_diff_state
            .as_ref()
            .map(|state| {
                let s = state.read(cx);
                (s.selected_text(cx), s.files().to_vec())
            })
            .unwrap_or_default();

        let normalized_range = context_target.as_ref().map(|t| {
            let (side, lo, hi) = normalize_diff_line_range(&t.range, &files);
            DiffLineRange::new(path.clone(), side, lo, hi)
        });
        let range_label = normalized_range
            .as_ref()
            .map(|r| format_line_range_label(r.start(), r.end()));
        let line_ref = normalized_range
            .as_ref()
            .map(|r| format_line_reference(&path, r.start(), r.end()));

        let copy_is_selection = context_target
            .as_ref()
            .is_some_and(|t| t.preserve_selection)
            && !selected_text.is_empty();
        let copy_text = if copy_is_selection {
            Some(selected_text)
        } else {
            normalized_range.as_ref().and_then(|r| {
                diff_line_text_at(&files, &path, r.side(), r.start())
                    .or_else(|| diff_line_text_at(&files, &path, DiffSide::Modified, r.start()))
                    .or_else(|| diff_line_text_at(&files, &path, DiffSide::Original, r.start()))
            })
        };

        let mut partial_actions = Vec::new();
        if is_worktree
            && change.is_some()
            && !change_is_conflict
            && !busy
            && let Some(patch_str) = active_diff.as_ref().map(|d| d.patch.as_str())
            && let Some(parsed) = githunk_git_types::parse_single_file_patch(patch_str)
            && let Some(range) = normalized_range.as_ref()
        {
            let side = match range.side() {
                DiffSide::Original => PatchSelectionSide::Original,
                DiffSide::Modified => PatchSelectionSide::Modified,
            };
            let lo = range.start().min(range.end());
            let hi = range.start().max(range.end());
            let multi_or_selected = context_target
                .as_ref()
                .is_some_and(|t| t.preserve_selection)
                && hi >= lo;
            if multi_or_selected && has_line_selection_changes(&parsed, side, lo, hi) {
                if change_is_staged {
                    if let Some(p) =
                        build_line_selection_patch(&parsed, side, lo, hi, PartialPatchMode::Reverse)
                    {
                        partial_actions.push(DiffPartialMenuAction::UnstageLines {
                            lo,
                            hi,
                            patch: p,
                        });
                    }
                } else {
                    if let Some(p) =
                        build_line_selection_patch(&parsed, side, lo, hi, PartialPatchMode::Forward)
                    {
                        partial_actions.push(DiffPartialMenuAction::StageLines {
                            lo,
                            hi,
                            patch: p,
                        });
                    }
                    if let Some(p) =
                        build_line_selection_patch(&parsed, side, lo, hi, PartialPatchMode::Reverse)
                    {
                        partial_actions.push(DiffPartialMenuAction::DiscardLines {
                            lo,
                            hi,
                            patch: p,
                        });
                    }
                }
            } else if let Some(hunk_ix) = hunk_index_for_line(&parsed, side, lo)
                && let Some(p) = build_hunk_patch(&parsed, hunk_ix)
            {
                if change_is_staged {
                    partial_actions.push(DiffPartialMenuAction::UnstageHunk(p));
                } else {
                    partial_actions.push(DiffPartialMenuAction::StageHunk(p.clone()));
                    partial_actions.push(DiffPartialMenuAction::DiscardHunk(p));
                }
            }
        }

        let safe_rel = !path_buf.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        });
        let tab_ref = tab.read(cx);
        let caps = self.capabilities_for_origin(&tab_ref.origin);
        let can_open_external =
            self.host.capabilities().can_open_in_external_app && caps.supports_local_filesystem;
        let worktree_file_exists = safe_rel
            && can_open_external
            && tab_ref
                .snapshot
                .as_ref()
                .is_some_and(|s| self.host.path_exists(&s.context.work_dir.join(&path_buf)));

        let plugin_items =
            self.plugin_context_menu_items(crate::plugin::MenuTarget::DiffSelection, cx);
        Some(DiffContextMenuSnapshot {
            path: Some(path),
            target: normalized_range,
            range_label,
            can_review: self.review_context(cx).is_some() && !change_is_conflict,
            copy_text,
            copy_is_selection,
            line_ref,
            can_history: caps.supports_file_history,
            can_blame: !change_is_conflict && caps.supports_blame,
            can_open_default: (is_worktree && can_open_external) || worktree_file_exists,
            partial_actions,
            plugin_items,
        })
    }

    pub fn populate_diff_context_menu(
        app_weak: gpui_kit::WeakEntity<Self>,
        mut menu: PopupMenu,
        snap: &DiffContextMenuSnapshot,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let mut needs_sep = false;
        if snap.can_review
            && let (Some(target), Some(label)) = (snap.target.clone(), snap.range_label.as_deref())
        {
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.add_comment_range", range = label).to_string(),
                )
                .on_click(move |_, window, cx| {
                    let range = target.clone();
                    app.update(cx, |app, cx| {
                        app.begin_review_comment_for_range(&range, window, cx);
                    })
                    .ok();
                }),
            );
            needs_sep = true;
        }

        if needs_sep {
            menu = menu.separator();
            needs_sep = false;
        }

        if let Some(copy_text) = snap.copy_text.clone() {
            let label = if snap.copy_is_selection {
                crate::t!("code_menu.copy").to_string()
            } else {
                crate::t!("code_menu.copy_line").to_string()
            };
            menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copy_text.clone()));
            }));
            needs_sep = true;
        }

        if let Some(line_ref) = snap.line_ref.clone() {
            let text_for_clip = line_ref.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.copy_line_ref", line_ref = &line_ref).to_string(),
                )
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                        text_for_clip.clone(),
                    ));
                }),
            );
            needs_sep = true;
        }

        if let Some(path) = snap.path.clone() {
            let path_buf = PathBuf::from(&path);
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("files.copy_path").to_string()).on_click(
                    move |_, _, cx| {
                        let p = path_buf.clone();
                        app.update(cx, |app, cx| app.copy_worktree_path(p, cx)).ok();
                    },
                ),
            );
            needs_sep = true;
        }

        if snap.can_history || snap.can_blame || snap.can_open_default {
            if needs_sep {
                menu = menu.separator();
                needs_sep = false;
            }
            if snap.can_history
                && let (Some(target), Some(label)) =
                    (snap.target.as_ref(), snap.range_label.as_deref())
            {
                let lo = target.start().min(target.end());
                let hi = target.start().max(target.end());
                let app = app_weak.clone();
                menu = menu.item(
                    PopupMenuItem::new(
                        crate::t!("code_menu.view_line_history", range = label).to_string(),
                    )
                    .on_click(move |_, _, cx| {
                        app.update(cx, |app, cx| app.open_selection_history(lo, hi, cx))
                            .ok();
                    }),
                );
                needs_sep = true;
            }
            if snap.can_history {
                let app = app_weak.clone();
                menu = menu.item(
                    PopupMenuItem::new(crate::t!("code_menu.view_file_history").to_string())
                        .on_click(move |_, _, cx| {
                            app.update(cx, |app, cx| app.open_full_file_history(cx))
                                .ok();
                        }),
                );
                needs_sep = true;
            }
            if snap.can_blame {
                let app = app_weak.clone();
                menu = menu.item(
                    PopupMenuItem::new(crate::t!("blame.toggle").to_string()).on_click(
                        move |_, _, cx| {
                            app.update(cx, |app, cx| app.toggle_diff_blame(cx)).ok();
                        },
                    ),
                );
                needs_sep = true;
            }
            if snap.can_open_default
                && let Some(path) = snap.path.clone()
            {
                menu = AppShell::append_open_with_menu_for_path(
                    app_weak.clone(),
                    menu,
                    PathBuf::from(&path),
                    true,
                    window,
                    cx,
                );
                needs_sep = true;
            }
        }

        if !snap.partial_actions.is_empty() {
            if needs_sep {
                menu = menu.separator();
            }
            for action in &snap.partial_actions {
                let (label, patch, kind) = match action {
                    DiffPartialMenuAction::StageLines { lo, hi, patch } => (
                        crate::t!("diff.stage_lines", start = *lo, end = *hi).to_string(),
                        patch.clone(),
                        PartialPatchKind::Stage,
                    ),
                    DiffPartialMenuAction::UnstageLines { lo, hi, patch } => (
                        crate::t!("diff.unstage_lines", start = *lo, end = *hi).to_string(),
                        patch.clone(),
                        PartialPatchKind::Unstage,
                    ),
                    DiffPartialMenuAction::DiscardLines { lo, hi, patch } => (
                        crate::t!("diff.discard_lines", start = *lo, end = *hi).to_string(),
                        patch.clone(),
                        PartialPatchKind::Discard,
                    ),
                    DiffPartialMenuAction::StageHunk(patch) => (
                        crate::t!("diff.stage_hunk").to_string(),
                        patch.clone(),
                        PartialPatchKind::Stage,
                    ),
                    DiffPartialMenuAction::UnstageHunk(patch) => (
                        crate::t!("diff.unstage_hunk").to_string(),
                        patch.clone(),
                        PartialPatchKind::Unstage,
                    ),
                    DiffPartialMenuAction::DiscardHunk(patch) => (
                        crate::t!("diff.discard_hunk").to_string(),
                        patch.clone(),
                        PartialPatchKind::Discard,
                    ),
                };
                let app = app_weak.clone();
                menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let patch = patch.clone();
                    app.update(cx, |app, cx| match kind {
                        PartialPatchKind::Discard => app.confirm_discard_patch(patch, window, cx),
                        PartialPatchKind::Stage | PartialPatchKind::Unstage => {
                            app.apply_partial_patch(patch, kind, cx);
                        }
                    })
                    .ok();
                }));
            }
        }

        if !snap.plugin_items.is_empty() {
            menu = menu.separator();
            for item in &snap.plugin_items {
                let app = app_weak.clone();
                let command_id = item.id.clone();
                let anchor = snap.target.as_ref().map(|range| crate::plugin::DiffAnchor {
                    file_path: range.path().to_string(),
                    side: match range.side() {
                        DiffSide::Original => crate::plugin::DiffLineSide::Original,
                        DiffSide::Modified => crate::plugin::DiffLineSide::Modified,
                    },
                    start_line: u32::try_from(range.start().min(range.end())).unwrap_or(u32::MAX),
                    end_line: u32::try_from(range.start().max(range.end())).unwrap_or(u32::MAX),
                });
                let excerpt = snap.copy_text.clone();
                menu = menu.item(PopupMenuItem::new(item.label.clone()).on_click(
                    move |_, window, cx| {
                        let cmd = command_id.clone();
                        let anchor = anchor.clone();
                        let excerpt = excerpt.clone();
                        app.update(cx, |app, cx| {
                            let handled = anchor.as_ref().is_some_and(|a| {
                                app.dispatch_plugin_diff_selection_action(
                                    &cmd,
                                    a,
                                    excerpt.as_deref(),
                                    window,
                                    cx,
                                )
                            });
                            if !handled {
                                app.execute_plugin_command(&cmd, window, cx);
                            }
                        })
                        .ok();
                    },
                ));
            }
        }

        menu
    }

    pub fn open_full_file_history(&mut self, cx: &mut Context<Self>) {
        if !self.file_tree_diff.file_history_open {
            self.toggle_file_history(cx);
        } else {
            self.clear_file_history_range(cx);
        }
    }

    pub fn prepare_preview_context_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PreviewContextMenuSnapshot> {
        let tab = self.active_tab()?;
        if tab.read(cx).center_view() != CenterView::FilePreview {
            return None;
        }
        let path_buf = tab.read(cx).file_preview_path()?.to_path_buf();
        let path = path_buf.display().to_string();
        let can_open_default = self.host.capabilities().can_open_in_external_app
            && self
                .capabilities_for_origin(&tab.read(cx).origin)
                .supports_local_filesystem;

        if !self.file_tree_diff.diff_blame_enabled
            && let Some(editor) = self.file_tree_diff.file_preview_editor.clone()
        {
            editor.read(cx).focus_handle(cx).focus(window, cx);
            let (selected_text, selected_range, cursor_line, full_text) = {
                let state = editor.read(cx);
                (
                    state.selected_value().to_string(),
                    state.selected_range(),
                    state.cursor_position().line as usize + 1,
                    state.value(),
                )
            };
            let has_selection = !selected_text.is_empty() && !selected_range.is_empty();
            let (lo, hi) = if has_selection {
                byte_range_to_line_range(
                    full_text.as_ref(),
                    selected_range.start,
                    selected_range.end,
                )
            } else {
                let line = cursor_line.max(1);
                (line, line)
            };
            let normalized_range =
                Some(DiffLineRange::new(path.clone(), DiffSide::Modified, lo, hi));
            let range_label = Some(format_line_range_label(lo, hi));
            let line_ref = Some(format_line_reference(&path, lo, hi));
            let copy_text = if has_selection {
                Some(selected_text)
            } else {
                full_text
                    .lines()
                    .nth(lo.saturating_sub(1))
                    .map(str::to_string)
            };
            return Some(PreviewContextMenuSnapshot {
                path: Some(path),
                target: normalized_range,
                range_label,
                copy_text,
                copy_is_selection: has_selection,
                line_ref,
                can_open_default,
            });
        }

        let active_selection = self.active_code_selection_range(cx);
        let hovered = self
            .file_tree_diff
            .hovered_code_line
            .clone()
            .filter(|pos| pos.path().as_str() == path);
        let cursor = self
            .active_code_cursor(cx)
            .filter(|pos| pos.path().as_str() == path);

        let context_target = resolve_context_menu_target(active_selection, hovered, cursor);
        if let Some(target) = context_target.as_ref()
            && !target.preserve_selection
        {
            let pos = DiffLinePosition::new(
                target.range.path().clone(),
                DiffSide::Modified,
                target.range.start(),
            );
            self.set_code_cursor(pos, cx);
        }

        let normalized_range = context_target.as_ref().map(|t| {
            let lo = t.range.start().min(t.range.end()).max(1);
            let hi = t.range.start().max(t.range.end()).max(lo);
            DiffLineRange::new(path.clone(), DiffSide::Modified, lo, hi)
        });
        let range_label = normalized_range
            .as_ref()
            .map(|r| format_line_range_label(r.start(), r.end()));
        let line_ref = normalized_range
            .as_ref()
            .map(|r| format_line_reference(&path, r.start(), r.end()));

        let preview_text = tab.read(cx).file_preview().and_then(|p| match &p.content {
            githunk_git_types::RepoFilePreviewContent::Text { text, .. } => Some(text.clone()),
            _ => None,
        });
        let copy_text = normalized_range.as_ref().and_then(|r| {
            let text = preview_text.as_deref()?;
            let lo = r.start().saturating_sub(1);
            let hi = r.end().saturating_sub(1);
            let lines: Vec<&str> = text
                .lines()
                .enumerate()
                .filter(|(ix, _)| *ix >= lo && *ix <= hi)
                .map(|(_, line)| line)
                .collect();
            (!lines.is_empty()).then(|| lines.join("\n"))
        });

        Some(PreviewContextMenuSnapshot {
            path: Some(path),
            target: normalized_range,
            range_label,
            copy_text,
            copy_is_selection: false,
            line_ref,
            can_open_default,
        })
    }
}

pub fn byte_range_to_line_range(text: &str, start: usize, end: usize) -> (usize, usize) {
    let len = text.len();
    let start = start.min(len);
    let end = end.min(len).max(start);
    let mut start_floor = start;
    while start_floor > 0 && !text.is_char_boundary(start_floor) {
        start_floor -= 1;
    }
    let mut end_floor = end;
    while end_floor > 0 && !text.is_char_boundary(end_floor) {
        end_floor -= 1;
    }
    let start_line = text[..start_floor].bytes().filter(|&b| b == b'\n').count() + 1;
    let effective_end =
        if end_floor > start_floor && text.as_bytes().get(end_floor - 1) == Some(&b'\n') {
            end_floor - 1
        } else {
            end_floor
        };
    let end_line = text[..effective_end]
        .bytes()
        .filter(|&b| b == b'\n')
        .count()
        + 1;
    (start_line, end_line.max(start_line))
}

impl AppShell {
    pub fn populate_preview_context_menu(
        app_weak: gpui_kit::WeakEntity<Self>,
        mut menu: PopupMenu,
        snap: &PreviewContextMenuSnapshot,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let mut needs_sep = false;
        if let Some(copy_text) = snap.copy_text.clone() {
            let label = if snap.copy_is_selection {
                crate::t!("code_menu.copy").to_string()
            } else {
                crate::t!("code_menu.copy_line").to_string()
            };
            menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copy_text.clone()));
            }));
            needs_sep = true;
        }
        if let Some(line_ref) = snap.line_ref.clone() {
            let text_for_clip = line_ref.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.copy_line_ref", line_ref = &line_ref).to_string(),
                )
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                        text_for_clip.clone(),
                    ));
                }),
            );
            needs_sep = true;
        }
        if let Some(path) = snap.path.clone() {
            let path_buf = PathBuf::from(&path);
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("files.copy_path").to_string()).on_click(
                    move |_, _, cx| {
                        let p = path_buf.clone();
                        app.update(cx, |app, cx| app.copy_worktree_path(p, cx)).ok();
                    },
                ),
            );
            needs_sep = true;
        }
        if needs_sep {
            menu = menu.separator();
        }
        if let (Some(target), Some(label)) = (snap.target.as_ref(), snap.range_label.as_deref()) {
            let lo = target.start().min(target.end());
            let hi = target.start().max(target.end());
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.view_line_history", range = label).to_string(),
                )
                .on_click(move |_, _, cx| {
                    app.update(cx, |app, cx| app.open_selection_history(lo, hi, cx))
                        .ok();
                }),
            );
        }
        {
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.view_file_history").to_string()).on_click(
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.open_full_file_history(cx))
                            .ok();
                    },
                ),
            );
        }
        {
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("blame.toggle").to_string()).on_click(
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_blame(cx)).ok();
                    },
                ),
            );
        }
        if snap.can_open_default
            && let Some(path) = snap.path.clone()
        {
            menu = AppShell::append_open_with_menu_for_path(
                app_weak,
                menu,
                PathBuf::from(&path),
                true,
                window,
                cx,
            );
        }
        menu
    }

    pub fn prepare_blame_context_menu(
        &mut self,
        line_no: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<BlameContextMenuSnapshot> {
        let path = self.active_code_file_path(cx)?;
        let pos = DiffLinePosition::new(path.clone(), DiffSide::Modified, line_no);
        self.set_code_cursor(pos, cx);
        self.file_tree_diff.blame_focus_handle.focus(window, cx);

        let key = self.active_blame_key(cx)?;
        let BlameCacheEntry::Loaded(file_blame) =
            self.file_tree_diff.blame_cache.peek(&key).cloned()?
        else {
            return None;
        };
        let line = file_blame.line(line_no)?;
        let prev_target = line.previous_oid.clone().map(|rev| {
            (
                line.previous_filename
                    .clone()
                    .unwrap_or_else(|| PathBuf::from(&path)),
                rev,
            )
        });

        Some(BlameContextMenuSnapshot {
            path: path.clone(),
            line_no,
            range_label: format_line_range_label(line_no, line_no),
            can_review: self.review_context(cx).is_some(),
            line_text: line.content.clone(),
            line_ref: format_line_reference(&path, line_no, line_no),
            oid: line.oid,
            prev_target,
        })
    }

    pub fn build_blame_context_menu(
        &mut self,
        line_no: usize,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PopupMenu {
        let Some(snap) = self.prepare_blame_context_menu(line_no, window, cx) else {
            return menu;
        };
        Self::populate_blame_context_menu(cx.weak_entity(), menu, &snap)
    }

    pub fn populate_blame_context_menu(
        app_weak: gpui_kit::WeakEntity<Self>,
        mut menu: PopupMenu,
        snap: &BlameContextMenuSnapshot,
    ) -> PopupMenu {
        if snap.can_review {
            let range = DiffLineRange::new(
                snap.path.clone(),
                DiffSide::Modified,
                snap.line_no,
                snap.line_no,
            );
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.add_comment_range", range = &snap.range_label).to_string(),
                )
                .on_click(move |_, window, cx| {
                    let range = range.clone();
                    app.update(cx, |app, cx| {
                        app.begin_review_comment_for_range(&range, window, cx);
                    })
                    .ok();
                }),
            );
            menu = menu.separator();
        }

        {
            let text = snap.line_text.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.copy_line").to_string()).on_click(
                    move |_, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
                    },
                ),
            );
        }
        {
            let line_ref = snap.line_ref.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.copy_line_ref", line_ref = &line_ref).to_string(),
                )
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(line_ref.clone()));
                }),
            );
        }
        {
            let path = PathBuf::from(&snap.path);
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("files.copy_path").to_string()).on_click(
                    move |_, _, cx| {
                        let p = path.clone();
                        app.update(cx, |app, cx| app.copy_worktree_path(p, cx)).ok();
                    },
                ),
            );
        }

        menu = menu.separator();

        if let Some(oid) = snap.oid {
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("blame.open_commit").to_string()).on_click(
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.open_blame_commit(oid, cx))
                            .ok();
                    },
                ),
            );
        }
        if let Some((prev_path, prev_rev)) = snap.prev_target.clone() {
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("blame.annotate_previous").to_string()).on_click(
                    move |_, _, cx| {
                        let p = prev_path.clone();
                        let r = prev_rev.clone();
                        app.update(cx, |app, cx| app.annotate_previous_blame(p, r, cx))
                            .ok();
                    },
                ),
            );
        }
        {
            let line = snap.line_no;
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.view_line_history", range = &snap.range_label).to_string(),
                )
                .on_click(move |_, _, cx| {
                    app.update(cx, |app, cx| app.open_selection_history(line, line, cx))
                        .ok();
                }),
            );
        }
        {
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.view_file_history").to_string()).on_click(
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.open_full_file_history(cx))
                            .ok();
                    },
                ),
            );
        }
        {
            let app = app_weak;
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.exit_blame").to_string()).on_click(
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_blame(cx)).ok();
                    },
                ),
            );
        }

        menu
    }

    pub fn prepare_conflict_context_menu(
        &mut self,
        target: ConflictLineMenuTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ConflictContextMenuSnapshot> {
        let path = self.active_conflict_path(cx)?;
        self.conflict_click_line(target.side, target.line_no, window, cx);
        let busy = self
            .active_tab()
            .is_some_and(|tab| tab.read(cx).busy.is_some());
        let has_unresolved = self
            .file_tree_diff
            .conflict_model
            .as_ref()
            .is_some_and(|m| m.resolved_conflicts() < m.total_conflicts());
        let plugin_items =
            self.plugin_context_menu_items(crate::plugin::MenuTarget::DiffSelection, cx);
        Some(ConflictContextMenuSnapshot {
            path: path.clone(),
            line_no: target.line_no,
            line_text: target.line_text,
            line_ref: format_line_reference(&path, target.line_no, target.line_no),
            hunk_index: target.hunk_index,
            busy,
            has_unresolved,
            plugin_items,
        })
    }

    pub fn populate_conflict_context_menu(
        app_weak: gpui_kit::WeakEntity<Self>,
        diff_state: gpui_kit::Entity<gpui_kit::component::diff::DiffState>,
        mut menu: PopupMenu,
        snap: &ConflictContextMenuSnapshot,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        if let Some(hunk_ix) = snap.hunk_index
            && !snap.busy
        {
            for (label, choice) in [
                (
                    crate::t!("conflict.accept_current").to_string(),
                    ConflictHunkChoice::Current,
                ),
                (
                    crate::t!("conflict.accept_incoming").to_string(),
                    ConflictHunkChoice::Incoming,
                ),
                (
                    crate::t!("code_menu.accept_both_current_first").to_string(),
                    ConflictHunkChoice::BothCurrentFirst,
                ),
                (
                    crate::t!("code_menu.accept_both_incoming_first").to_string(),
                    ConflictHunkChoice::BothIncomingFirst,
                ),
            ] {
                let app = app_weak.clone();
                menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    app.update(cx, |app, cx| {
                        app.conflict_set_hunk_choice(hunk_ix, choice, window, cx);
                    })
                    .ok();
                }));
            }
            menu = menu.separator();
        }

        {
            let text = snap.line_text.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.copy_line").to_string()).on_click(
                    move |_, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
                    },
                ),
            );
        }
        {
            let line_ref = snap.line_ref.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.copy_line_ref", line_ref = &line_ref).to_string(),
                )
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(line_ref.clone()));
                }),
            );
        }
        {
            let path = PathBuf::from(&snap.path);
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("files.copy_path").to_string()).on_click(
                    move |_, _, cx| {
                        let p = path.clone();
                        app.update(cx, |app, cx| app.copy_worktree_path(p, cx)).ok();
                    },
                ),
            );
        }

        menu = menu.separator();

        if snap.has_unresolved {
            let app = app_weak.clone();
            let diff_state = diff_state.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.next_unresolved_conflict").to_string())
                    .on_click(move |_, _, cx| {
                        let ds = diff_state.clone();
                        app.update(cx, |app, cx| {
                            app.conflict_step_unresolved(&ds, true, cx);
                        })
                        .ok();
                    }),
            );
        }
        {
            menu = AppShell::append_open_with_menu_for_path(
                app_weak.clone(),
                menu,
                PathBuf::from(&snap.path),
                true,
                window,
                cx,
            );
        }
        if !snap.plugin_items.is_empty() {
            menu = menu.separator();
            for item in &snap.plugin_items {
                let app = app_weak.clone();
                let command_id = item.id.clone();
                menu = menu.item(PopupMenuItem::new(item.label.clone()).on_click(
                    move |_, window, cx| {
                        let cmd = command_id.clone();
                        app.update(cx, |app, cx| {
                            app.execute_plugin_command(&cmd, window, cx);
                        })
                        .ok();
                    },
                ));
            }
        }

        menu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_context_target_inside_outside_and_cursor_fallback() {
        let sel = DiffLineRange::new("src/app.rs", DiffSide::Modified, 2, 5);
        // Right-clicking inside selection keeps selection.
        let inside = resolve_context_menu_target(
            Some(sel.clone()),
            Some(DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3)),
            None,
        )
        .expect("inside target");
        assert!(inside.preserve_selection);
        assert_eq!(inside.range, sel);

        // Right-clicking outside selection retargets to hovered line and clears selection.
        let outside = resolve_context_menu_target(
            Some(sel.clone()),
            Some(DiffLinePosition::new("src/app.rs", DiffSide::Modified, 8)),
            None,
        )
        .expect("outside target");
        assert!(!outside.preserve_selection);
        assert_eq!(
            outside.range,
            DiffLineRange::new("src/app.rs", DiffSide::Modified, 8, 8)
        );

        // Opposite side counts as outside.
        let other_side = resolve_context_menu_target(
            Some(sel),
            Some(DiffLinePosition::new("src/app.rs", DiffSide::Original, 3)),
            None,
        )
        .expect("other side target");
        assert!(!other_side.preserve_selection);
        assert_eq!(
            other_side.range,
            DiffLineRange::new("src/app.rs", DiffSide::Original, 3, 3)
        );

        // Without selection or hover, falls back to cursor.
        let from_cursor = resolve_context_menu_target(
            None,
            None,
            Some(DiffLinePosition::new("src/app.rs", DiffSide::Modified, 7)),
        )
        .expect("cursor fallback");
        assert!(!from_cursor.preserve_selection);
        assert_eq!(
            from_cursor.range,
            DiffLineRange::new("src/app.rs", DiffSide::Modified, 7, 7)
        );
    }

    #[test]
    fn formats_single_and_multiline_line_references() {
        assert_eq!(
            format_line_reference("src/app.rs", 10, 10),
            "src/app.rs:L10"
        );
        assert_eq!(
            format_line_reference("src/app.rs", 10, 15),
            "src/app.rs:L10–L15"
        );
        assert_eq!(
            format_line_reference("src/app.rs", 15, 10),
            "src/app.rs:L10–L15"
        );
    }

    #[test]
    fn finds_enclosing_hunk_index_for_modified_and_original_lines() {
        let patch = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,3 +1,3 @@
 fn a() {}
-let x = 1;
+let x = 2;
 fn b() {}
@@ -20,3 +20,4 @@
 fn tail() {}
+let y = 3;
 fn end() {}
";
        let parsed = githunk_git_types::parse_single_file_patch(patch).expect("parsed patch");
        assert_eq!(
            hunk_index_for_line(&parsed, PatchSelectionSide::Modified, 2),
            Some(0)
        );
        assert_eq!(
            hunk_index_for_line(&parsed, PatchSelectionSide::Original, 2),
            Some(0)
        );
        assert_eq!(
            hunk_index_for_line(&parsed, PatchSelectionSide::Modified, 21),
            Some(1)
        );
        assert_eq!(
            hunk_index_for_line(&parsed, PatchSelectionSide::Modified, 12),
            None
        );
    }
}
