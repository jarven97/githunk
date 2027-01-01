use std::collections::HashMap;
use std::sync::Arc;

use smallvec::SmallVec;

use super::{DiffDocumentFile, DiffFileStatus, DiffHunk, DiffSourceLine};
use crate::types::{DiffSide, LineKind, truncate_display_line};

/// Splits text into logical lines (without trailing `\r`).
/// An empty string yields a single empty line `""` so editable split views
/// always have line 1 available for caret placement and typing.
pub(crate) fn split_editable_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return vec![""];
    }
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

fn line_compare_key(line: &str, ignore_whitespace: bool) -> String {
    let mut s = if ignore_whitespace {
        line.trim_end_matches([' ', '\t']).to_owned()
    } else {
        line.to_owned()
    };
    s.push('\n');
    s
}

/// Builds a full-context [`DiffDocumentFile`] directly from two live text
/// buffers for side-by-side editable diffing.
///
/// Always uses [`DiffFileStatus::Modified`] and at least one line on each side
/// so Split mode renders both Left (`Original`) and Right (`Modified`) columns
/// even when both buffers are empty or identical.
pub fn build_editable_diff_file(
    path: &str,
    left_text: &str,
    right_text: &str,
    language: Option<String>,
    ignore_whitespace: bool,
) -> DiffDocumentFile {
    let left_lines = split_editable_lines(left_text);
    let right_lines = split_editable_lines(right_text);

    let full_old: Arc<Vec<Arc<str>>> = Arc::new(
        left_lines
            .iter()
            .map(|l| Arc::from(truncate_display_line(l).as_ref()))
            .collect(),
    );
    let full_new: Arc<Vec<Arc<str>>> = Arc::new(
        right_lines
            .iter()
            .map(|l| Arc::from(truncate_display_line(l).as_ref()))
            .collect(),
    );

    let left_keys: Vec<String> = left_lines
        .iter()
        .map(|l| line_compare_key(l, ignore_whitespace))
        .collect();
    let right_keys: Vec<String> = right_lines
        .iter()
        .map(|l| line_compare_key(l, ignore_whitespace))
        .collect();
    let left_refs: Vec<&str> = left_keys.iter().map(String::as_str).collect();
    let right_refs: Vec<&str> = right_keys.iter().map(String::as_str).collect();

    let diff = similar::TextDiff::from_slices(&left_refs, &right_refs);

    let mut lines = Vec::with_capacity(left_lines.len().max(right_lines.len()));
    let mut added = 0u32;
    let mut removed = 0u32;

    for change in diff.iter_all_changes() {
        match change.tag() {
            similar::ChangeTag::Equal => {
                let old_ix = change.old_index().unwrap_or(0);
                let new_ix = change.new_index().unwrap_or(0);
                let text = full_new
                    .get(new_ix)
                    .or_else(|| full_old.get(old_ix))
                    .cloned()
                    .unwrap_or_else(|| Arc::from(""));
                lines.push(DiffSourceLine {
                    kind: LineKind::Context,
                    old_line: Some(old_ix + 1),
                    new_line: Some(new_ix + 1),
                    text,
                    word_highlights: SmallVec::new(),
                });
            }
            similar::ChangeTag::Delete => {
                let old_ix = change.old_index().unwrap_or(0);
                let text = full_old
                    .get(old_ix)
                    .cloned()
                    .unwrap_or_else(|| Arc::from(""));
                lines.push(DiffSourceLine {
                    kind: LineKind::Removed,
                    old_line: Some(old_ix + 1),
                    new_line: None,
                    text,
                    word_highlights: SmallVec::new(),
                });
                removed = removed.saturating_add(1);
            }
            similar::ChangeTag::Insert => {
                let new_ix = change.new_index().unwrap_or(0);
                let text = full_new
                    .get(new_ix)
                    .cloned()
                    .unwrap_or_else(|| Arc::from(""));
                lines.push(DiffSourceLine {
                    kind: LineKind::Added,
                    old_line: None,
                    new_line: Some(new_ix + 1),
                    text,
                    word_highlights: SmallVec::new(),
                });
                added = added.saturating_add(1);
            }
        }
    }

    let old_count = left_lines.len();
    let new_count = right_lines.len();
    let hunk = DiffHunk {
        old_start: 1,
        old_count,
        new_start: 1,
        new_count,
        header: format!("@@ -1,{old_count} +1,{new_count} @@"),
        lines,
    };

    DiffDocumentFile {
        path: path.to_owned(),
        old_path: None,
        status: DiffFileStatus::Modified,
        added,
        removed,
        is_binary: false,
        is_large: false,
        size_bytes: (left_text.len() + right_text.len()) as u64,
        hunks: vec![hunk],
        viewed: false,
        collapsed: false,
        full_old_lines: Some(full_old),
        full_new_lines: Some(full_new),
        expanded_gaps: HashMap::new(),
        expanded_hunk_folds: HashMap::new(),
        language,
        inline_highlights_key: None,
    }
}

/// Generates a standard unified diff patch string from two text buffers.
pub fn build_unified_patch_from_texts(path: &str, left_text: &str, right_text: &str) -> String {
    if left_text == right_text {
        return String::new();
    }
    let diff = similar::TextDiff::from_lines(left_text, right_text);
    let mut udiff = diff.unified_diff();
    udiff
        .context_radius(3)
        .header(&format!("a/{path}"), &format!("b/{path}"));
    udiff.to_string()
}

/// Copies a single contiguous change block (`change_block_ix`, 0-based) from
/// `from_side` onto the opposite side, returning the updated `(left, right)`.
pub fn copy_hunk_between_texts(
    left_text: &str,
    right_text: &str,
    ignore_whitespace: bool,
    change_block_ix: usize,
    from_side: DiffSide,
) -> Option<(String, String)> {
    let left_lines: Vec<String> = split_editable_lines(left_text)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let right_lines: Vec<String> = split_editable_lines(right_text)
        .into_iter()
        .map(str::to_owned)
        .collect();

    let left_keys: Vec<String> = left_lines
        .iter()
        .map(|l| line_compare_key(l, ignore_whitespace))
        .collect();
    let right_keys: Vec<String> = right_lines
        .iter()
        .map(|l| line_compare_key(l, ignore_whitespace))
        .collect();
    let left_refs: Vec<&str> = left_keys.iter().map(String::as_str).collect();
    let right_refs: Vec<&str> = right_keys.iter().map(String::as_str).collect();

    let diff = similar::TextDiff::from_slices(&left_refs, &right_refs);
    let mut blocks: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> = Vec::new();
    for op in diff.ops() {
        if op.tag() != similar::DiffTag::Equal {
            blocks.push((op.old_range(), op.new_range()));
        }
    }
    let (old_range, new_range) = blocks.get(change_block_ix)?.clone();

    match from_side {
        DiffSide::Original => {
            let mut next_right = right_lines;
            next_right.splice(new_range, left_lines[old_range].iter().cloned());
            Some((left_text.to_owned(), next_right.join("\n")))
        }
        DiffSide::Modified => {
            let mut next_left = left_lines;
            next_left.splice(old_range, right_lines[new_range].iter().cloned());
            Some((next_left.join("\n"), right_text.to_owned()))
        }
    }
}
