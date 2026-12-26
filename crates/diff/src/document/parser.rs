use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use smallvec::SmallVec;

use super::{DiffDocumentFile, DiffFileStatus, DiffHunk, DiffSourceLine};
use crate::types::{DiffInlineUnit, LineKind, truncate_display_line};

fn decode_git_c_quoted(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'\\' => {
                    out.push(b'\\');
                    i += 2;
                }
                b'"' => {
                    out.push(b'"');
                    i += 2;
                }
                b't' => {
                    out.push(b'\t');
                    i += 2;
                }
                b'n' => {
                    out.push(b'\n');
                    i += 2;
                }
                b'r' => {
                    out.push(b'\r');
                    i += 2;
                }
                b'0'..=b'3' if i + 3 < bytes.len() => {
                    let oct = &bytes[i + 1..i + 4];
                    if oct.iter().all(|b| (b'0'..=b'7').contains(b)) {
                        let val = ((oct[0] - b'0') << 6) | ((oct[1] - b'0') << 3) | (oct[2] - b'0');
                        out.push(val);
                        i += 4;
                    } else {
                        out.push(bytes[i + 1]);
                        i += 2;
                    }
                }
                other => {
                    out.push(other);
                    i += 2;
                }
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn unquote_git_path(raw: &str) -> String {
    let trimmed = raw.trim().split('\t').next().unwrap_or("").trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        decode_git_c_quoted(inner)
    } else {
        trimmed.to_owned()
    }
}

fn strip_prefix_path(raw: &str) -> String {
    let decoded = unquote_git_path(raw);
    if decoded == "/dev/null" {
        return String::new();
    }
    decoded
        .strip_prefix("a/")
        .or_else(|| decoded.strip_prefix("b/"))
        .unwrap_or(&decoded)
        .to_owned()
}

fn take_git_header_path(input: &str) -> (&str, &str) {
    let trimmed = input.trim_start();
    if let Some(rest) = trimmed.strip_prefix('"') {
        let bytes = rest.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                let token = &trimmed[..i + 2];
                let after = &trimmed[i + 2..];
                return (token, after.trim_start());
            }
            i += 1;
        }
    }
    match trimmed.split_once(char::is_whitespace) {
        Some((tok, rest)) => (tok, rest.trim_start()),
        None => (trimmed, ""),
    }
}

fn parse_diff_git_header_paths(rest: &str) -> (String, String) {
    let rest = rest.trim();
    if rest.starts_with('"') {
        let (first, rem) = take_git_header_path(rest);
        let (second, _) = take_git_header_path(rem);
        return (strip_prefix_path(first), strip_prefix_path(second));
    }
    if let Some((a_part, b_part)) = rest.split_once(" b/") {
        return (
            strip_prefix_path(a_part),
            strip_prefix_path(&format!("b/{b_part}")),
        );
    }
    let mut parts = rest.split_whitespace();
    let a_path = parts.next().map(strip_prefix_path).unwrap_or_default();
    let b_path = parts.next().map(strip_prefix_path).unwrap_or_default();
    (a_path, b_path)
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
    let mut old_used = 0usize;
    let mut new_used = 0usize;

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
            old_used = 0;
            new_used = 0;
            let (a_path, b_path) = parse_diff_git_header_paths(rest);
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
                expanded_hunk_folds: HashMap::new(),
                language: None,
                inline_highlights_key: None,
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
            expanded_hunk_folds: HashMap::new(),
            language: None,
            inline_highlights_key: None,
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
                file.old_path = Some(unquote_git_path(from));
                continue;
            }
            if let Some(to) = line.strip_prefix("rename to ") {
                file.status = DiffFileStatus::Renamed;
                file.path = unquote_git_path(to);
                continue;
            }
            if let Some(from) = line.strip_prefix("copy from ") {
                file.status = DiffFileStatus::Copied;
                file.old_path = Some(unquote_git_path(from));
                continue;
            }
            if let Some(to) = line.strip_prefix("copy to ") {
                file.status = DiffFileStatus::Copied;
                file.path = unquote_git_path(to);
                continue;
            }
            if line.starts_with("Binary files ") || line == "GIT binary patch" {
                file.is_binary = true;
                continue;
            }
            if let Some(rest) = line.strip_prefix("--- ") {
                let p = strip_prefix_path(rest);
                if !file.hunks.is_empty() {
                    finish_file(&mut current, &mut files);
                    let mut next = DiffDocumentFile {
                        path: p,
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
                        expanded_hunk_folds: HashMap::new(),
                        language: None,
                        inline_highlights_key: None,
                    };
                    if next.path.is_empty() {
                        next.status = DiffFileStatus::Added;
                    }
                    current = Some(next);
                } else if p.is_empty() {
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
            old_used = 0;
            new_used = 0;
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
        if line.is_empty() && (old_used < hunk.old_count || new_used < hunk.new_count) {
            hunk.lines.push(DiffSourceLine {
                kind: LineKind::Context,
                old_line: Some(old_line),
                new_line: Some(new_line),
                text: Arc::from(""),
                word_highlights: SmallVec::new(),
            });
            old_line += 1;
            new_line += 1;
            old_used += 1;
            new_used += 1;
        } else if let Some(text) = line.strip_prefix(' ') {
            hunk.lines.push(DiffSourceLine {
                kind: LineKind::Context,
                old_line: Some(old_line),
                new_line: Some(new_line),
                text: Arc::from(truncate_display_line(text).as_ref()),
                word_highlights: SmallVec::new(),
            });
            old_line += 1;
            new_line += 1;
            old_used += 1;
            new_used += 1;
        } else if let Some(text) = line.strip_prefix('-') {
            hunk.lines.push(DiffSourceLine {
                kind: LineKind::Removed,
                old_line: Some(old_line),
                new_line: None,
                text: Arc::from(truncate_display_line(text).as_ref()),
                word_highlights: SmallVec::new(),
            });
            old_line += 1;
            old_used += 1;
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
            new_used += 1;
            file.added += 1;
        } else {
            in_hunk = false;
            if let Some(rest) = line.strip_prefix("--- ") {
                let p = strip_prefix_path(rest);
                finish_file(&mut current, &mut files);
                let mut next = DiffDocumentFile {
                    path: p,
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
                    expanded_hunk_folds: HashMap::new(),
                    language: None,
                    inline_highlights_key: None,
                };
                if next.path.is_empty() {
                    next.status = DiffFileStatus::Added;
                }
                current = Some(next);
            }
        }
    }

    finish_file(&mut current, &mut files);
    files
}

