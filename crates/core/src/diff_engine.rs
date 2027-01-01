use std::path::Path;
use std::sync::Arc;

use gix_imara_diff::{Algorithm, Diff, InternedInput};
use smallvec::SmallVec;

use crate::diff_row::{DiffRow, LineKind};

pub const MAX_DIFF_BYTES: usize = 2 * 1024 * 1024;
pub use githunk_util::text::{MAX_DISPLAY_LINE_BYTES, truncate_display_line};

#[derive(Clone, Debug)]
pub struct BlobDiff {
    pub rows: Arc<Vec<DiffRow>>,
    pub patch: String,
    pub full_patch: String,
    pub added: u32,
    pub removed: u32,
    pub size_bytes: u64,
    pub is_binary: bool,
    pub encoding: crate::TextEncoding,
}

#[derive(Clone, Copy)]
enum HunkLineKind {
    Context,
    Add,
    Remove,
}

trait HunkSink {
    fn on_hunk(
        &mut self,
        before_start: u32,
        before_len: u32,
        after_start: u32,
        after_len: u32,
        lines: &[(HunkLineKind, &[u8])],
    );
}

#[derive(Default)]
struct HunkCollector {
    rows: Vec<DiffRow>,
    patch: String,
    added: u32,
    removed: u32,
}

impl HunkSink for HunkCollector {
    fn on_hunk(
        &mut self,
        before_start: u32,
        before_len: u32,
        after_start: u32,
        after_len: u32,
        lines: &[(HunkLineKind, &[u8])],
    ) {
        use std::fmt::Write as _;
        let header_text = format!("@@ -{before_start},{before_len} +{after_start},{after_len} @@");
        self.rows.push(DiffRow::HunkHeader {
            hunk_idx: self.rows.len(),
            header_text: header_text.clone(),
            can_stage: false,
        });
        let _ = writeln!(self.patch, "{header_text}");
        self.rows.reserve(lines.len());
        let mut old_line = before_start;
        let mut new_line = after_start;
        for &(kind, content) in lines {
            let (old, new, kind) = match kind {
                HunkLineKind::Context => (Some(old_line), Some(new_line), LineKind::Context),
                HunkLineKind::Add => (None, Some(new_line), LineKind::Added),
                HunkLineKind::Remove => (Some(old_line), None, LineKind::Removed),
            };
            if old.is_some() {
                old_line += 1;
            }
            if new.is_some() {
                new_line += 1;
            }
            let prefix = match kind {
                LineKind::Context => ' ',
                LineKind::Added => '+',
                LineKind::Removed => '-',
            };
            let text = String::from_utf8_lossy(content);
            self.patch.push(prefix);
            self.patch.push_str(&text);
            if !text.ends_with('\n') {
                self.patch.push_str("\n\\ No newline at end of file\n");
            }
            if kind == LineKind::Added {
                self.added += 1;
            } else if kind == LineKind::Removed {
                self.removed += 1;
            }
            let display_line = truncate_display_line(text.trim_end_matches(['\r', '\n']));
            self.rows.push(DiffRow::CodeLine {
                old_line: old,
                new_line: new,
                kind,
                content: Arc::from(display_line.as_ref()),
                word_highlights: SmallVec::new(),
            });
        }
    }
}

/// Lightweight collector that emits only unified-diff patch text without
/// allocating `DiffRow` structs or per-line `Arc<str>`s. Used for `full_patch`
/// where `rows` are discarded.
struct PatchOnlyCollector {
    patch: String,
}

impl PatchOnlyCollector {
    fn with_capacity(cap: usize) -> Self {
        Self {
            patch: String::with_capacity(cap),
        }
    }
}

impl HunkSink for PatchOnlyCollector {
    fn on_hunk(
        &mut self,
        before_start: u32,
        before_len: u32,
        after_start: u32,
        after_len: u32,
        lines: &[(HunkLineKind, &[u8])],
    ) {
        use std::fmt::Write as _;
        let _ = writeln!(
            self.patch,
            "@@ -{before_start},{before_len} +{after_start},{after_len} @@"
        );
        for &(kind, content) in lines {
            let prefix = match kind {
                HunkLineKind::Context => ' ',
                HunkLineKind::Add => '+',
                HunkLineKind::Remove => '-',
            };
            let text = String::from_utf8_lossy(content);
            self.patch.push(prefix);
            self.patch.push_str(&text);
            if !text.ends_with('\n') {
                self.patch.push_str("\n\\ No newline at end of file\n");
            }
        }
    }
}

