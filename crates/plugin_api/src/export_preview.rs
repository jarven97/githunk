//! Shared host-backed file export and Markdown preview dialog helpers reused
//! across `githunk-workbench` and UI plugins.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::DiffRow;
use githunk_platform::AppHost;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{DiffFile, DiffSide};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Icon, WindowExt as _};
use gpui_kit::{
    App, ClipboardItem, ParentElement as _, SharedString, Styled as _, Window, div, px,
};

/// Localized labels for [`open_markdown_preview_dialog`].
#[derive(Clone, Debug)]
pub struct MarkdownPreviewLabels {
    pub dialog_title: String,
    pub copy: String,
    pub export: String,
    pub close: String,
}

/// Callback invoked with the result of a host-backed file export.
pub type ExportResultCallback = Rc<dyn Fn(Result<PathBuf, (PathBuf, String)>)>;

/// Prompts for a destination path (or writes directly when the host cannot pick
/// local paths) and writes `bytes` using `host.write_exported_file`.
pub fn export_file_bytes_with_host(
    log_scope: &'static str,
    filename: String,
    bytes: Vec<u8>,
    host: Arc<dyn AppHost>,
    cx: &mut App,
) {
    export_file_bytes_with_host_cb(log_scope, filename, bytes, host, None, cx);
}

/// Variant of [`export_file_bytes_with_host`] that notifies `on_result` when
/// the export completes or fails.
pub fn export_file_bytes_with_host_cb(
    log_scope: &'static str,
    filename: String,
    bytes: Vec<u8>,
    host: Arc<dyn AppHost>,
    on_result: Option<ExportResultCallback>,
    cx: &mut App,
) {
    if !host.capabilities().can_pick_local_paths {
        let dest = PathBuf::from(&filename);
        match host.write_exported_file(&dest, &bytes) {
            Ok(()) => {
                log::info!("[{log_scope}] export {}", dest.display());
                if let Some(cb) = on_result {
                    cb(Ok(dest));
                }
            }
            Err(error) => {
                let msg = error.to_string();
                log::warn!("[{log_scope}] export-failed {}: {msg}", dest.display());
                if let Some(cb) = on_result {
                    cb(Err((dest, msg)));
                }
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
                log::info!("[{log_scope}] export {}", dest.display());
                if let Some(cb) = on_result {
                    cb(Ok(dest));
                }
            }
            Err(error) => {
                let msg = error.to_string();
                log::warn!("[{log_scope}] export-failed {}: {msg}", dest.display());
                if let Some(cb) = on_result {
                    cb(Err((dest, msg)));
                }
            }
        }
    })
    .detach();
}

/// Opens a modal Markdown preview dialog with Copy, Export, and Close actions.
#[allow(clippy::too_many_arguments)]
pub fn open_markdown_preview_dialog(
    id_prefix: &'static str,
    log_scope: &'static str,
    filename: String,
    markdown: String,
    labels: MarkdownPreviewLabels,
    host: Arc<dyn AppHost>,
    window: &mut Window,
    cx: &mut App,
) {
    let md_shared: SharedString = markdown.clone().into();
    let dialog_id = Rc::new(Cell::new(None));
    let dialog_id_for_close = Rc::clone(&dialog_id);
    let body_id = SharedString::from(format!("{id_prefix}-markdown-preview-body"));
    let copy_id = SharedString::from(format!("{id_prefix}-preview-copy"));
    let export_id = SharedString::from(format!("{id_prefix}-preview-export"));
    let close_id = SharedString::from(format!("{id_prefix}-preview-close"));
    let opened_id = window.open_dialog(cx, move |dialog, _window, cx| {
        let dialog_id_for_close = Rc::clone(&dialog_id_for_close);
        let colors = cx.theme().colors;
        let md_for_copy = markdown.clone();
        let md_for_export = markdown.clone();
        let file_for_export = filename.clone();
        let host_for_export = Arc::clone(&host);
        dialog
            .title(labels.dialog_title.clone())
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
                    .child(TextView::markdown(body_id.clone(), md_shared.clone()).selectable(true)),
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
                        Button::new(copy_id.clone())
                            .icon(Icon::new(AssetIconName::Copy))
                            .label(labels.copy.clone())
                            .ghost()
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    md_for_copy.clone(),
                                ));
                            }),
                    )
                    .child(
                        Button::new(export_id.clone())
                            .icon(Icon::new(AssetIconName::Download))
                            .label(labels.export.clone())
                            .secondary()
                            .on_click(move |_, _, cx| {
                                export_file_bytes_with_host(
                                    log_scope,
                                    file_for_export.clone(),
                                    md_for_export.as_bytes().to_vec(),
                                    Arc::clone(&host_for_export),
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new(close_id.clone())
                            .label(labels.close.clone())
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

/// Extracts a bounded code excerpt around `[start_line, end_line]` from rendered
/// [`DiffFile`] entries matching `path`.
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

/// Extracts a bounded code excerpt around `[start_line, end_line]` from unified
/// [`DiffRow`] slices.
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

    let code_lines: Vec<(Option<u32>, Option<u32>, &str)> = rows
        .iter()
        .filter_map(|row| match row {
            DiffRow::CodeLine {
                old_line,
                new_line,
                content,
                ..
            } => Some((*old_line, *new_line, content.as_ref())),
            _ => None,
        })
        .collect();
    if code_lines.is_empty() {
        return None;
    }

    let mut first_match = None;
    let mut last_match = None;
    for (idx, (old_line, new_line, _)) in code_lines.iter().enumerate() {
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
        .map(|(_, _, content)| content.trim_end_matches(['\r', '\n']).to_owned())
        .collect();

    (!lines.is_empty()).then(|| lines.join("\n"))
}
