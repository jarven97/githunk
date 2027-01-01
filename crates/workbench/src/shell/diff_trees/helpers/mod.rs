mod selection_and_highlight;
pub use selection_and_highlight::*;
#[cfg(test)]
mod tests;

use super::*;

pub(crate) fn first_conflict_marker_offset(text: &str) -> Option<usize> {
    if text.starts_with("<<<<<<<") {
        Some(0)
    } else {
        text.find("\n<<<<<<<").map(|ix| ix + 1)
    }
}

pub(crate) fn scroll_diff_to_first_change(
    state: &mut DiffState,
    _patch: &str,
    cx: &mut Context<DiffState>,
) {
    if let Some(pos) = githunk_diff::first_change_position(state.files()) {
        let lead_line = pos.line().saturating_sub(3).max(1);
        let lead_pos = githunk_diff::DiffLinePosition::new(pos.path(), pos.side(), lead_line);
        if state.has_line(&lead_pos) {
            state.scroll_to_line(lead_pos, cx);
        } else {
            state.scroll_to_line(pos, cx);
        }
    } else {
        state.next_change(cx);
    }
}

async fn combine_change_diffs_in_background(
    #[allow(unused_variables)] bg: &gpui::BackgroundExecutor,
    target: ActiveDiff,
    diffs: Vec<FileDiff>,
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    #[cfg(all(not(target_family = "wasm"), not(any(test, feature = "test-support"))))]
    {
        githunk_executor::GithunkExecutor::global()
            .spawn_oneshot(githunk_executor::GithunkExecutorPool::Compute, move || {
                combine_change_diffs(&target, diffs)
            })
            .await
            .map_err(|_| "diff compute worker cancelled".to_string())?
    }
    #[cfg(any(target_family = "wasm", test, feature = "test-support"))]
    {
        bg.spawn(async move { combine_change_diffs(&target, diffs) })
            .await
    }
}

pub async fn load_worktree_changes_diff(
    read: Rc<dyn githunk_backend::AsyncRepoReadService>,
    bg: &gpui::BackgroundExecutor,
    context: &githunk_core::RepoContext,
    target: &ActiveDiff,
    changes: &[FileChange],
    staged: bool,
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    if changes.len() == 1 && changes[0].is_conflict() {
        let change = &changes[0];
        if let Some(submodule_diff) = read
            .load_submodule_conflict_diff(context.clone(), change.path.clone())
            .await
            .map_err(|error| error.to_string())?
        {
            return combine_change_diffs_in_background(bg, target.clone(), vec![submodule_diff])
                .await;
        }
        let preview = read
            .load_repo_file_content(context.clone(), change.path.clone())
            .await
            .map_err(|error| error.to_string())?;
        if let githunk_core::RepoFilePreviewContent::Text { text, .. } = preview.content {
            let stages = read
                .load_conflict_stages(context.clone(), change.path.clone())
                .await
                .ok()
                .or_else(|| {
                    Some(githunk_core::ConflictStages {
                        base: None,
                        current: None,
                        incoming: None,
                        working: Arc::clone(&text),
                    })
                });
            let path_str = change.path.display().to_string();
            let display_text = ensure_display_trailing_newline(&text);
            let diff_file = apply_extra_language_override(DiffFile::from_source(
                path_str,
                display_text.as_ref(),
            ));
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hasher::write(&mut hasher, change.path.as_os_str().as_encoded_bytes());
            std::hash::Hasher::write(&mut hasher, text.as_bytes());
            return Ok((
                FileDiff {
                    path: target.path().to_path_buf(),
                    old_path: change.old_path.clone(),
                    rows: Arc::new(Vec::new()),
                    patch: Arc::new(String::new()),
                    full_patch: Arc::new(String::new()),
                    added: 0,
                    removed: 0,
                    fingerprint: std::hash::Hasher::finish(&hasher),
                    submodule: None,
                    image: None,
                    binary: None,
                    markdown_preview: None,
                    markdown_before: None,
                    conflict_stages: stages,
                    encoding: githunk_core::TextEncoding::Utf8,
                    raw_before: None,
                    raw_after: None,
                },
                vec![diff_file],
            ));
        }
    }
    let diffs = read
        .load_worktree_file_diffs(context.clone(), changes.to_vec(), staged)
        .await
        .map_err(|error| error.to_string())?;
    combine_change_diffs_in_background(bg, target.clone(), diffs).await
}

pub async fn load_commit_changes_diff(
    read: Rc<dyn githunk_backend::AsyncRepoReadService>,
    bg: &gpui::BackgroundExecutor,
    context: &githunk_core::RepoContext,
    oid: &[u8; 20],
    target: &ActiveDiff,
    changes: &[FileChange],
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    let diffs = read
        .load_commit_file_diffs(context.clone(), *oid, changes.to_vec())
        .await
        .map_err(|error| error.to_string())?;
    combine_change_diffs_in_background(bg, target.clone(), diffs).await
}

