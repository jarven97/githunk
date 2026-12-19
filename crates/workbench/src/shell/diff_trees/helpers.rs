use super::*;

pub(super) fn first_conflict_marker_offset(text: &str) -> Option<usize> {
    if text.starts_with("<<<<<<<") {
        Some(0)
    } else {
        text.find("\n<<<<<<<").map(|ix| ix + 1)
    }
}

pub(super) fn scroll_diff_to_first_change(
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
    context: &githunk_git_types::RepoContext,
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
        if let githunk_git_types::RepoFilePreviewContent::Text { text, .. } = preview.content {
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
    context: &githunk_git_types::RepoContext,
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
    context: &githunk_git_types::RepoContext,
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
            file.additions() == 0
                && file.deletions() == 0
                && file.source_lines().next().is_some()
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
    let max_line = githunk_review_model::MAX_DISPLAY_LINE_BYTES;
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
                out.push_str(githunk_review_model::truncate_display_line(body).as_ref());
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

pub fn format_line_range_label(start: usize, end: usize) -> String {
    let lo = start.min(end).max(1);
    let hi = start.max(end).max(lo);
    if hi > lo {
        format!("L{lo}–L{hi}")
    } else {
        format!("L{lo}")
    }
}

pub fn normalize_diff_line_range(
    range: &DiffLineRange,
    files: &[DiffFile],
) -> (DiffSide, usize, usize) {
    if range.side() == range.end_side() {
        let start = range.start().min(range.end()).max(1);
        let end = range.start().max(range.end()).max(start);
        return (range.side(), start, end);
    }
    let end = range.end().max(1);
    let end_side = range.end_side();
    let (mut min_line, mut max_line) = (end, end);
    if let Some(file) = files.iter().find(|f| f.path() == range.path()) {
        let mut inside = false;
        for (pos, _) in file.source_lines() {
            let is_start = pos.side() == range.side() && pos.line() == range.start();
            let is_end = pos.side() == end_side && pos.line() == end;
            if is_start || is_end {
                inside = !inside;
                if pos.side() == end_side {
                    min_line = min_line.min(pos.line());
                    max_line = max_line.max(pos.line());
                }
                if !inside {
                    break;
                }
            } else if inside && pos.side() == end_side {
                min_line = min_line.min(pos.line());
                max_line = max_line.max(pos.line());
            }
        }
    }
    (end_side, min_line, max_line.max(min_line))
}

pub(super) fn side_lines_match_path(side_lines: &ui::SideLinesCache, active_path: &str) -> bool {
    let any_entry = side_lines
        .modified
        .first()
        .or_else(|| side_lines.original.first());
    any_entry.is_some_and(|(pos, _)| pos.path().as_str() == active_path)
}

pub(super) fn collect_side_lines_for_path(
    active_path: &str,
    patch: Option<&str>,
    files: &[DiffFile],
) -> ui::SideLinesCache {
    if let Some(patch_str) = patch
        && !patch_str.is_empty()
    {
        let cache = ui::SideLinesCache::from_patch(patch_str, files);
        if side_lines_match_path(&cache, active_path) {
            return cache;
        }
    }
    let mut cache = ui::SideLinesCache::default();
    if let Some(file) = files.iter().find(|f| f.path().as_str() == active_path) {
        for (pos, text) in file.source_lines() {
            let entry = (pos.clone(), text.to_string());
            match pos.side() {
                DiffSide::Original => cache.original.push(entry),
                DiffSide::Modified => cache.modified.push(entry),
            }
        }
    }
    cache
}

fn line_distance_to_hints(
    start_line: usize,
    end_line: usize,
    drag_endpoints: Option<(&DiffLinePosition, &DiffLinePosition)>,
    cursor_hint: Option<&DiffLinePosition>,
) -> usize {
    if let Some((anchor, focus)) = drag_endpoints {
        let hint_lo = anchor.line().min(focus.line());
        let hint_hi = anchor.line().max(focus.line());
        return start_line.abs_diff(hint_lo) + end_line.abs_diff(hint_hi);
    }
    if let Some(cursor) = cursor_hint {
        let c = cursor.line();
        if (start_line..=end_line).contains(&c) {
            return 0;
        }
        return c.abs_diff(start_line).min(c.abs_diff(end_line));
    }
    usize::MAX / 4
}

fn split_selected_text_lines(selected_text: &str) -> (Vec<&str>, bool) {
    let trailing_newline = selected_text.ends_with('\n');
    let without_trailing_nl = selected_text
        .strip_suffix("\r\n")
        .or_else(|| selected_text.strip_suffix('\n'))
        .unwrap_or(selected_text);
    let parts = without_trailing_nl
        .split('\n')
        .map(|part| part.strip_suffix('\r').unwrap_or(part))
        .collect();
    (parts, trailing_newline)
}

#[allow(clippy::too_many_arguments)]
pub fn resolve_code_selection_range(
    active_path: &str,
    selected_lines: Option<DiffLineRange>,
    selected_text: &str,
    drag_endpoints: Option<(&DiffLinePosition, &DiffLinePosition)>,
    original_lines: &[(DiffLinePosition, String)],
    modified_lines: &[(DiffLinePosition, String)],
    preferred_side: DiffSide,
    cursor_hint: Option<&DiffLinePosition>,
    files: &[DiffFile],
) -> Option<DiffLineRange> {
    if let Some(range) = selected_lines
        && range.path().as_str() == active_path
    {
        let (side, lo, hi) = normalize_diff_line_range(&range, files);
        return Some(DiffLineRange::new(active_path.to_string(), side, lo, hi));
    }

    if selected_text.is_empty() {
        return None;
    }

    let scoped_drag = drag_endpoints
        .filter(|(a, b)| a.path().as_str() == active_path && b.path().as_str() == active_path);
    let (parts, trailing_newline) = split_selected_text_lines(selected_text);
    if parts.is_empty() {
        return None;
    }

    let primary_side = scoped_drag.map(|(a, _)| a.side()).unwrap_or(preferred_side);
    let other_side = match primary_side {
        DiffSide::Original => DiffSide::Modified,
        DiffSide::Modified => DiffSide::Original,
    };
    let candidate_sides = [primary_side, other_side];

    let mut best_match: Option<(usize, DiffSide, usize, usize)> = None;
    for side in candidate_sides {
        let lines = match side {
            DiffSide::Original => original_lines,
            DiffSide::Modified => modified_lines,
        };
        if lines.is_empty() {
            continue;
        }
        let side_drag = scoped_drag.filter(|(a, _)| a.side() == side);
        let side_cursor =
            cursor_hint.filter(|c| c.side() == side && c.path().as_str() == active_path);

        if parts.len() == 1 {
            let needle = parts[0];
            for (pos, line_text) in lines {
                if !needle.is_empty() && !line_text.contains(needle) {
                    continue;
                }
                if needle.is_empty() && !line_text.is_empty() {
                    continue;
                }
                let dist = line_distance_to_hints(pos.line(), pos.line(), side_drag, side_cursor);
                let replace = best_match.is_none_or(|(best_dist, best_side, _, _)| {
                    (side == primary_side && best_side != primary_side) || dist < best_dist
                });
                if replace {
                    best_match = Some((dist, side, pos.line(), pos.line()));
                }
            }
        } else if lines.len() >= parts.len() {
            for start_ix in 0..=lines.len() - parts.len() {
                let first = &lines[start_ix];
                let last = &lines[start_ix + parts.len() - 1];
                if !first.1.ends_with(parts[0]) || !last.1.starts_with(parts[parts.len() - 1]) {
                    continue;
                }
                let middle_ok = (1..parts.len() - 1).all(|j| lines[start_ix + j].1 == parts[j]);
                if !middle_ok {
                    continue;
                }
                let start_line = first.0.line();
                let end_line = last.0.line();
                if end_line < start_line {
                    continue;
                }
                let dist = line_distance_to_hints(start_line, end_line, side_drag, side_cursor);
                let replace = best_match.is_none_or(|(best_dist, best_side, _, _)| {
                    (side == primary_side && best_side != primary_side) || dist < best_dist
                });
                if replace {
                    best_match = Some((dist, side, start_line, end_line));
                }
            }
        }

        if best_match.is_some() && side == primary_side {
            break;
        }
    }

    if let Some((_, side, lo, hi)) = best_match {
        return Some(DiffLineRange::new(active_path.to_string(), side, lo, hi));
    }

    if let Some((anchor, focus)) = scoped_drag {
        let side = anchor.side();
        let mut lo = anchor.line().min(focus.line()).max(1);
        let mut hi = anchor.line().max(focus.line()).max(lo);
        if trailing_newline && hi > lo && (hi - lo + 1) == parts.len() + 1 {
            if focus.line() > anchor.line() {
                hi = hi.saturating_sub(1).max(lo);
            } else if anchor.line() > focus.line() {
                lo = (lo + 1).min(hi);
            }
        }
        return Some(DiffLineRange::new(active_path.to_string(), side, lo, hi));
    }

    None
}

#[cfg(not(target_family = "wasm"))]
const VUE_INJECTIONS_QUERY: &str = r#"
; Default CSS in <style> tags
((style_element
  (raw_text) @injection.content)
 (#set! injection.language "css"))

; Default JavaScript in <script> tags
((script_element
  (raw_text) @injection.content)
 (#set! injection.language "javascript"))

; <style lang="scss"> or <style lang="sass">
((style_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#any-of? @_lang "scss" "sass")
 (#set! injection.language "scss"))

; <style lang="css"> or <style lang="postcss">
((style_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#any-of? @_lang "css" "postcss")
 (#set! injection.language "css"))

; <script lang="ts"> or <script lang="typescript">
((script_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#any-of? @_lang "ts" "typescript")
 (#set! injection.language "typescript"))

; <script lang="tsx">
((script_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#eq? @_lang "tsx")
 (#set! injection.language "tsx"))

; <script lang="js"> or <script lang="jsx">
((script_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#any-of? @_lang "js" "jsx")
 (#set! injection.language "javascript"))

; Template interpolations {{ expr }}
((interpolation
  (raw_text) @injection.content)
 (#set! injection.language "typescript"))

; Directive expressions (v-if="...", :prop="...", @click="...")
((directive_attribute
  (quoted_attribute_value
    (attribute_value) @injection.content))
 (#set! injection.language "typescript"))
"#;

/// Registers native Tree-sitter SCSS (`.scss`/`.sass`) and Vue SFC (`.vue`)
/// grammars in `LanguageRegistry`, with full `<script lang>` (`ts`/`tsx`/`js`/`jsx`),
/// `<style lang>` (`scss`/`sass`/`css`/`postcss`), and `<template>` interpolation
/// & directive expression injections.
#[cfg(not(target_family = "wasm"))]
pub fn register_extra_languages() {
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| {
        let registry = gpui_kit::component::highlighter::LanguageRegistry::singleton();

        if registry.language("scss").is_none() {
            let scss_lang = tree_sitter::Language::new(arborium_scss::language());
            let scss_config = gpui_kit::component::highlighter::LanguageConfig::new(
                "scss",
                scss_lang,
                Vec::new(),
                arborium_scss::HIGHLIGHTS_QUERY.as_str(),
                arborium_scss::INJECTIONS_QUERY,
                arborium_scss::LOCALS_QUERY,
            );
            registry.register("scss", &scss_config);
        }

        if registry.language("vue").is_none() {
            let vue_lang = tree_sitter::Language::new(arborium_vue::language());
            let vue_config = gpui_kit::component::highlighter::LanguageConfig::new(
                "vue",
                vue_lang,
                vec![
                    "typescript".into(),
                    "tsx".into(),
                    "javascript".into(),
                    "scss".into(),
                    "css".into(),
                ],
                arborium_vue::HIGHLIGHTS_QUERY.as_str(),
                VUE_INJECTIONS_QUERY,
                arborium_vue::LOCALS_QUERY,
            );
            registry.register("vue", &vue_config);
        }
    });
}

#[cfg(target_family = "wasm")]
pub fn register_extra_languages() {}

/// Highlights `text` with full Tree-sitter language injections enabled.
///
/// `gpui-component`'s default Diff highlighter calls `SyntaxHighlighter::capture_names`,
/// which intentionally disables `injections_query` before parsing, leaving Vue SFC
/// `<script lang="ts">` and `<style lang="scss">` blocks unhighlighted. Calling
/// `SyntaxHighlighter::styles` keeps injections active so embedded TypeScript,
/// JavaScript, SCSS, and CSS blocks receive full syntax highlighting.
pub fn highlight_source_with_injections(
    language: &str,
    text: &str,
    theme: &gpui_kit::component::highlighter::HighlightTheme,
) -> Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)> {
    if text.is_empty() || exceeds_syntax_highlight_limits(text) {
        return Vec::new();
    }
    if language == "vue" || language == "scss" {
        register_extra_languages();
    }
    let mut hl = gpui_kit::component::highlighter::SyntaxHighlighter::new(language);
    let rope = gpui_kit::component::Rope::from_str(text);
    hl.update(None, &rope, None);
    hl.styles(&(0..text.len()), theme)
        .into_iter()
        .filter(|(range, style)| {
            range.start < range.end
                && range.end <= text.len()
                && text.is_char_boundary(range.start)
                && text.is_char_boundary(range.end)
                && (style.color.is_some()
                    || style.font_weight.is_some()
                    || style.font_style.is_some()
                    || style.background_color.is_some())
        })
        .collect()
}

#[cfg(all(test, not(target_family = "wasm")))]
mod extra_language_tests {
    use super::{
        extra_language_for_path, highlight_source_with_injections, register_extra_languages,
    };

    #[test]
    fn vue_diff_highlighter_highlights_script_ts_and_style_scss_injections() {
        let sfc = concat!(
            "<template>\n",
            "  <div v-if=\"ok\">{{ count }}</div>\n",
            "</template>\n",
            "<script setup lang=\"ts\">\n",
            "interface Item { id: string }\n",
            "const count: number = 42;\n",
            "</script>\n",
            "<style scoped lang=\"scss\">\n",
            "$primary: #ff6600;\n",
            ".box { color: $primary; }\n",
            "</style>\n",
        );
        let theme = gpui_kit::component::highlighter::HighlightTheme::default_light();
        let spans = highlight_source_with_injections("vue", sfc, &theme);

        let script_start = sfc.find("interface Item").expect("script content");
        let script_end = sfc.find("</script>").expect("script close");
        let style_start = sfc.find("$primary:").expect("style content");
        let style_end = sfc.find("</style>").expect("style close");

        let script_colored = spans
            .iter()
            .filter(|(r, s)| r.start >= script_start && r.end <= script_end && s.color.is_some())
            .count();
        let style_colored = spans
            .iter()
            .filter(|(r, s)| r.start >= style_start && r.end <= style_end && s.color.is_some())
            .count();

        assert!(
            script_colored >= 3,
            "expected TypeScript highlights inside <script setup lang=\"ts\">, got {script_colored}"
        );
        assert!(
            style_colored >= 2,
            "expected SCSS highlights inside <style scoped lang=\"scss\">, got {style_colored}"
        );
    }

    #[test]
    fn registers_vue_and_scss_grammars_with_valid_queries() {
        register_extra_languages();
        let registry = gpui_kit::component::highlighter::LanguageRegistry::singleton();

        let scss = registry.language("scss").expect("scss registered");
        let scss_lang = scss.language.expect("scss grammar");
        tree_sitter::Query::new(&scss_lang, scss.highlights.as_ref())
            .expect("scss highlights query compiles");

        let vue = registry.language("vue").expect("vue registered");
        let vue_lang = vue.language.expect("vue grammar");
        tree_sitter::Query::new(&vue_lang, vue.highlights.as_ref())
            .expect("vue highlights query compiles");
        tree_sitter::Query::new(&vue_lang, vue.injections.as_ref())
            .expect("vue injections query compiles");

        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&vue_lang).expect("set vue language");
        let sfc = "<template><div v-if=\"ok\">{{ count }}</div></template>\n<script lang=\"ts\">const count: number = 1;</script>\n<style lang=\"scss\">$primary: #fff; .box { color: $primary; }</style>";
        let tree = parser.parse(sfc, None).expect("parse vue sfc");
        assert!(!tree.root_node().has_error());
    }

    #[test]
    fn maps_vue_and_scss_paths_while_leaving_less_unchanged() {
        assert_eq!(extra_language_for_path("src/App.vue"), Some("vue"));
        assert_eq!(extra_language_for_path("src/theme.scss"), Some("scss"));
        assert_eq!(extra_language_for_path("src/theme.sass"), Some("scss"));
        assert_eq!(extra_language_for_path("src/theme.less"), None);
    }

    #[test]
    fn display_helpers_suppress_no_newline_marker_without_altering_line_counts() {
        use super::{ensure_display_trailing_newline, strip_no_newline_markers_for_display};
        use gpui_kit::component::diff::DiffFile;

        assert_eq!(ensure_display_trailing_newline("").as_ref(), "");
        assert_eq!(ensure_display_trailing_newline("a\n").as_ref(), "a\n");
        let normalized = ensure_display_trailing_newline("line1\nline2");
        assert_eq!(normalized.as_ref(), "line1\nline2\n");
        let preview = DiffFile::unchanged("Jenkinsfile", normalized.as_ref());
        assert_eq!(preview.path().as_str(), "Jenkinsfile");
        assert!(!preview.has_changes());

        let patch = concat!(
            "diff --git a/Jenkinsfile b/Jenkinsfile\n",
            "--- a/Jenkinsfile\n",
            "+++ b/Jenkinsfile\n",
            "@@ -1,2 +1,2 @@\n",
            " line1\n",
            "-old\n",
            "\\ No newline at end of file\n",
            "+new\n",
            "\\ No newline at end of file\n",
        );
        let display_patch = strip_no_newline_markers_for_display(patch);
        assert!(!display_patch.contains("\\ No newline at end of file"));
        assert_eq!(display_patch.lines().count(), 7);
        let files = DiffFile::parse(display_patch.as_ref()).expect("parse stripped patch");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].additions(), 1);
        assert_eq!(files[0].deletions(), 1);
    }

    #[test]
    fn prepare_display_patch_truncates_minified_lines_and_trips_syntax_circuit_breaker() {
        use super::{
            MAX_SYNTAX_HIGHLIGHT_LINE_BYTES, exceeds_syntax_highlight_limits,
            prepare_display_patch, should_bypass_syntax_highlighting,
        };
        use gpui_kit::component::diff::DiffFile;

        let mut minified = "a".repeat(githunk_review_model::MAX_DISPLAY_LINE_BYTES - 1);
        minified.push('中');
        minified.push_str(&"b".repeat(2048));
        let patch = format!(
            "diff --git a/dist/app.min.js b/dist/app.min.js\n--- a/dist/app.min.js\n+++ b/dist/app.min.js\n@@ -1,1 +1,1 @@\n-old\n+{minified}\n"
        );

        let prepared = prepare_display_patch(&patch);
        assert!(prepared.contains("… [truncated "));
        assert!(prepared.len() < patch.len());

        let files = DiffFile::parse(prepared.as_ref()).expect("parse truncated patch");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].additions(), 1);
        assert_eq!(files[0].deletions(), 1);
        assert!(should_bypass_syntax_highlighting(&files));

        let normal_patch = concat!(
            "diff --git a/src/lib.rs b/src/lib.rs\n",
            "--- a/src/lib.rs\n",
            "+++ b/src/lib.rs\n",
            "@@ -1,1 +1,1 @@\n",
            "-let a = 1;\n",
            "+let a = 2;\n",
        );
        let normal_files = DiffFile::parse(normal_patch).expect("parse normal patch");
        assert!(!should_bypass_syntax_highlighting(&normal_files));

        let long_line = "x".repeat(MAX_SYNTAX_HIGHLIGHT_LINE_BYTES + 1);
        assert!(exceeds_syntax_highlight_limits(&long_line));
        let theme = gpui_kit::component::highlighter::HighlightTheme::default_light();
        assert!(highlight_source_with_injections("vue", &long_line, &theme).is_empty());
    }

    #[test]
    fn crlf_display_patch_and_selection_normalize_line_endings_without_offset_drift() {
        use super::{
            collect_side_lines_for_path, prepare_display_patch, resolve_code_selection_range,
        };
        use gpui_kit::component::diff::{DiffFile, DiffSide};

        let crlf_patch = concat!(
            "diff --git a/win.txt b/win.txt\n",
            "--- a/win.txt\n",
            "+++ b/win.txt\n",
            "@@ -1,3 +1,4 @@\n",
            " alpha\r\n",
            "-beta\r\n",
            "+beta_new\r\n",
            "+gamma_new\r\n",
            " delta\r\n",
        );
        let display_patch = prepare_display_patch(crlf_patch);
        assert!(!display_patch.contains('\r'));
        let files = DiffFile::parse(display_patch.as_ref()).expect("parse normalized CRLF patch");
        for (_, text) in files[0].source_lines() {
            assert!(!text.as_ref().contains('\r'));
        }
        let side_lines = collect_side_lines_for_path("win.txt", Some(crlf_patch), &files);
        let resolved = resolve_code_selection_range(
            "win.txt",
            None,
            "beta_new\r\ngamma_new\r\n",
            None,
            &side_lines.original,
            &side_lines.modified,
            DiffSide::Modified,
            None,
            &files,
        )
        .expect("resolve CRLF multiline selection");
        assert_eq!(resolved.side(), DiffSide::Modified);
        assert_eq!(resolved.start(), 2);
        assert_eq!(resolved.end(), 3);
    }

    #[test]
    fn pure_rename_identical_blobs_parse_as_two_sided_unchanged_diff() {
        use super::{is_unchanged_two_sided_diff, prepare_display_patch};
        use gpui_kit::component::diff::{DiffFile, DiffFileStatus};

        let content = b"fn main() {\n    println!(\"hi\");\n}\n";
        let blob = githunk_review_model::diff_blobs(
            std::path::Path::new("new_name.rs"),
            content,
            content,
        )
        .expect("diff identical blobs");
        let display_patch = prepare_display_patch(&blob.full_patch);
        let files = DiffFile::parse(display_patch.as_ref()).expect("parse pure rename patch");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].status(), DiffFileStatus::Modified);
        assert_eq!(files[0].additions(), 0);
        assert_eq!(files[0].deletions(), 0);
        assert!(is_unchanged_two_sided_diff(&files));
        assert_eq!(files[0].source_lines().count(), 3);
    }
}
