//! Shared host-backed file export and Markdown preview dialog helpers reused
//! across `githunk-workbench` and UI plugins.

use std::cell::Cell;
use std::path::PathBuf;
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

pub use githunk_core::extract_code_excerpt_from_rows;
pub use githunk_diff::{
    extract_code_excerpt_from_full_patch, extract_code_excerpt_from_source_lines,
};