fn collect_unified_hunks<'a, S: HunkSink>(
    diff: &Diff,
    input: &InternedInput<&'a [u8]>,
    context_len: u32,
    sink: &mut S,
) {
    let Some(first_hunk) = diff.hunks().next() else {
        return;
    };
    let context_len = context_len.min(1024 * 1024);
    let mut pos = first_hunk.before.start.saturating_sub(context_len);
    let mut before_context_start = pos;
    let mut after_context_start = first_hunk.after.start.saturating_sub(context_len);
    let mut before_len = 0u32;
    let mut after_len = 0u32;
    let est_lines = if context_len > 64 {
        input.before.len().max(input.after.len())
    } else {
        0
    };
    let mut lines: Vec<(HunkLineKind, &'a [u8])> = Vec::with_capacity(est_lines);

    let flush_hunk = |pos: u32,
                      before_context_start: u32,
                      after_context_start: u32,
                      before_len: u32,
                      after_len: u32,
                      lines: &mut Vec<(HunkLineKind, &'a [u8])>,
                      sink: &mut S| {
        let end = pos
            .saturating_add(context_len)
            .min(input.before.len() as u32);
        for &token in &input.before[pos as usize..end as usize] {
            lines.push((HunkLineKind::Context, input.interner[token]));
        }
        let trailing = end - pos;
        let total_before = before_len + trailing;
        let total_after = after_len + trailing;
        let header_before_start = if total_before == 0 {
            before_context_start
        } else {
            before_context_start + 1
        };
        let header_after_start = if total_after == 0 {
            after_context_start
        } else {
            after_context_start + 1
        };
        sink.on_hunk(
            header_before_start,
            total_before,
            header_after_start,
            total_after,
            lines,
        );
        lines.clear();
    };

    for hunk in diff.hunks() {
        if hunk.before.start.saturating_sub(pos) > context_len.saturating_mul(2)
            && !lines.is_empty()
        {
            flush_hunk(
                pos,
                before_context_start,
                after_context_start,
                before_len,
                after_len,
                &mut lines,
                sink,
            );
            pos = hunk.before.start.saturating_sub(context_len);
            before_context_start = pos;
            after_context_start = hunk.after.start.saturating_sub(context_len);
            before_len = 0;
            after_len = 0;
        }
        for &token in &input.before[pos as usize..hunk.before.start as usize] {
            lines.push((HunkLineKind::Context, input.interner[token]));
        }
        let leading = hunk.before.start - pos;
        before_len += hunk.before.len() as u32 + leading;
        after_len += hunk.after.len() as u32 + leading;
        for &token in &input.before[hunk.before.start as usize..hunk.before.end as usize] {
            lines.push((HunkLineKind::Remove, input.interner[token]));
        }
        for &token in &input.after[hunk.after.start as usize..hunk.after.end as usize] {
            lines.push((HunkLineKind::Add, input.interner[token]));
        }
        pos = hunk.before.end;
    }

    if !lines.is_empty() {
        flush_hunk(
            pos,
            before_context_start,
            after_context_start,
            before_len,
            after_len,
            &mut lines,
            sink,
        );
    }
}

pub fn diff_blobs(path: &Path, before: &[u8], after: &[u8]) -> std::io::Result<BlobDiff> {
    diff_blobs_with_presence(path, Some(before), Some(after))
}

pub fn diff_blobs_with_presence(
    path: &Path,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> std::io::Result<BlobDiff> {
    diff_blobs_with_encoding(path, before, after, crate::TextEncoding::Auto)
}

pub fn diff_blobs_with_encoding(
    path: &Path,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
    requested: crate::TextEncoding,
) -> std::io::Result<BlobDiff> {
    let added = before.is_none();
    let deleted = after.is_none();
    let before_raw = before.unwrap_or_default();
    let after_raw = after.unwrap_or_default();
    let size_bytes = before_raw.len().max(after_raw.len()) as u64;
    if size_bytes > MAX_DIFF_BYTES as u64 {
        let is_binary = crate::encoding::is_likely_binary(before_raw)
            || crate::encoding::is_likely_binary(after_raw);
        return Ok(skipped_file_diff(
            path, size_bytes, is_binary, added, deleted,
        ));
    }

    let resolved_encoding = match requested {
        crate::TextEncoding::Auto => {
            let before_enc = if before_raw.is_empty() {
                Some(crate::TextEncoding::Utf8)
            } else {
                crate::encoding::detect_encoding(before_raw)
            };
            let after_enc = if after_raw.is_empty() {
                Some(crate::TextEncoding::Utf8)
            } else {
                crate::encoding::detect_encoding(after_raw)
            };
            match (before_enc, after_enc) {
                (None, _) | (_, None) => {
                    return Ok(skipped_file_diff(path, size_bytes, true, added, deleted));
                }
                (Some(b), Some(a)) => {
                    if a != crate::TextEncoding::Utf8 {
                        a
                    } else {
                        b
                    }
                }
            }
        }
        explicit => explicit,
    };

    let (decoded_before_owned, decoded_after_owned) =
        if resolved_encoding == crate::TextEncoding::Utf8
            && std::str::from_utf8(before_raw).is_ok()
            && std::str::from_utf8(after_raw).is_ok()
        {
            (None, None)
        } else {
            (
                crate::encoding::decode_bytes(before_raw, resolved_encoding).map(|d| d.text),
                crate::encoding::decode_bytes(after_raw, resolved_encoding).map(|d| d.text),
            )
        };
    let before_bytes = decoded_before_owned
        .as_deref()
        .map(str::as_bytes)
        .unwrap_or(before_raw);
    let after_bytes = decoded_after_owned
        .as_deref()
        .map(str::as_bytes)
        .unwrap_or(after_raw);

    let mut patch = patch_header(path, added, deleted);
    let mut rows = vec![DiffRow::FileHeader {
        path: path.to_path_buf(),
        added: 0,
        removed: 0,
        is_viewed: false,
    }];

    let input = InternedInput::new(before_bytes, after_bytes);
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);

    let mut collected = HunkCollector::default();
    collect_unified_hunks(&diff, &input, 3, &mut collected);

    let full_context_lines = (input.before.len().max(input.after.len()) as u32).saturating_add(1);
    let est_full_cap = patch.len() + before_bytes.len().max(after_bytes.len()) + 512;
    let mut full_collector = PatchOnlyCollector::with_capacity(est_full_cap);
    full_collector.patch.push_str(&patch);
    if !added
        && !deleted
        && collected.added == 0
        && collected.removed == 0
        && !input.before.is_empty()
    {
        let line_count = input.before.len() as u32;
        let context_lines: Vec<(HunkLineKind, &[u8])> = input
            .before
            .iter()
            .map(|&token| (HunkLineKind::Context, input.interner[token]))
            .collect();
        full_collector.on_hunk(1, line_count, 1, line_count, &context_lines);
    } else {
        collect_unified_hunks(&diff, &input, full_context_lines, &mut full_collector);
    }

    rows[0] = DiffRow::FileHeader {
        path: path.to_path_buf(),
        added: collected.added,
        removed: collected.removed,
        is_viewed: false,
    };
    rows.extend(collected.rows);
    patch.push_str(&collected.patch);
    Ok(BlobDiff {
        rows: Arc::new(rows),
        patch,
        full_patch: full_collector.patch,
        added: collected.added,
        removed: collected.removed,
        size_bytes,
        is_binary: false,
        encoding: resolved_encoding,
    })
}

/// Computes a full [`crate::FileDiff`] directly from two in-memory byte slices
/// without requiring a Git repository on disk.
pub fn diff_contents(path: &Path, before: &[u8], after: &[u8]) -> std::io::Result<crate::FileDiff> {
    use std::hash::{Hash, Hasher};

    let diff = diff_blobs_with_presence(path, Some(before), Some(after))?;
    let image = crate::DiffImageFormat::from_path(path).map(|format| crate::ImageDiff {
        before: Some(crate::ImageDiffSide {
            format,
            bytes: Arc::new(before.to_vec()),
            size_bytes: before.len() as u64,
        }),
        after: Some(crate::ImageDiffSide {
            format,
            bytes: Arc::new(after.to_vec()),
            size_bytes: after.len() as u64,
        }),
    });
    let (markdown_before, markdown_preview) = if is_markdown_path(path) {
        (
            crate::decode_bytes(before, diff.encoding).map(|d| Arc::new(d.text)),
            crate::decode_bytes(after, diff.encoding).map(|d| Arc::new(d.text)),
        )
    } else {
        (None, None)
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    before.len().hash(&mut hasher);
    before.hash(&mut hasher);
    after.len().hash(&mut hasher);
    after.hash(&mut hasher);
    let retain_raw = image.is_none() && before.len().max(after.len()) <= MAX_DIFF_BYTES;
    Ok(crate::FileDiff {
        path: path.to_path_buf(),
        old_path: None,
        rows: diff.rows,
        patch: Arc::new(normalize_quoted_patch_paths(diff.patch)),
        full_patch: Arc::new(normalize_quoted_patch_paths(diff.full_patch)),
        added: diff.added,
        removed: diff.removed,
        fingerprint: hasher.finish(),
        submodule: None,
        image,
        binary: None,
        markdown_preview,
        markdown_before,
        conflict_stages: None,
        encoding: diff.encoding,
        raw_before: retain_raw.then(|| Arc::new(before.to_vec())),
        raw_after: retain_raw.then(|| Arc::new(after.to_vec())),
    })
}

pub use githunk_util::path::is_markdown_path;

pub fn normalize_quoted_patch_paths(patch: String) -> String {
    if !patch.contains("--- a/\"") && !patch.contains("+++ b/\"") {
        return patch;
    }
    let mut normalized = String::with_capacity(patch.len());
    let mut in_header = true;
    for line in patch.split_inclusive('\n') {
        if in_header {
            if let Some(path) = line.strip_prefix("--- a/\"") {
                normalized.push_str("--- \"a/");
                normalized.push_str(path);
                continue;
            }
            if let Some(path) = line.strip_prefix("+++ b/\"") {
                normalized.push_str("+++ \"b/");
                normalized.push_str(path);
                continue;
            }
            if line.starts_with("+++ ") {
                in_header = false;
            }
        }
        normalized.push_str(line);
    }
    normalized
}

/// Extracts a bounded code excerpt around `[start_line, end_line]` from unified
/// [`DiffRow`] slices.
pub fn extract_code_excerpt_from_rows(
    rows: &[DiffRow],
    side: Option<&str>,
    start_line: Option<u32>,
    end_line: Option<u32>,
) -> Option<String> {
    const CONTEXT_PADDING: usize = 2;
    const MAX_EXCERPT_LINES: usize = 24;

    let start = start_line?;
    let end = end_line.unwrap_or(start).max(start);

    let code_lines: Vec<(Option<u32>, Option<u32>, &str)> = rows
        .iter()
        .filter_map(|row| match row {
            DiffRow::CodeLine {
                old_line,
                new_line,
                content,
                ..
            } => Some((*old_line, *new_line, content.as_ref())),
            _ => None,
        })
        .collect();
    if code_lines.is_empty() {
        return None;
    }

    let mut first_match = None;
    let mut last_match = None;
    for (idx, (old_line, new_line, _)) in code_lines.iter().enumerate() {
        let matched = match side {
            Some("original") => old_line.is_some_and(|line| line >= start && line <= end),
            Some("modified") => new_line.is_some_and(|line| line >= start && line <= end),
            _ => {
                new_line.is_some_and(|line| line >= start && line <= end)
                    || old_line.is_some_and(|line| line >= start && line <= end)
            }
        };
        if matched {
            first_match.get_or_insert(idx);
            last_match = Some(idx);
        }
    }

    let first = first_match?;
    let last = last_match?;
    let window_start = first.saturating_sub(CONTEXT_PADDING);
    let mut window_end = (last + CONTEXT_PADDING + 1).min(code_lines.len());
    if window_end.saturating_sub(window_start) > MAX_EXCERPT_LINES {
        window_end = (window_start + MAX_EXCERPT_LINES).min(code_lines.len());
    }

    let lines: Vec<String> = code_lines[window_start..window_end]
        .iter()
        .map(|(_, _, content)| content.trim_end_matches(['\r', '\n']).to_owned())
        .collect();

    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub fn skipped_file_diff(
    path: &Path,
    size_bytes: u64,
    is_binary: bool,
    added: bool,
    deleted: bool,
) -> BlobDiff {
    let mut patch = patch_header(path, added, deleted);
    patch.push_str(if is_binary {
        "Binary files differ\n"
    } else {
        "Large file skipped\n"
    });
    let rows = vec![
        DiffRow::FileHeader {
            path: path.to_path_buf(),
            added: 0,
            removed: 0,
            is_viewed: false,
        },
        DiffRow::LargeFileNotice {
            size_bytes,
            is_binary,
        },
    ];
    let full_patch = patch.clone();
    BlobDiff {
        rows: Arc::new(rows),
        patch,
        full_patch,
        added: 0,
        removed: 0,
        size_bytes,
        is_binary,
        encoding: crate::TextEncoding::Utf8,
    }
}

fn patch_header(path: &Path, added: bool, deleted: bool) -> String {
    patch_header_for_os(path, added, deleted, cfg!(windows))
}

fn patch_header_for_os(
    path: &Path,
    added: bool,
    deleted: bool,
    windows_separators: bool,
) -> String {
    let path = if windows_separators {
        githunk_util::path::to_posix_path_string(path)
    } else {
        path.to_string_lossy().into_owned()
    };
    let old = patch_path("a/", &path);
    let new = patch_path("b/", &path);
    let mut patch = format!("diff --git {old} {new}\n");
    if added {
        patch.push_str("new file mode 100644\n");
    } else if deleted {
        patch.push_str("deleted file mode 100644\n");
    }
    patch.push_str(if added { "--- /dev/null\n" } else { "--- " });
    if !added {
        patch.push_str(&old);
        patch.push('\n');
    }
    patch.push_str(if deleted { "+++ /dev/null\n" } else { "+++ " });
    if !deleted {
        patch.push_str(&new);
        patch.push('\n');
    }
    patch
}

fn patch_path(prefix: &str, path: &str) -> String {
    quote_patch_path(&format!("{prefix}{path}"))
}

fn quote_patch_path(path: &str) -> String {
    if path
        .bytes()
        .all(|byte| (0x20..=0x7e).contains(&byte) && byte != b'"' && byte != b'\\')
    {
        return path.to_owned();
    }
    let mut quoted = String::from("\"");
    for byte in path.bytes() {
        match byte {
            b'"' => quoted.push_str("\\\""),
            b'\\' => quoted.push_str("\\\\"),
            b'\n' => quoted.push_str("\\n"),
            b'\r' => quoted.push_str("\\r"),
            b'\t' => quoted.push_str("\\t"),
            byte if byte.is_ascii_graphic() || byte == b' ' => quoted.push(byte as char),
            byte => quoted.push_str(&format!("\\{byte:03o}")),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_header_normalizes_windows_backslashes_to_posix() {
        let header = patch_header_for_os(Path::new(r"src\nested\main.rs"), false, false, true);
        assert!(header.starts_with("diff --git a/src/nested/main.rs b/src/nested/main.rs\n"));
        assert!(header.contains("--- a/src/nested/main.rs\n"));
        assert!(header.contains("+++ b/src/nested/main.rs\n"));
        assert!(!header.contains('\\'));
    }

    #[test]
    fn emits_line_numbers_and_hunk_header() {
        let diff = diff_blobs(Path::new("a.rs"), b"one\ntwo\n", b"one\nthree\n").unwrap();
        assert_eq!(diff.added, 1);
        assert_eq!(diff.removed, 1);
        assert!(diff.patch.contains("@@ -1,2 +1,2 @@\n one\n-two\n+three\n"));
        assert!(matches!(&diff.rows[1], DiffRow::HunkHeader { .. }));
        assert!(diff.rows.iter().any(|row| matches!(
            row,
            DiffRow::CodeLine {
                old_line: Some(2),
                new_line: None,
                kind: LineKind::Removed,
                ..
            }
        )));
        assert!(diff.rows.iter().any(|row| matches!(
            row,
            DiffRow::CodeLine {
                old_line: None,
                new_line: Some(2),
                kind: LineKind::Added,
                ..
            }
        )));
    }

    #[test]
    fn binary_content_short_circuits() {
        let diff = diff_blobs(Path::new("image.png"), b"abc", b"a\0c").unwrap();
        assert!(matches!(
            diff.rows[1],
            DiffRow::LargeFileNotice {
                is_binary: true,
                ..
            }
        ));
    }

    #[test]
    fn skipped_diff_reports_the_original_size_without_content() {
        let diff = skipped_file_diff(Path::new("large.bin"), u64::MAX, false, false, false);
        assert!(diff.patch.contains("Large file skipped\n"));
        assert!(matches!(
            diff.rows[1],
            DiffRow::LargeFileNotice {
                size_bytes: u64::MAX,
                is_binary: false,
            }
        ));
        let added = skipped_file_diff(Path::new("large.bin"), u64::MAX, false, true, false);
        assert!(
            added
                .patch
                .contains("new file mode 100644\n--- /dev/null\n")
        );
        let deleted = skipped_file_diff(Path::new("large.bin"), u64::MAX, false, false, true);
        assert!(
            deleted
                .patch
                .contains("deleted file mode 100644\n--- a/large.bin\n+++ /dev/null\n")
        );
    }

    #[test]
    fn empty_additions_and_deletions_keep_their_file_headers() {
        let added = diff_blobs_with_presence(Path::new("empty.txt"), None, Some(b"")).unwrap();
        assert!(
            added
                .patch
                .contains("new file mode 100644\n--- /dev/null\n")
        );
        assert!(!added.patch.contains("+++ /dev/null"));

        let deleted = diff_blobs_with_presence(Path::new("empty.txt"), Some(b""), None).unwrap();
        assert!(deleted.patch.contains("deleted file mode 100644\n"));
        assert!(deleted.patch.contains("+++ /dev/null\n"));
        assert!(!deleted.patch.contains("--- /dev/null"));
    }

    #[test]
    fn identical_content_has_only_file_header() {
        let diff = diff_blobs(Path::new("a.rs"), b"same\n", b"same\n").unwrap();
        assert_eq!(diff.rows.len(), 1);
        assert_eq!(diff.added, 0);
        assert_eq!(diff.removed, 0);
    }

    #[test]
    fn multiple_hunks_keep_line_numbers_and_statistics() {
        let before =
            b"alpha\nbeta\ngamma\ndelta\nepsilon\nzeta\neta\ntheta\niota\nkappa\nlambda\nmu\n";
        let after =
            b"ALPHA\nbeta\ngamma\ndelta\nepsilon\nzeta\neta\ntheta\niota\nkappa\nLAMBDA\nmu\n";
        let diff = diff_blobs(Path::new("multi.rs"), before, after).unwrap();

        assert_eq!(diff.added, 2);
        assert_eq!(diff.removed, 2);
        assert!(matches!(
            &diff.rows[0],
            DiffRow::FileHeader {
                added: 2,
                removed: 2,
                ..
            }
        ));
        let headers: Vec<_> = diff
            .rows
            .iter()
            .filter_map(|row| match row {
                DiffRow::HunkHeader {
                    hunk_idx,
                    header_text,
                    ..
                } => Some((*hunk_idx, header_text.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(
            headers,
            vec![(0, "@@ -1,4 +1,4 @@"), (6, "@@ -8,5 +8,5 @@")]
        );

        let code_lines: Vec<_> = diff
            .rows
            .iter()
            .filter_map(|row| match row {
                DiffRow::CodeLine {
                    old_line,
                    new_line,
                    kind,
                    content,
                    ..
                } => Some((*old_line, *new_line, *kind, content.as_ref())),
                _ => None,
            })
            .collect();
        assert_eq!(code_lines.len(), 11);
        for expected in [
            (Some(1), None, LineKind::Removed, "alpha"),
            (None, Some(1), LineKind::Added, "ALPHA"),
            (Some(2), Some(2), LineKind::Context, "beta"),
            (Some(11), None, LineKind::Removed, "lambda"),
            (None, Some(11), LineKind::Added, "LAMBDA"),
            (Some(12), Some(12), LineKind::Context, "mu"),
        ] {
            assert!(code_lines.contains(&expected), "missing {expected:?}");
        }
    }

    #[test]
    fn no_trailing_newlines_emit_markers_for_both_sides() {
        let diff = diff_blobs(Path::new("eof.txt"), b"one\ntwo", b"one\nthree").unwrap();

        assert_eq!(diff.added, 1);
        assert_eq!(diff.removed, 1);
        assert!(diff.patch.contains(
            "-two\n\\ No newline at end of file\n+three\n\\ No newline at end of file\n"
        ));
        assert_eq!(
            diff.patch.matches("\\ No newline at end of file\n").count(),
            2
        );
        let contents: Vec<_> = diff
            .rows
            .iter()
            .filter_map(|row| match row {
                DiffRow::CodeLine { content, .. } => Some(content.as_ref()),
                _ => None,
            })
            .collect();
        assert_eq!(contents, ["one", "two", "three"]);
    }

    #[test]
    fn invalid_utf8_is_lossy_without_panicking() {
        let diff = diff_blobs(Path::new("invalid.txt"), b"same\n\xff\n", b"same\n\xfe\n").unwrap();

        assert_eq!(diff.added, 1);
        assert_eq!(diff.removed, 1);
        assert!(diff.patch.contains("-\u{fffd}\n+\u{fffd}\n"));
        let changed: Vec<_> = diff
            .rows
            .iter()
            .filter_map(|row| match row {
                DiffRow::CodeLine { kind, content, .. } if *kind != LineKind::Context => {
                    Some(content.as_ref())
                }
                _ => None,
            })
            .collect();
        assert_eq!(changed, ["\u{fffd}", "\u{fffd}"]);
    }

    #[test]
    fn binary_detection_stops_at_the_probe_window_boundary() {
        let mut inside = vec![b'x'; 8000];
        inside[7999] = 0;
        let binary = diff_blobs(Path::new("inside.bin"), b"old", &inside).unwrap();
        assert!(binary.is_binary);
        assert!(matches!(
            binary.rows[1],
            DiffRow::LargeFileNotice {
                is_binary: true,
                ..
            }
        ));

        let mut outside = vec![b'x'; 8001];
        outside[8000] = 0;
        let text = diff_blobs(Path::new("outside.bin"), b"old", &outside).unwrap();
        assert!(!text.is_binary);
        assert_eq!(text.size_bytes, 8001);
        assert_eq!(text.added, 1);
        assert_eq!(text.removed, 1);
        assert!(text.rows.len() > 2);
        assert!(!text.patch.contains("Binary files differ\n"));
    }

    #[test]
    fn diff_size_limit_is_inclusive() {
        let at_limit = vec![b'x'; MAX_DIFF_BYTES];
        let allowed = diff_blobs(Path::new("limit.txt"), b"old", &at_limit).unwrap();
        assert!(!allowed.is_binary);
        assert_eq!(allowed.size_bytes, MAX_DIFF_BYTES as u64);
        assert_eq!(allowed.added, 1);
        assert_eq!(allowed.removed, 1);
        assert!(matches!(allowed.rows[1], DiffRow::HunkHeader { .. }));
        assert!(!allowed.patch.contains("Large file skipped\n"));

        let over_limit = vec![b'x'; MAX_DIFF_BYTES + 1];
        let skipped = diff_blobs(Path::new("limit.txt"), b"old", &over_limit).unwrap();
        assert!(!skipped.is_binary);
        assert_eq!(skipped.size_bytes, MAX_DIFF_BYTES as u64 + 1);
        assert_eq!(skipped.added, 0);
        assert_eq!(skipped.removed, 0);
        assert_eq!(skipped.rows.len(), 2);
        assert!(matches!(
            skipped.rows[1],
            DiffRow::LargeFileNotice {
                size_bytes,
                is_binary: false,
            } if size_bytes == MAX_DIFF_BYTES as u64 + 1
        ));
        assert!(skipped.patch.ends_with("Large file skipped\n"));
    }

    #[test]
    fn patch_headers_quote_spaces_and_special_path_characters() {
        let spaced = diff_blobs(
            Path::new("dir with space/file name.txt"),
            b"old\n",
            b"new\n",
        )
        .unwrap();
        assert!(spaced.patch.starts_with(concat!(
            "diff --git a/dir with space/file name.txt b/dir with space/file name.txt\n",
            "--- a/dir with space/file name.txt\n",
            "+++ b/dir with space/file name.txt\n",
        )));

        let unix_special_header = patch_header_for_os(
            Path::new("dir with space/quote\"back\\slash\nname.txt"),
            false,
            false,
            false,
        );
        let quoted_old = r#""a/dir with space/quote\"back\\slash\nname.txt""#;
        let quoted_new = r#""b/dir with space/quote\"back\\slash\nname.txt""#;
        let expected =
            format!("diff --git {quoted_old} {quoted_new}\n--- {quoted_old}\n+++ {quoted_new}\n");
        assert_eq!(unix_special_header, expected);

        #[cfg(not(windows))]
        {
            let special = diff_blobs(
                Path::new("dir with space/quote\"back\\slash\nname.txt"),
                b"old\n",
                b"new\n",
            )
            .unwrap();
            assert!(special.patch.starts_with(&expected), "{:?}", special.patch);
        }
    }

    #[test]
    fn full_patch_retains_entire_file_while_patch_uses_standard_context() {
        let before = (1..=20).map(|i| format!("line {i}\n")).collect::<String>();
        let after = (1..=20)
            .map(|i| {
                if i == 10 {
                    "line 10 changed\n".to_string()
                } else {
                    format!("line {i}\n")
                }
            })
            .collect::<String>();
        let diff = diff_blobs(Path::new("long.txt"), before.as_bytes(), after.as_bytes()).unwrap();

        assert!(diff.patch.contains(" line 7\n"));
        assert!(!diff.patch.contains(" line 1\n"));
        assert!(!diff.patch.contains(" line 20\n"));

        assert!(diff.full_patch.contains("@@ -1,20 +1,20 @@\n"));
        assert!(diff.full_patch.contains(" line 1\n"));
        assert!(diff.full_patch.contains("-line 10\n+line 10 changed\n"));
        assert!(diff.full_patch.contains(" line 20\n"));
    }

    #[test]
    fn truncates_huge_single_line_rows_without_altering_patches() {
        let mut huge_utf8 = "a".repeat(MAX_DISPLAY_LINE_BYTES - 1);
        huge_utf8.push('界'); // 3-byte char straddling MAX_DISPLAY_LINE_BYTES
        huge_utf8.push_str(&"b".repeat(512));
        let after = format!("{huge_utf8}\n");

        let diff = diff_blobs(Path::new("bundle.min.js"), b"old\n", after.as_bytes()).unwrap();
        let added_row = diff
            .rows
            .iter()
            .find_map(|row| match row {
                DiffRow::CodeLine {
                    kind: LineKind::Added,
                    content,
                    ..
                } => Some(content.as_ref()),
                _ => None,
            })
            .expect("added row");

        assert!(added_row.contains("… [truncated "));
        assert!(added_row.len() < huge_utf8.len());
        assert!(diff.patch.contains(&huge_utf8));
        assert!(diff.full_patch.contains(&huge_utf8));
    }

    #[test]
    fn emits_full_context_hunk_in_full_patch_for_identical_blobs() {
        let content = b"alpha\nbeta\ngamma\n";
        let diff = diff_blobs(Path::new("renamed.rs"), content, content).unwrap();
        assert_eq!(diff.added, 0);
        assert_eq!(diff.removed, 0);
        assert!(!diff.patch.contains("@@ "));
        assert!(
            diff.full_patch
                .contains("@@ -1,3 +1,3 @@\n alpha\n beta\n gamma\n")
        );
    }
}
