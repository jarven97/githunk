use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::{ChangeKind, CommitPair, DiffRow, FileChange, LineKind};
use githunk_logger::app_log;
use githunk_platform::AppHost;
use githunk_plugin_review_api::{ReviewComment, ReviewTarget};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{DiffFile, DiffSide};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{
    App, ClipboardItem, ParentElement as _, SharedString, Styled as _, Window, div, px,
};

pub fn format_repo_breadcrumb(root_name: &str, submodule_path: Option<&str>) -> String {
    match submodule_path.map(str::trim).filter(|sub| !sub.is_empty()) {
        Some(sub) => format!("{root_name} / {sub}"),
        None => root_name.to_owned(),
    }
}

pub fn submodule_relative_path(
    root_path: &Path,
    work_dir: &Path,
    has_parent_stack: bool,
) -> Option<String> {
    if !has_parent_stack {
        return None;
    }
    let canonical_root = githunk_platform::normalize_lexical_path(root_path);
    let canonical_work = githunk_platform::normalize_lexical_path(work_dir);
    let rel = canonical_work.strip_prefix(&canonical_root).ok()?;
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    (!rel_str.is_empty()).then_some(rel_str)
}

pub fn join_safe_submodule_dir(root: &Path, submodule_path: Option<&str>) -> Option<PathBuf> {
    match submodule_path.map(str::trim).filter(|sub| !sub.is_empty()) {
        Some(sub) => {
            let rel = Path::new(sub);
            if rel.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            }) {
                return None;
            }
            Some(root.join(rel))
        }
        None => Some(root.to_path_buf()),
    }
}

pub fn export_file_bytes_with_host(
    log_scope: &'static str,
    filename: String,
    bytes: Vec<u8>,
    host: Arc<dyn AppHost>,
    cx: &mut App,
) {
    if !host.capabilities().can_pick_local_paths {
        let dest = PathBuf::from(&filename);
        match host.write_exported_file(&dest, &bytes) {
            Ok(()) => {
                app_log::info(log_scope, "export", dest.display().to_string());
            }
            Err(error) => {
                app_log::warn(
                    log_scope,
                    "export-failed",
                    format!("{}: {error}", dest.display()),
                );
            }
        }
        return;
    }

    let initial_dir = host
        .default_export_dir()
        .unwrap_or_else(|| PathBuf::from("."));
    let receiver = cx.prompt_for_new_path(&initial_dir, Some(&filename));
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(dest))) = receiver.await else {
            return;
        };
        let write_path = dest.clone();
        let result = cx
            .background_executor()
            .spawn(async move { host.write_exported_file(&write_path, &bytes) })
            .await;
        match result {
            Ok(()) => {
                app_log::info(log_scope, "export", dest.display().to_string());
            }
            Err(error) => {
                app_log::warn(
                    log_scope,
                    "export-failed",
                    format!("{}: {error}", dest.display()),
                );
            }
        }
    })
    .detach();
}

