mod copy_image;
mod preview_blame_conflict;
pub use preview_blame_conflict::byte_range_to_line_range;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use githunk_core::{
    ParsedPatch, PartialPatchMode, PatchLineKind, PatchSelectionSide, build_hunk_patch,
    build_line_selection_patch, has_line_selection_changes,
};
use githunk_diff::{DiffDocumentFile as DiffFile, DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::component::ActiveTheme as _;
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

pub use githunk_util::format_line_reference;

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
                range: DiffLineRange::new(sel.path(), sel.side(), lo.max(1), hi.max(1)),
                preserve_selection: true,
            });
        }
        let pos = hovered?;
        return Some(CodeContextTarget {
            range: DiffLineRange::new(pos.path(), pos.side(), pos.line(), pos.line()),
            preserve_selection: false,
        });
    }
    let pos = hovered.or(cursor)?;
    Some(CodeContextTarget {
        range: DiffLineRange::new(pos.path(), pos.side(), pos.line(), pos.line()),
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
    let file = files.iter().find(|f| f.path() == path)?;
    file.source_lines().into_iter().find_map(|(pos, text)| {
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
    pub has_primary_plugin_item: bool,
    pub copy_text: Option<String>,
    pub copy_is_selection: bool,
    pub image_lines: Vec<copy_image::CodeImageLine>,
    pub image_highlights: Option<Vec<(std::ops::Range<usize>, copy_image::SvgTokenStyle)>>,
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
    pub has_primary_plugin_item: bool,
    pub line_text: String,
    pub line_ref: String,
    pub oid: Option<[u8; 20]>,
    pub prev_target: Option<(PathBuf, String)>,
    pub plugin_items: Vec<crate::plugin::UiItemContribution>,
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
    pub copy_text: String,
    pub copy_is_selection: bool,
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
        let _diff_host_lease = self.lease_diff_host(cx);
        let tab = self.active_tab()?;
        let target_kind = tab.read(cx).active_diff_target()?;
        let path_buf = target_kind.path().to_path_buf();
        let path = path_buf.display().to_string();
        let is_working_tree = matches!(target_kind, ActiveDiff::WorkingTree { .. });
        let change = is_working_tree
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
            .filter(|pos| pos.path() == path);
        let cursor = self.active_code_cursor(cx).filter(|pos| pos.path() == path);

        let context_target = resolve_context_menu_target(active_selection, hovered, cursor);
        if let Some(target) = context_target.as_ref()
            && !target.preserve_selection
        {
            if let Some(state) = active_diff_state.as_ref() {
                state.update(cx, |state, cx| state.set_selected_lines(None, cx));
            }
            let pos = DiffLinePosition::new(
                target.range.path(),
                target.range.side(),
                target.range.start(),
            );
            self.set_code_cursor(pos, cx);
        }
        if let Some(state) = active_diff_state.as_ref() {
            let handle = state.read(cx).focus_handle().clone();
            handle.focus(window, cx);
        }

        let (selected_text, files) = active_diff_state
            .as_ref()
            .map(|state| {
                let s = state.read(cx);
                (s.selected_text(), s.files().to_vec())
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
        if is_working_tree
            && change.is_some()
            && !change_is_conflict
            && !busy
            && let Some(patch_str) = active_diff.as_ref().map(|d| d.patch.as_str())
            && let Some(parsed) = githunk_core::parse_single_file_patch(patch_str)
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

        let active_diff_target = self
            .plugins
            .services()
            .get::<crate::plugin::WorkbenchDiffHostKey>()
            .and_then(|host| host.active_diff_context(cx))
            .map(|ctx| ctx.target);
        let menu_context = crate::plugin::CodeMenuContext {
            diff_selection_range_label: range_label.clone(),
            diff_selection_available: normalized_range.is_some(),
            diff_is_conflict: change_is_conflict,
            active_diff_target,
        };
        let hl_theme = cx.theme().highlight_theme.clone();
        let (image_lines, image_highlights) =
            match (active_diff_state.as_ref(), normalized_range.as_ref()) {
                (Some(state), Some(range)) => {
                    let s = state.read(cx);
                    let lines = copy_image::extract_diff_image_lines(s.projected(), range);
                    let highlights = if lines.is_empty() {
                        None
                    } else {
                        let line_pairs: Vec<(usize, &str)> = lines
                            .iter()
                            .map(|line| (line.line_no, line.text.as_str()))
                            .collect();
                        let per_line =
                            s.syntax_styles_for_lines(&path, range.side(), &line_pairs, &hl_theme);
                        Some(copy_image::highlight_styles_to_svg_spans(&lines, &per_line))
                    };
                    (lines, highlights)
                }
                _ => (Vec::new(), None),
            };
        let plugin_items = self.code_context_menu_items(&menu_context, cx);
        let has_primary_plugin_item = plugin_items.iter().any(|item| item.primary_in_code_menu);
        Some(DiffContextMenuSnapshot {
            path: Some(path),
            target: normalized_range,
            range_label,
            has_primary_plugin_item,
            copy_text,
            copy_is_selection,
            image_lines,
            image_highlights,
            line_ref,
            can_history: caps.supports_file_history,
            can_blame: !change_is_conflict && caps.supports_blame,
            can_open_default: (is_working_tree && can_open_external) || worktree_file_exists,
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
        if !snap.plugin_items.is_empty() {
            let anchor = snap.target.as_ref().map(|range| crate::plugin::DiffAnchor {
                file_path: range.path().to_string(),
                side: range.side(),
                start_line: u32::try_from(range.start().min(range.end())).unwrap_or(u32::MAX),
                end_line: u32::try_from(range.start().max(range.end())).unwrap_or(u32::MAX),
            });
            for item in &snap.plugin_items {
                let app = app_weak.clone();
                let command_id = item.id.clone();
                let anchor = anchor.clone();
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
            let code_for_image = copy_text.clone();
            menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copy_text.clone()));
            }));
            let title = snap.path.clone().unwrap_or_else(|| "code".to_owned());
            let start_line = snap
                .target
                .as_ref()
                .map(|r| r.start().min(r.end()).max(1))
                .unwrap_or(1);
            let image_lines = snap.image_lines.clone();
            let image_highlights = snap.image_highlights.clone();
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.copy_as_image").to_string()).on_click(
                    move |_, _, cx| {
                        let theme = cx.theme();
                        let palette = copy_image::CodeImagePalette::from_theme(theme);
                        let (lines, highlights) = if image_lines.is_empty() {
                            let lines =
                                copy_image::plain_code_image_lines(&code_for_image, start_line);
                            let highlights = copy_image::compute_code_image_highlights(
                                &title,
                                &lines,
                                theme.highlight_theme.as_ref(),
                            );
                            (lines, highlights)
                        } else {
                            let highlights = image_highlights.clone().unwrap_or_else(|| {
                                copy_image::compute_code_image_highlights(
                                    &title,
                                    &image_lines,
                                    theme.highlight_theme.as_ref(),
                                )
                            });
                            (image_lines.clone(), highlights)
                        };
                        let payload = copy_image::CodeImagePayload {
                            title: title.clone(),
                            lines,
                            palette,
                            highlights,
                        };
                        app.update(cx, |app, cx| {
                            app.copy_code_as_image(payload, cx);
                        })
                        .ok();
                    },
                ),
            );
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

        menu
    }
}
