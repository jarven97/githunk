use std::collections::HashMap;
use std::sync::Arc;

use githunk_core::{DiffRow, FileDiff, LineKind as CoreLineKind};
pub use gpui_diff::*;

/// Builds localized [`DiffLabels`] wired to GitHunk's i18n catalog.
pub fn diff_labels() -> DiffLabels {
    DiffLabels::default()
        .viewed(crate::t!("diff.viewed").to_string())
        .expand_up(|count| {
            crate::t!("diff.expand_up", count = count)
                .to_string()
                .into()
        })
        .expand_down(|count| {
            crate::t!("diff.expand_down", count = count)
                .to_string()
                .into()
        })
        .expand_all(|count| {
            crate::t!("diff.expand_all", count = count)
                .to_string()
                .into()
        })
        .binary_file(crate::t!("diff.binary_file").to_string())
        .large_file(crate::t!("diff.large_file").to_string())
}

fn convert_line_kind(kind: CoreLineKind) -> LineKind {
    match kind {
        CoreLineKind::Context => LineKind::Context,
        CoreLineKind::Added => LineKind::Added,
        CoreLineKind::Removed => LineKind::Removed,
    }
}

/// Converts a `githunk-core` [`FileDiff`] into a standalone `gpui-diff` [`DiffDocumentFile`].
pub fn diff_document_file_from_file_diff(diff: &FileDiff) -> DiffDocumentFile {
    let path = diff.path.to_string_lossy().into_owned();
    let old_path = diff
        .old_path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned());
    let mut hunks: Vec<DiffHunk> = Vec::new();
    let mut is_binary = false;
    let mut is_large = false;
    let mut size_bytes = 0u64;

    for row in diff.rows.iter() {
        match row {
            DiffRow::HunkHeader { header_text, .. } => {
                let (old_start, old_count, new_start, new_count) =
                    parse_hunk_header(header_text).unwrap_or((1, 0, 1, 0));
                hunks.push(DiffHunk {
                    old_start,
                    old_count,
                    new_start,
                    new_count,
                    header: header_text.clone(),
                    lines: Vec::new(),
                });
            }
            DiffRow::CodeLine {
                old_line,
                new_line,
                kind,
                content,
                word_highlights,
            } => {
                if hunks.is_empty() {
                    hunks.push(DiffHunk {
                        old_start: old_line.map_or(1, |n| n as usize),
                        old_count: 0,
                        new_start: new_line.map_or(1, |n| n as usize),
                        new_count: 0,
                        header: "@@ -1,0 +1,0 @@".to_owned(),
                        lines: Vec::new(),
                    });
                }
                let hunk = hunks.last_mut().expect("hunk exists");
                if *kind != CoreLineKind::Added {
                    hunk.old_count = hunk.old_count.max(
                        old_line.map_or(0, |n| (n as usize).saturating_sub(hunk.old_start) + 1),
                    );
                }
                if *kind != CoreLineKind::Removed {
                    hunk.new_count = hunk.new_count.max(
                        new_line.map_or(0, |n| (n as usize).saturating_sub(hunk.new_start) + 1),
                    );
                }
                hunk.lines.push(DiffSourceLine {
                    kind: convert_line_kind(*kind),
                    old_line: old_line.map(|n| n as usize),
                    new_line: new_line.map(|n| n as usize),
                    text: Arc::clone(content),
                    word_highlights: word_highlights.clone(),
                });
            }
            DiffRow::LargeFileNotice {
                size_bytes: sz,
                is_binary: bin,
            } => {
                size_bytes = *sz;
                if *bin {
                    is_binary = true;
                } else {
                    is_large = true;
                }
            }
            DiffRow::FileHeader { .. }
            | DiffRow::CollapsedContext { .. }
            | DiffRow::SubmoduleSummary { .. } => {}
        }
    }

    if hunks.is_empty()
        && !is_binary
        && !is_large
        && !diff.patch.is_empty()
        && let Some(mut parsed) = parse_unified_patch(&diff.patch).into_iter().next()
    {
        parsed.path = path;
        parsed.old_path = old_path;
        parsed.added = diff.added;
        parsed.removed = diff.removed;
        return parsed;
    }

    let all_added = !hunks.is_empty()
        && hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .all(|l| l.kind == LineKind::Added);
    let all_removed = !hunks.is_empty()
        && hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .all(|l| l.kind == LineKind::Removed);

    let status = if diff.old_path.is_some() {
        DiffFileStatus::Renamed
    } else if diff.added > 0 && diff.removed == 0 && all_added {
        DiffFileStatus::Added
    } else if diff.removed > 0 && diff.added == 0 && all_removed {
        DiffFileStatus::Deleted
    } else if diff.added == 0 && diff.removed == 0 && hunks.is_empty() && !is_binary && !is_large {
        DiffFileStatus::Unchanged
    } else {
        DiffFileStatus::Modified
    };

    DiffDocumentFile {
        path,
        old_path,
        status,
        added: diff.added,
        removed: diff.removed,
        is_binary,
        is_large,
        size_bytes,
        hunks,
        viewed: false,
        collapsed: false,
        full_old_lines: None,
        full_new_lines: None,
        expanded_gaps: HashMap::new(),
        expanded_hunk_folds: HashMap::new(),
        conflicts: Vec::new(),
        raw_conflict_text: None,
        language: None,
    }
}
