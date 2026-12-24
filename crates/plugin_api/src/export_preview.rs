//! Shared host-backed file export and Markdown preview dialog helpers reused
//! across `githunk-workbench` and UI plugins.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_platform::AppHost;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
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

/// Returns a non-colliding path inside `dir` for `filename` using standard OS
/// numbering (`name (1).ext`, `name (2).ext`, ...) when the file already exists.
pub fn resolve_unique_export_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    #[cfg(target_family = "wasm")]
    {
        candidate
    }
    #[cfg(not(target_family = "wasm"))]
    {
        if !candidate.exists() {
            return candidate;
        }
        let file_path = Path::new(filename);
        let stem = file_path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(filename);
        let ext = file_path.extension().and_then(|e| e.to_str());
        for index in 1..10_000usize {
            let next_name = match ext {
                Some(ext) if !ext.is_empty() => format!("{stem} ({index}).{ext}"),
                _ => format!("{stem} ({index})"),
            };
            let next_path = dir.join(next_name);
            if !next_path.exists() {
                return next_path;
            }
        }
        candidate
    }
}

/// Writes `bytes` directly to `preferred_dir` (deduplicating colliding names)
/// when provided on a local-filesystem host, otherwise falls back to
/// [`export_file_bytes_with_host_cb`].
pub fn export_file_bytes_to_dir_or_prompt(
    log_scope: &'static str,
    preferred_dir: Option<PathBuf>,
    filename: String,
    bytes: Vec<u8>,
    host: Arc<dyn AppHost>,
    on_result: Option<ExportResultCallback>,
    cx: &mut App,
) {
    let trimmed_dir = preferred_dir.filter(|p| !p.as_os_str().is_empty());
    if host.capabilities().can_pick_local_paths
        && let Some(dir) = trimmed_dir
    {
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let dest = resolve_unique_export_path(&dir, &filename);
                    match host.write_exported_file(&dest, &bytes) {
                        Ok(()) => Ok(dest),
                        Err(error) => Err((dest, error.to_string())),
                    }
                })
                .await;
            match &result {
                Ok(dest) => log::info!("[{log_scope}] export {}", dest.display()),
                Err((dest, msg)) => {
                    log::warn!("[{log_scope}] export-failed {}: {msg}", dest.display());
                }
            }
            if let Some(cb) = on_result {
                cb(result);
            }
        })
        .detach();
        return;
    }
    export_file_bytes_with_host_cb(log_scope, filename, bytes, host, on_result, cx);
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
    open_markdown_preview_dialog_with_dir(
        id_prefix, log_scope, None, filename, markdown, labels, host, None, window, cx,
    );
}

/// Variant of [`open_markdown_preview_dialog`] that exports directly into
/// `preferred_dir` (when configured) and invokes `on_export_result`.
#[allow(clippy::too_many_arguments)]
pub fn open_markdown_preview_dialog_with_dir(
    id_prefix: &'static str,
    log_scope: &'static str,
    preferred_dir: Option<PathBuf>,
    filename: String,
    markdown: String,
    labels: MarkdownPreviewLabels,
    host: Arc<dyn AppHost>,
    on_export_result: Option<ExportResultCallback>,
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
        let dir_for_export = preferred_dir.clone();
        let cb_for_export = on_export_result.clone();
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
                                export_file_bytes_to_dir_or_prompt(
                                    log_scope,
                                    dir_for_export.clone(),
                                    file_for_export.clone(),
                                    md_for_export.as_bytes().to_vec(),
                                    Arc::clone(&host_for_export),
                                    cb_for_export.clone(),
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

pub use githunk_core::extract_code_excerpt_from_rows;
pub use githunk_diff::{
    extract_code_excerpt_from_full_patch, extract_code_excerpt_from_source_lines,
};

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn resolve_unique_export_path_deduplicates_with_os_suffix() {
        let dir =
            std::env::temp_dir().join(format!("githunk-export-unique-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let first = resolve_unique_export_path(&dir, "report.md");
        assert_eq!(first, dir.join("report.md"));
        std::fs::write(&first, b"1").expect("write first");

        let second = resolve_unique_export_path(&dir, "report.md");
        assert_eq!(second, dir.join("report (1).md"));
        std::fs::write(&second, b"2").expect("write second");

        let third = resolve_unique_export_path(&dir, "report.md");
        assert_eq!(third, dir.join("report (2).md"));

        let no_ext = dir.join("notes");
        std::fs::write(&no_ext, b"n").expect("write no_ext");
        assert_eq!(
            resolve_unique_export_path(&dir, "notes"),
            dir.join("notes (1)")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
