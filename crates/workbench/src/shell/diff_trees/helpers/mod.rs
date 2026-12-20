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
    patch: &str,
    cx: &mut Context<DiffState>,
) {
    if let Some(pos) = ui::first_diff_change_position(patch, state.files()) {
        let lead_line = pos.line().saturating_sub(3).max(1);
        let lead_pos = gpui_kit::component::diff::DiffLinePosition::new(
            pos.path().clone(),
            pos.side(),
            lead_line,
        );
        if state.has_line(&lead_pos) {
            state.scroll_to_line(lead_pos, cx);
        } else {
            state.scroll_to_line(pos, cx);
        }
    } else {
        state.next_change(cx);
    }
}

pub async fn load_worktree_changes_diff(
    read: Rc<dyn githunk_backend::AsyncRepoReadService>,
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
            return combine_change_diffs(target, vec![submodule_diff]);
        }
        let preview = read
            .load_repo_file_content(context.clone(), change.path.clone())
            .await
            .map_err(|error| error.to_string())?;
        if let githunk_core::RepoFilePreviewContent::Text { text, .. } = preview.content {
            let stages = read
                .load_conflict_stages(context.clone(), change.path.clone())
                .await
                .ok();
            let path_str = change.path.display().to_string();
            let display_text = ensure_display_trailing_newline(&text);
            let diff_file = match DiffFile::parse_conflicts(path_str.clone(), display_text.as_ref())
            {
                Ok(parsed) if !parsed.conflicts().is_empty() => {
                    apply_extra_language_override(parsed)
                }
                _ => apply_extra_language_override(DiffFile::unchanged(
                    path_str,
                    display_text.as_ref(),
                )),
            };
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
                    markdown_preview: None,
                    markdown_before: None,
                    conflict_stages: stages,
                },
                vec![diff_file],
            ));
        }
    }
    let diffs = read
        .load_worktree_file_diffs(context.clone(), changes.to_vec(), staged)
        .await
        .map_err(|error| error.to_string())?;
    combine_change_diffs(target, diffs)
}

pub async fn load_commit_changes_diff(
    read: Rc<dyn githunk_backend::AsyncRepoReadService>,
    context: &githunk_core::RepoContext,
    oid: &[u8; 20],
    target: &ActiveDiff,
    changes: &[FileChange],
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    let diffs = read
        .load_commit_file_diffs(context.clone(), *oid, changes.to_vec())
        .await
        .map_err(|error| error.to_string())?;
    combine_change_diffs(target, diffs)
}