pub async fn load_comparison_changes_diff(
    read: Rc<dyn githunk_backend::AsyncRepoReadService>,
    bg: &gpui::BackgroundExecutor,
    context: &githunk_core::RepoContext,
    target: Comparison,
    path: &Path,
    changes: &[FileChange],
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    let diffs = match target {
        Comparison::Commits(pair) => {
            read.load_commit_pair_file_diffs(context.clone(), pair, changes.to_vec())
                .await
        }
        Comparison::WorkingTree { oid } => {
            read.load_commit_worktree_file_diffs(context.clone(), oid, changes.to_vec())
                .await
        }
    }
    .map_err(|error| error.to_string())?;
    combine_change_diffs_in_background(
        bg,
        ActiveDiff::Comparison {
            comparison: target,
            path: path.to_path_buf(),
        },
        diffs,
    )
    .await
}

pub fn combine_change_diffs(
    target: &ActiveDiff,
    mut diffs: Vec<FileDiff>,
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    if diffs.len() == 1 {
        let mut diff = diffs.pop().expect("single diff");
        let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hasher::write(
            &mut fingerprint,
            target.path().as_os_str().as_encoded_bytes(),
        );
        std::hash::Hasher::write(&mut fingerprint, diff.path.as_os_str().as_encoded_bytes());
        if let Some(old_path) = &diff.old_path {
            std::hash::Hasher::write(&mut fingerprint, &[1]);
            std::hash::Hasher::write(&mut fingerprint, old_path.as_os_str().as_encoded_bytes());
        }
        std::hash::Hasher::write(&mut fingerprint, &[0]);
        std::hash::Hasher::write(&mut fingerprint, diff.patch.as_bytes());
        if diff.full_patch.is_empty() {
            diff.full_patch = Arc::clone(&diff.patch);
        }
        let parsed_from_full = !diff.full_patch.trim().is_empty();
        let parse_source = if parsed_from_full {
            diff.full_patch.as_str()
        } else {
            diff.patch.as_str()
        };
        let files = if parse_source.trim().is_empty() {
            Vec::new()
        } else {
            let display_patch = prepare_display_patch(parse_source);
            DiffFile::parse(display_patch.as_ref())
                .map_err(|error| t!("commit.cannot_parse_diff", error = error).to_string())?
                .into_iter()
                .map(|mut file| {
                    if parsed_from_full {
                        file.populate_full_lines_from_hunks();
                    }
                    apply_extra_language_override(file)
                })
                .collect()
        };
        diff.path = target.path().to_path_buf();
        diff.fingerprint = std::hash::Hasher::finish(&fingerprint);
        diff.conflict_stages = None;
        return Ok((diff, files));
    }
    let mut patch = String::new();
    let mut full_patch = String::new();
    let mut rows = Vec::new();
    let mut added = 0;
    let mut removed = 0;
    let mut submodule = None;
    let mut image = None;
    let mut markdown_preview = None;
    let mut markdown_before = None;
    let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hasher::write(
        &mut fingerprint,
        target.path().as_os_str().as_encoded_bytes(),
    );
    for diff in diffs {
        std::hash::Hasher::write(&mut fingerprint, diff.path.as_os_str().as_encoded_bytes());
        std::hash::Hasher::write(&mut fingerprint, &[0]);
        std::hash::Hasher::write(&mut fingerprint, diff.patch.as_bytes());
        if !patch.is_empty() && !patch.ends_with('\n') {
            patch.push('\n');
        }
        patch.push_str(&diff.patch);
        let source_full = if diff.full_patch.is_empty() {
            diff.patch.as_str()
        } else {
            diff.full_patch.as_str()
        };
        if !full_patch.is_empty() && !full_patch.ends_with('\n') {
            full_patch.push('\n');
        }
        full_patch.push_str(source_full);
        rows.extend(diff.rows.iter().cloned());
        added += diff.added;
        removed += diff.removed;
        if submodule.is_none() {
            submodule = diff.submodule;
        }
        if image.is_none() {
            image = diff.image;
        }
        if markdown_preview.is_none() {
            markdown_preview = diff.markdown_preview;
        }
        if markdown_before.is_none() {
            markdown_before = diff.markdown_before;
        }
    }
    let parsed_from_full = !full_patch.trim().is_empty();
    let parse_source = if parsed_from_full {
        full_patch.as_str()
    } else {
        patch.as_str()
    };
    let files = if parse_source.trim().is_empty() {
        Vec::new()
    } else {
        let display_patch = prepare_display_patch(parse_source);
        DiffFile::parse(display_patch.as_ref())
            .map_err(|error| t!("commit.cannot_parse_diff", error = error).to_string())?
            .into_iter()
            .map(|mut file| {
                if parsed_from_full {
                    file.populate_full_lines_from_hunks();
                }
                apply_extra_language_override(file)
            })
            .collect()
    };
    Ok((
        FileDiff {
            path: target.path().to_path_buf(),
            old_path: None,
            rows: Arc::new(rows),
            patch: Arc::new(patch),
            full_patch: Arc::new(full_patch),
            added,
            removed,
            fingerprint: std::hash::Hasher::finish(&fingerprint),
            submodule,
            image,
            binary: None,
            markdown_preview,
            markdown_before,
            conflict_stages: None,
            encoding: githunk_core::TextEncoding::Utf8,
            raw_before: None,
            raw_after: None,
        },
        files,
    ))
}

