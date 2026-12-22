use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use smallvec::SmallVec;

use super::{DiffDocumentFile, DiffFileStatus, DiffHunk, DiffSourceLine};
use crate::diff_engine::truncate_display_line;
use crate::diff_row::LineKind;
use crate::diff_types::DiffInlineUnit;

pub(super) fn all_lines_added(hunks: &[DiffHunk]) -> bool {
    !hunks.is_empty()
        && hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .all(|l| l.kind == LineKind::Added)
}

pub(super) fn all_lines_removed(hunks: &[DiffHunk]) -> bool {
    !hunks.is_empty()
        && hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .all(|l| l.kind == LineKind::Removed)
}

fn strip_prefix_path(raw: &str) -> String {
    let trimmed = raw.trim().split('\t').next().unwrap_or("").trim();
    if trimmed == "/dev/null" {
        return String::new();
    }
    trimmed
        .strip_prefix("a/")
        .or_else(|| trimmed.strip_prefix("b/"))
        .unwrap_or(trimmed)
        .to_owned()
}

pub fn parse_hunk_header(header: &str) -> Option<(usize, usize, usize, usize)> {
    let rest = header.strip_prefix("@@ ")?;
    let mut parts = rest.split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;
    let parse_pair = |spec: &str| -> Option<(usize, usize)> {
        if let Some((s, c)) = spec.split_once(',') {
            Some((s.parse().ok()?, c.parse().ok()?))
        } else {
            Some((spec.parse().ok()?, 1))
        }
    };
    let (old_start, old_count) = parse_pair(old_part)?;
    let (new_start, new_count) = parse_pair(new_part)?;
    Some((old_start, old_count, new_start, new_count))
}