pub async fn load_comparison_changes_diff(
    read: Rc<dyn githunk_backend::AsyncRepoReadService>,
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
        Comparison::Worktree { oid } => {
            read.load_commit_worktree_file_diffs(context.clone(), oid, changes.to_vec())
                .await
        }
    }
    .map_err(|error| error.to_string())?;
    combine_change_diffs(
        &ActiveDiff::Comparison {
            comparison: target,
            path: path.to_path_buf(),
        },
        diffs,
    )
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
        let parse_source = if diff.full_patch.trim().is_empty() {
            diff.patch.as_str()
        } else {
            diff.full_patch.as_str()
        };
        let files = if parse_source.trim().is_empty() {
            Vec::new()
        } else {
            let display_patch = prepare_display_patch(parse_source);
            DiffFile::parse(display_patch.as_ref())
                .map_err(|error| t!("commit.cannot_parse_diff", error = error).to_string())?
                .into_iter()
                .map(apply_extra_language_override)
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
    let parse_source = if full_patch.trim().is_empty() {
        patch.as_str()
    } else {
        full_patch.as_str()
    };
    let files = if parse_source.trim().is_empty() {
        Vec::new()
    } else {
        let display_patch = prepare_display_patch(parse_source);
        DiffFile::parse(display_patch.as_ref())
            .map_err(|error| t!("commit.cannot_parse_diff", error = error).to_string())?
            .into_iter()
            .map(apply_extra_language_override)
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
            markdown_preview,
            markdown_before,
            conflict_stages: None,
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

/// Maximum total source bytes before disabling Tree-sitter syntax highlighting
/// in the diff viewer to keep rendering responsive on large/generated files.
pub const MAX_SYNTAX_HIGHLIGHT_BYTES: usize = 512 * 1024;

/// Maximum single-line byte length before disabling Tree-sitter syntax highlighting
/// (e.g., minified JS/CSS/JSON bundles).
pub const MAX_SYNTAX_HIGHLIGHT_LINE_BYTES: usize = 2048;

pub fn exceeds_syntax_highlight_limits(text: &str) -> bool {
    text.len() > MAX_SYNTAX_HIGHLIGHT_BYTES
        || text
            .lines()
            .any(|line| line.len() > MAX_SYNTAX_HIGHLIGHT_LINE_BYTES)
}

/// Returns `true` when every parsed file has displayable lines but zero
/// additions and zero deletions (e.g., a pure rename with identical content).
/// Keeping `context_lines` disabled for these files ensures both sides display
/// the complete file identically instead of collapsing all lines.
pub fn is_unchanged_two_sided_diff(files: &[DiffFile]) -> bool {
    !files.is_empty()
        && files.iter().all(|file| {
            file.additions() == 0 && file.deletions() == 0 && file.source_lines().next().is_some()
        })
}

pub fn should_bypass_syntax_highlighting(files: &[DiffFile]) -> bool {
    let mut total_bytes = 0usize;
    for file in files {
        for (_, text) in file.source_lines() {
            let line = text.as_ref();
            if line.len() > MAX_SYNTAX_HIGHLIGHT_LINE_BYTES || line.contains("… [truncated ") {
                return true;
            }
            total_bytes = total_bytes.saturating_add(line.len());
            if total_bytes > MAX_SYNTAX_HIGHLIGHT_BYTES {
                return true;
            }
        }
    }
    false
}

/// Strips `\ No newline at end of file` metadata lines from the unified patch
/// string passed to `DiffFile::parse` for display, so `gpui-component` does not
/// render the "No newline at end of file" row. The raw `FileDiff.patch` and
/// `FileDiff.full_patch` remain intact for `git apply` / partial staging.
#[cfg(any(test, feature = "test-support"))]
pub fn strip_no_newline_markers_for_display(patch: &str) -> std::borrow::Cow<'_, str> {
    const MARKER: &str = "\\ No newline at end of file";
    if !patch.contains(MARKER) {
        return std::borrow::Cow::Borrowed(patch);
    }
    let mut filtered = String::with_capacity(patch.len());
    for line in patch.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == MARKER {
            continue;
        }
        filtered.push_str(line);
    }
    std::borrow::Cow::Owned(filtered)
}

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
    match extra_language_for_path(file.path().as_str()) {
        Some(language) => {
            register_extra_languages();
            file.with_language(language)
        }
        None => file,
    }
}

pub use githunk_ui::ui::conflict_editor::step_sorted_line_numbers;

#[derive(Clone, Copy)]
struct ParsedPatchLine {
    old_line: Option<usize>,
    new_line: Option<usize>,
}

fn parse_hunk_starts(header: &str) -> Option<(usize, usize)> {
    let rest = header.strip_prefix("@@ -")?;
    let end = rest.find(" @@")?;
    let (old_part, new_part) = rest[..end].split_once(" +")?;
    let old_start = old_part.split(',').next()?.parse::<usize>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<usize>().ok()?;
    Some((old_start, new_start))
}

fn parse_patch_lines_for_file(patch: &str, target_path: &str) -> Vec<ParsedPatchLine> {
    let mut section_matches = true;
    let mut saw_diff_header = false;
    let mut parsed = Vec::new();
    let mut old_line: Option<usize> = None;
    let mut new_line: Option<usize> = None;

    for raw_line in patch.lines() {
        if let Some(rest) = raw_line.strip_prefix("diff --git ") {
            saw_diff_header = true;
            let normalized = rest.split(" b/").nth(1).unwrap_or(rest);
            section_matches = normalized == target_path;
            old_line = None;
            new_line = None;
            continue;
        }
        if saw_diff_header && !section_matches {
            continue;
        }
        if let Some((o, n)) = parse_hunk_starts(raw_line) {
            old_line = Some(o);
            new_line = Some(n);
            continue;
        }
        let (Some(old), Some(new)) = (old_line, new_line) else {
            continue;
        };
        if let Some(first) = raw_line.as_bytes().first().copied() {
            match first {
                b' ' => {
                    parsed.push(ParsedPatchLine {
                        old_line: Some(old.max(1)),
                        new_line: Some(new.max(1)),
                    });
                    old_line = Some(old + 1);
                    new_line = Some(new + 1);
                }
                b'-' => {
                    parsed.push(ParsedPatchLine {
                        old_line: Some(old.max(1)),
                        new_line: None,
                    });
                    old_line = Some(old + 1);
                }
                b'+' => {
                    parsed.push(ParsedPatchLine {
                        old_line: None,
                        new_line: Some(new.max(1)),
                    });
                    new_line = Some(new + 1);
                }
                _ => {}
            }
        }
    }
    parsed
}