pub fn open_markdown_preview_dialog(
    title: String,
    filename: String,
    markdown: String,
    host: Arc<dyn AppHost>,
    window: &mut Window,
    cx: &mut App,
) {
    let md_shared: SharedString = markdown.clone().into();
    let dialog_title = crate::t!("markdown_preview.title", name = title).to_string();
    let dialog_id = Rc::new(std::cell::Cell::new(None));
    let dialog_id_for_close = dialog_id.clone();
    let opened_id = window.open_dialog(cx, move |dialog, _window, cx| {
        let dialog_id_for_close = dialog_id_for_close.clone();
        let colors = cx.theme().colors;
        let md_for_copy = markdown.clone();
        let md_for_export = markdown.clone();
        let file_for_export = filename.clone();
        let host_for_export = host.clone();
        dialog
            .title(dialog_title.clone())
            .w(px(760.0))
            .child(
                div()
                    .w_full()
                    .max_h(gpui_kit::rems(32.5))
                    .overflow_y_scrollbar()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.background)
                    .child(
                        TextView::markdown("workbench-markdown-preview-body", md_shared.clone())
                            .selectable(true),
                    ),
            )
            .footer(
                div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("workbench-preview-copy")
                            .icon(Icon::new(AssetIconName::Copy))
                            .label(crate::t!("markdown_preview.copy").to_string())
                            .ghost()
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    md_for_copy.clone(),
                                ));
                            }),
                    )
                    .child(
                        Button::new("workbench-preview-export")
                            .icon(Icon::new(AssetIconName::Download))
                            .label(crate::t!("markdown_preview.export").to_string())
                            .secondary()
                            .on_click(move |_, _, cx| {
                                export_file_bytes_with_host(
                                    "markdown",
                                    file_for_export.clone(),
                                    md_for_export.as_bytes().to_vec(),
                                    host_for_export.clone(),
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("workbench-preview-close")
                            .label(crate::t!("common.close").to_string())
                            .primary()
                            .on_click(move |_, window, cx| {
                                if let Some(id) = dialog_id_for_close.get() {
                                    window.close_dialog_by_id(id, cx);
                                } else {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
    dialog_id.set(Some(opened_id));
}

pub fn extract_code_excerpt_from_diff_files(
    files: &[DiffFile],
    path: &str,
    side: Option<&str>,
    start_line: Option<u32>,
    end_line: Option<u32>,
) -> Option<String> {
    const CONTEXT_PADDING: usize = 2;
    const MAX_EXCERPT_LINES: usize = 24;

    let start = start_line? as usize;
    let end = end_line.unwrap_or(start as u32).max(start as u32) as usize;

    let file = files.iter().find(|f| f.path().as_str() == path)?;
    let source_lines: Vec<(DiffSide, usize, String)> = file
        .source_lines()
        .map(|(pos, text)| {
            (
                pos.side(),
                pos.line(),
                text.trim_end_matches(['\r', '\n']).to_owned(),
            )
        })
        .collect();
    if source_lines.is_empty() {
        return None;
    }

    let target_side = match side {
        Some("original") => Some(DiffSide::Original),
        Some("modified") => Some(DiffSide::Modified),
        _ => None,
    };

    let find_bounds = |filter_side: Option<DiffSide>| -> Option<(usize, usize)> {
        let mut first = None;
        let mut last = None;
        for (idx, (line_side, line_no, _)) in source_lines.iter().enumerate() {
            if filter_side.is_some_and(|expected| *line_side != expected) {
                continue;
            }
            if *line_no >= start && *line_no <= end {
                first.get_or_insert(idx);
                last = Some(idx);
            }
        }
        Some((first?, last?))
    };

    let (first, last) = find_bounds(target_side).or_else(|| {
        (target_side == Some(DiffSide::Original))
            .then(|| find_bounds(None))
            .flatten()
    })?;

    let window_start = first.saturating_sub(CONTEXT_PADDING);
    let mut window_end = (last + CONTEXT_PADDING + 1).min(source_lines.len());
    if window_end.saturating_sub(window_start) > MAX_EXCERPT_LINES {
        window_end = (window_start + MAX_EXCERPT_LINES).min(source_lines.len());
    }

    let lines: Vec<&str> = source_lines[window_start..window_end]
        .iter()
        .map(|(_, _, content)| content.as_str())
        .collect();

    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub fn extract_code_excerpt_from_rows(
    rows: &[DiffRow],
    side: Option<&str>,
    start_line: Option<u32>,
    end_line: Option<u32>,
) -> Option<String> {
    const CONTEXT_PADDING: usize = 2;
    const MAX_EXCERPT_LINES: usize = 24;

    let start = start_line?;
    let end = end_line.unwrap_or(start).max(start);

    let code_lines: Vec<(Option<u32>, Option<u32>, LineKind, &str)> = rows
        .iter()
        .filter_map(|row| match row {
            DiffRow::CodeLine {
                old_line,
                new_line,
                kind,
                content,
                ..
            } => Some((*old_line, *new_line, *kind, content.as_ref())),
            _ => None,
        })
        .collect();
    if code_lines.is_empty() {
        return None;
    }

    let mut first_match = None;
    let mut last_match = None;
    for (idx, (old_line, new_line, _, _)) in code_lines.iter().enumerate() {
        let matched = match side {
            Some("original") => old_line.is_some_and(|line| line >= start && line <= end),
            Some("modified") => new_line.is_some_and(|line| line >= start && line <= end),
            _ => {
                new_line.is_some_and(|line| line >= start && line <= end)
                    || old_line.is_some_and(|line| line >= start && line <= end)
            }
        };
        if matched {
            first_match.get_or_insert(idx);
            last_match = Some(idx);
        }
    }

    let first = first_match?;
    let last = last_match?;
    let window_start = first.saturating_sub(CONTEXT_PADDING);
    let mut window_end = (last + CONTEXT_PADDING + 1).min(code_lines.len());
    if window_end.saturating_sub(window_start) > MAX_EXCERPT_LINES {
        window_end = (window_start + MAX_EXCERPT_LINES).min(code_lines.len());
    }

    let lines: Vec<String> = code_lines[window_start..window_end]
        .iter()
        .map(|(_, _, _, content)| content.trim_end_matches(['\r', '\n']).to_owned())
        .collect();

    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn parse_oid_hex(hex: &str) -> Option<[u8; 20]> {
    let trimmed = hex.trim();
    if trimmed.len() != 40 || !trimmed.is_ascii() {
        return None;
    }
    let mut oid = [0_u8; 20];
    for (index, chunk) in trimmed.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let pair = std::str::from_utf8(chunk).ok()?;
        oid[index] = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(oid)
}

pub async fn extract_review_excerpts_async(
    bundle: &Rc<githunk_backend::RepoServiceBundle>,
    work_dir: Option<&Path>,
    target: &ReviewTarget,
    comments: &[ReviewComment],
) -> HashMap<String, String> {
    let mut excerpts = HashMap::new();
    if comments.is_empty() {
        return excerpts;
    }

    for comment in comments {
        if let Some(saved) = comment
            .code_excerpt
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            excerpts.insert(comment.id.clone(), saved.to_owned());
        }
    }

    let Some(work_dir) = work_dir else {
        return excerpts;
    };

    let mut seen_paths = HashSet::new();
    let mut changes = Vec::new();
    for comment in comments {
        if !excerpts.contains_key(&comment.id)
            && comment.start_line.is_some()
            && seen_paths.insert(comment.path.clone())
        {
            changes.push(FileChange {
                path: PathBuf::from(&comment.path),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            });
        }
    }
    if changes.is_empty() {
        return excerpts;
    }

    let Ok(repo_ctx) = bundle.read.open_repo_context(work_dir.to_path_buf()).await else {
        return excerpts;
    };
    let diffs = match target {
        ReviewTarget::Commit { oid } => {
            let Some(oid) = parse_oid_hex(oid) else {
                return excerpts;
            };
            bundle
                .read
                .load_commit_file_diffs(repo_ctx, oid, changes)
                .await
        }
        ReviewTarget::CommitRange {
            base_oid,
            target_oid,
            ..
        } => {
            let (Some(base), Some(target)) = (parse_oid_hex(base_oid), parse_oid_hex(target_oid))
            else {
                return excerpts;
            };
            bundle
                .read
                .load_commit_pair_file_diffs(repo_ctx, CommitPair::new(base, target), changes)
                .await
        }
        ReviewTarget::PullRequest { head_oid, .. } => {
            let Some(oid) = parse_oid_hex(head_oid) else {
                return excerpts;
            };
            bundle
                .read
                .load_commit_file_diffs(repo_ctx, oid, changes)
                .await
        }
    };
    let Ok(diffs) = diffs else {
        return excerpts;
    };

    let diffs_by_path: HashMap<&Path, &[DiffRow]> = diffs
        .iter()
        .map(|diff| (diff.path.as_path(), diff.rows.as_slice()))
        .collect();

    for comment in comments {
        let Some(rows) = diffs_by_path.get(Path::new(&comment.path)) else {
            continue;
        };
        if let Some(excerpt) = extract_code_excerpt_from_rows(
            rows,
            comment.side.as_deref(),
            comment.start_line,
            comment.end_line,
        ) {
            excerpts.insert(comment.id.clone(), excerpt);
        }
    }

    excerpts
}