/// Ensures non-empty preview text ends with `\n` before handing it to
/// `gpui-component`'s `DiffFile`, suppressing its hardcoded "No newline at end of file"
/// footer row without changing line counts or underlying file content.
pub fn ensure_display_trailing_newline(text: &str) -> std::borrow::Cow<'_, str> {
    if text.is_empty() || text.ends_with('\n') {
        std::borrow::Cow::Borrowed(text)
    } else {
        let mut owned = String::with_capacity(text.len() + 1);
        owned.push_str(text);
        owned.push('\n');
        std::borrow::Cow::Owned(owned)
    }
}

pub use githunk_diff::{
    MAX_SYNTAX_HIGHLIGHT_BYTES, MAX_SYNTAX_HIGHLIGHT_LINE_BYTES, exceeds_syntax_highlight_limits,
    is_unchanged_two_sided_diff, should_bypass_syntax_highlighting,
};

/// Prepares a unified patch string for display-only `DiffFile::parse`:
/// - strips `\ No newline at end of file` metadata lines;
/// - normalizes Windows CRLF (`\r\n`) endings to LF so `DiffFile::source_lines()`
///   never leaks stray `\r` bytes into selection offsets;
/// - truncates oversized hunk body lines (> `MAX_DISPLAY_LINE_BYTES`) at safe UTF-8
///   boundaries while preserving hunk headers and line counts.
///
/// Raw `FileDiff.patch` and `FileDiff.full_patch` remain untouched for `git apply`.
pub fn prepare_display_patch(patch: &str) -> std::borrow::Cow<'_, str> {
    const MARKER: &str = "\\ No newline at end of file";
    let max_line = githunk_core::MAX_DISPLAY_LINE_BYTES;
    let needs_work = patch.contains(MARKER)
        || patch.contains('\r')
        || patch
            .split_inclusive('\n')
            .any(|line| line.len() > max_line + 2);
    if !needs_work {
        return std::borrow::Cow::Borrowed(patch);
    }
    let mut out = String::with_capacity(patch.len().min(512 * 1024));
    let mut in_hunk = false;
    for raw_line in patch.split_inclusive('\n') {
        let has_nl = raw_line.ends_with('\n');
        let trimmed = raw_line.trim_end_matches(['\r', '\n']);
        if trimmed == MARKER {
            continue;
        }
        if trimmed.starts_with("diff --git ") {
            in_hunk = false;
            out.push_str(trimmed);
            if has_nl {
                out.push('\n');
            }
            continue;
        }
        if trimmed.starts_with("@@ ") {
            in_hunk = true;
            out.push_str(trimmed);
            if has_nl {
                out.push('\n');
            }
            continue;
        }
        if in_hunk
            && let Some(prefix) = trimmed.as_bytes().first().copied()
            && matches!(prefix, b' ' | b'+' | b'-')
        {
            let body = &trimmed[1..];
            if body.len() > max_line {
                out.push(prefix as char);
                out.push_str(githunk_core::truncate_display_line(body).as_ref());
                if has_nl {
                    out.push('\n');
                }
                continue;
            }
        }
        out.push_str(trimmed);
        if has_nl {
            out.push('\n');
        }
    }
    std::borrow::Cow::Owned(out)
}

pub fn extra_language_for_path(path: &str) -> Option<&'static str> {
    let ext = Path::new(path).extension().and_then(|ext| ext.to_str())?;
    if ext.eq_ignore_ascii_case("vue") {
        Some("vue")
    } else if ext.eq_ignore_ascii_case("scss") || ext.eq_ignore_ascii_case("sass") {
        Some("scss")
    } else {
        None
    }
}

pub fn apply_extra_language_override(file: DiffFile) -> DiffFile {
    match extra_language_for_path(file.path()) {
        Some(language) => file.with_language(language),
        None => file,
    }
}

pub use githunk_ui::ui::conflict_editor::step_sorted_line_numbers;
