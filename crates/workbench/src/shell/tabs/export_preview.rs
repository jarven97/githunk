use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_logger::app_log;
use githunk_platform::AppHost;
use githunk_plugin_review_api::{ReviewComment, ReviewTarget};
use gpui_kit::{App, Window};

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
    let cb: githunk_plugin_api::ExportResultCallback = Rc::new(move |res| match res {
        Ok(dest) => app_log::info(log_scope, "export", dest.display().to_string()),
        Err((dest, error)) => {
            app_log::warn(
                log_scope,
                "export-failed",
                format!("{}: {error}", dest.display()),
            );
        }
    });
    githunk_plugin_api::export_file_bytes_with_host_cb(
        log_scope,
        filename,
        bytes,
        host,
        Some(cb),
        cx,
    );
}

pub fn open_markdown_preview_dialog(
    title: String,
    filename: String,
    markdown: String,
    host: Arc<dyn AppHost>,
    window: &mut Window,
    cx: &mut App,
) {
    let labels = githunk_plugin_api::MarkdownPreviewLabels {
        dialog_title: crate::t!("markdown_preview.title", name = title).to_string(),
        copy: crate::t!("markdown_preview.copy").to_string(),
        export: crate::t!("markdown_preview.export").to_string(),
        close: crate::t!("common.close").to_string(),
    };
    githunk_plugin_api::open_markdown_preview_dialog(
        "workbench",
        "markdown",
        filename,
        markdown,
        labels,
        host,
        window,
        cx,
    );
}

pub use githunk_plugin_api::{
    extract_code_excerpt_from_full_patch, extract_code_excerpt_from_rows,
    extract_code_excerpt_from_source_lines,
};

pub async fn extract_review_excerpts_async(
    bundle: &Rc<githunk_backend::RepoServiceBundle>,
    work_dir: Option<&Path>,
    target: &ReviewTarget,
    comments: &[ReviewComment],
) -> HashMap<String, String> {
    githunk_plugin_review_api::extract_review_excerpts_async(
        bundle.as_ref(),
        work_dir,
        target,
        comments,
    )
    .await
}