/// Parses a single-file or multi-file unified Git diff patch into [`DiffDocumentFile`]s.
pub fn parse_unified_patch(patch: &str) -> Vec<DiffDocumentFile> {
    let mut files: Vec<DiffDocumentFile> = Vec::new();
    let mut current: Option<DiffDocumentFile> = None;
    let mut in_hunk = false;
    let mut old_line = 0usize;
    let mut new_line = 0usize;

    let finish_file = |current: &mut Option<DiffDocumentFile>, out: &mut Vec<DiffDocumentFile>| {
        if let Some(file) = current.take()
            && !file.path.is_empty()
        {
            out.push(file);
        }
    };

    for raw in patch.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("diff --git ") {
            finish_file(&mut current, &mut files);
            in_hunk = false;
            let mut parts = rest.split_whitespace();
            let a_path = parts.next().map(strip_prefix_path).unwrap_or_default();
            let b_path = parts.next().map(strip_prefix_path).unwrap_or_default();
            let path = if !b_path.is_empty() { b_path } else { a_path };
            current = Some(DiffDocumentFile {
                path,
                old_path: None,
                status: DiffFileStatus::Modified,
                added: 0,
                removed: 0,
                is_binary: false,
                is_large: false,
                size_bytes: 0,
                hunks: Vec::new(),
                viewed: false,
                collapsed: false,
                full_old_lines: None,
                full_new_lines: None,
                expanded_gaps: HashMap::new(),
                conflicts: Vec::new(),
                raw_conflict_text: None,
                language: None,
            });
            continue;
        }
        let file = current.get_or_insert_with(|| DiffDocumentFile {
            path: String::new(),
            old_path: None,
            status: DiffFileStatus::Modified,
            added: 0,
            removed: 0,
            is_binary: false,
            is_large: false,
            size_bytes: 0,
            hunks: Vec::new(),
            viewed: false,
            collapsed: false,
            full_old_lines: None,
            full_new_lines: None,
            expanded_gaps: HashMap::new(),
            conflicts: Vec::new(),
            raw_conflict_text: None,
            language: None,
        });

        if !in_hunk {
            if line.starts_with("new file mode") {
                file.status = DiffFileStatus::Added;
                continue;
            }
            if line.starts_with("deleted file mode") {
                file.status = DiffFileStatus::Deleted;
                continue;
            }
            if let Some(from) = line.strip_prefix("rename from ") {
                file.status = DiffFileStatus::Renamed;
                file.old_path = Some(from.trim().to_owned());
                continue;
            }
            if let Some(to) = line.strip_prefix("rename to ") {
                file.status = DiffFileStatus::Renamed;
                file.path = to.trim().to_owned();
                continue;
            }
            if line.starts_with("Binary files ") || line == "GIT binary patch" {
                file.is_binary = true;
                continue;
            }
            if let Some(rest) = line.strip_prefix("--- ") {
                let p = strip_prefix_path(rest);
                if p.is_empty() {
                    file.status = DiffFileStatus::Added;
                } else if file.path.is_empty() {
                    file.path = p;
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("+++ ") {
                let p = strip_prefix_path(rest);
                if p.is_empty() {
                    file.status = DiffFileStatus::Deleted;
                } else {
                    file.path = p;
                }
                continue;
            }
        }

        if let Some((os, oc, ns, nc)) = parse_hunk_header(line) {
            in_hunk = true;
            old_line = os;
            new_line = ns;
            file.hunks.push(DiffHunk {
                old_start: os,
                old_count: oc,
                new_start: ns,
                new_count: nc,
                header: line.to_owned(),
                lines: Vec::new(),
            });
            continue;
        }

        if !in_hunk {
            continue;
        }
        if line.starts_with('\\') {
            continue;
        }
        let Some(hunk) = file.hunks.last_mut() else {
            continue;
        };
        if let Some(text) = line.strip_prefix(' ') {
            hunk.lines.push(DiffSourceLine {
                kind: LineKind::Context,
                old_line: Some(old_line),
                new_line: Some(new_line),
                text: Arc::from(truncate_display_line(text).as_ref()),
                word_highlights: SmallVec::new(),
            });
            old_line += 1;
            new_line += 1;
        } else if let Some(text) = line.strip_prefix('-') {
            hunk.lines.push(DiffSourceLine {
                kind: LineKind::Removed,
                old_line: Some(old_line),
                new_line: None,
                text: Arc::from(truncate_display_line(text).as_ref()),
                word_highlights: SmallVec::new(),
            });
            old_line += 1;
            file.removed += 1;
        } else if let Some(text) = line.strip_prefix('+') {
            hunk.lines.push(DiffSourceLine {
                kind: LineKind::Added,
                old_line: None,
                new_line: Some(new_line),
                text: Arc::from(truncate_display_line(text).as_ref()),
                word_highlights: SmallVec::new(),
            });
            new_line += 1;
            file.added += 1;
        } else {
            in_hunk = false;
        }
    }

    finish_file(&mut current, &mut files);
    files
}

type InlineHighlightPair = (SmallVec<[Range<usize>; 4]>, SmallVec<[Range<usize>; 4]>);

pub(super) fn compute_inline_pair_diff(
    old_text: &str,
    new_text: &str,
    unit: DiffInlineUnit,
) -> InlineHighlightPair {
    let mut old_out = SmallVec::new();
    let mut new_out = SmallVec::new();
    if old_text == new_text || old_text.is_empty() && new_text.is_empty() {
        return (old_out, new_out);
    }
    let old_b = old_text.as_bytes();
    let new_b = new_text.as_bytes();
    let mut prefix = 0usize;
    let min_len = old_b.len().min(new_b.len());
    while prefix < min_len && old_b[prefix] == new_b[prefix] {
        prefix += 1;
    }
    while prefix > 0 && (!old_text.is_char_boundary(prefix) || !new_text.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    if unit == DiffInlineUnit::Word {
        while prefix > 0 {
            let Some((prev_ix, ch)) = old_text[..prefix].char_indices().next_back() else {
                break;
            };
            if ch.is_alphanumeric() || ch == '_' {
                prefix = prev_ix;
            } else {
                break;
            }
        }
    }
    let mut suffix = 0usize;
    while suffix < old_b.len().saturating_sub(prefix)
        && suffix < new_b.len().saturating_sub(prefix)
        && old_b[old_b.len() - 1 - suffix] == new_b[new_b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    while suffix > 0
        && (!old_text.is_char_boundary(old_b.len() - suffix)
            || !new_text.is_char_boundary(new_b.len() - suffix))
    {
        suffix -= 1;
    }
    if unit == DiffInlineUnit::Word {
        while suffix > 0 {
            let old_pos = old_b.len() - suffix;
            let Some(ch) = old_text[old_pos..].chars().next() else {
                break;
            };
            if ch.is_alphanumeric() || ch == '_' {
                suffix = suffix.saturating_sub(ch.len_utf8());
            } else {
                break;
            }
        }
    }
    let old_end = old_b.len().saturating_sub(suffix);
    let new_end = new_b.len().saturating_sub(suffix);
    if prefix < old_end {
        old_out.push(prefix..old_end);
    }
    if prefix < new_end {
        new_out.push(prefix..new_end);
    }
    (old_out, new_out)
}