type InlineHighlightPair = (SmallVec<[Range<usize>; 4]>, SmallVec<[Range<usize>; 4]>);

/// Paired lines sharing less than this proportion of content are emphasized as
/// whole lines only; marking nearly every character adds noise, not signal.
const MIN_INLINE_SIMILARITY: f32 = 0.25;
pub(super) const MAX_INLINE_DIFF_LINE_BYTES: usize = 1024;

fn push_inline_run(
    runs: &mut SmallVec<[Range<usize>; 4]>,
    range: Range<usize>,
    text: &str,
    unit: DiffInlineUnit,
) {
    if range.start >= range.end {
        return;
    }
    if let Some(last) = runs.last_mut() {
        let gap = &text[last.end..range.start];
        if gap.is_empty() || (unit == DiffInlineUnit::Word && gap.trim().is_empty()) {
            last.end = range.end;
            return;
        }
    }
    runs.push(range);
}

pub(super) fn compute_inline_pair_diff_with_limit(
    old_text: &str,
    new_text: &str,
    unit: DiffInlineUnit,
    max_line_bytes: usize,
) -> InlineHighlightPair {
    let mut old_out = SmallVec::new();
    let mut new_out = SmallVec::new();
    if old_text == new_text
        || (old_text.is_empty() && new_text.is_empty())
        || old_text.len() > max_line_bytes
        || new_text.len() > max_line_bytes
    {
        return (old_out, new_out);
    }
    let diff = match unit {
        DiffInlineUnit::Word => similar::TextDiff::from_unicode_words(old_text, new_text),
        DiffInlineUnit::Character => similar::TextDiff::from_graphemes(old_text, new_text),
    };
    if diff.ratio() < MIN_INLINE_SIMILARITY {
        return (old_out, new_out);
    }
    let mut old_offset = 0usize;
    let mut new_offset = 0usize;
    for change in diff.iter_all_changes() {
        let len = change.value().len();
        match change.tag() {
            similar::ChangeTag::Equal => {
                old_offset += len;
                new_offset += len;
            }
            similar::ChangeTag::Delete => {
                push_inline_run(&mut old_out, old_offset..old_offset + len, old_text, unit);
                old_offset += len;
            }
            similar::ChangeTag::Insert => {
                push_inline_run(&mut new_out, new_offset..new_offset + len, new_text, unit);
                new_offset += len;
            }
        }
    }
    (old_out, new_out)
}

#[cfg(test)]
pub(super) fn compute_inline_pair_diff(
    old_text: &str,
    new_text: &str,
    unit: DiffInlineUnit,
) -> InlineHighlightPair {
    compute_inline_pair_diff_with_limit(old_text, new_text, unit, MAX_INLINE_DIFF_LINE_BYTES)
}