pub fn next_diff_cursor_position(
    state: &DiffState,
    current: Option<&DiffLinePosition>,
    patch: Option<&str>,
    delta: isize,
) -> Option<DiffLinePosition> {
    let files = state.files();
    if files.is_empty() {
        return None;
    }
    let file = current
        .and_then(|pos| files.iter().find(|f| f.path() == pos.path()))
        .unwrap_or(&files[0]);
    let path = file.path().clone();
    let parsed_lines = patch
        .map(|raw| parse_patch_lines_for_file(raw, path.as_str()))
        .unwrap_or_default();

    let single_column = matches!(
        file.status(),
        gpui_kit::component::diff::DiffFileStatus::Unchanged
            | gpui_kit::component::diff::DiffFileStatus::Conflicted
    );
    let ordered: Vec<DiffLinePosition> = if state.mode() == DiffMode::Split && !single_column {
        let modified_lines: Vec<DiffLinePosition> = file
            .source_lines()
            .filter(|(pos, _)| pos.side() == DiffSide::Modified)
            .map(|(pos, _)| pos)
            .collect();
        let target_side = match current.map(DiffLinePosition::side) {
            Some(side) => side,
            None if !modified_lines.is_empty() => DiffSide::Modified,
            None => DiffSide::Original,
        };
        if target_side == DiffSide::Modified {
            modified_lines
        } else if !parsed_lines.is_empty() {
            let mut seen = HashSet::new();
            parsed_lines
                .iter()
                .filter_map(|line| {
                    let old_no = line.old_line?;
                    if !seen.insert(old_no) {
                        return None;
                    }
                    let pos = DiffLinePosition::new(path.clone(), DiffSide::Original, old_no);
                    state.has_line(&pos).then_some(pos)
                })
                .collect()
        } else {
            let max_line = current
                .map(DiffLinePosition::line)
                .unwrap_or(1)
                .max(
                    modified_lines
                        .last()
                        .map(DiffLinePosition::line)
                        .unwrap_or(0),
                )
                .saturating_add(64);
            (1..=max_line)
                .filter_map(|line| {
                    let pos = DiffLinePosition::new(path.clone(), DiffSide::Original, line);
                    state.has_line(&pos).then_some(pos)
                })
                .collect()
        }
    } else {
        file.source_lines().map(|(pos, _)| pos).collect()
    };

    if ordered.is_empty() {
        return None;
    }

    let current_ix = current.filter(|pos| pos.path() == &path).and_then(|pos| {
        ordered
            .iter()
            .position(|candidate| candidate == pos)
            .or_else(|| {
                if state.mode() != DiffMode::Split && pos.side() == DiffSide::Original {
                    let mapped_new = parsed_lines.iter().find_map(|entry| {
                        (entry.old_line == Some(pos.line()))
                            .then_some(entry.new_line)
                            .flatten()
                    });
                    mapped_new.and_then(|new_no| {
                        ordered.iter().position(|candidate| {
                            candidate.side() == DiffSide::Modified && candidate.line() == new_no
                        })
                    })
                } else {
                    None
                }
            })
    });

    let next_ix = match current_ix {
        Some(ix) => ix.saturating_add_signed(delta).min(ordered.len() - 1),
        None if delta >= 0 => 0,
        None => ordered.len() - 1,
    };
    Some(ordered[next_ix].clone())
}
