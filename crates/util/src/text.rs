//! Pure UTF-8 text, line-replacement, lexical path, and label-formatting helpers.

use std::borrow::Cow;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

pub const MAX_DISPLAY_LINE_BYTES: usize = 4096;

/// Clamps `idx` down to the nearest valid UTF-8 char boundary in `s`.
#[inline]
pub fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Truncates an oversized single line for display rows at a valid UTF-8 boundary,
/// keeping raw patch strings untouched.
pub fn truncate_display_line(line: &str) -> Cow<'_, str> {
    if line.len() <= MAX_DISPLAY_LINE_BYTES {
        return Cow::Borrowed(line);
    }
    let cut = clamp_char_boundary(line, MAX_DISPLAY_LINE_BYTES);
    let omitted = line.len() - cut;
    Cow::Owned(format!("{} … [truncated {} bytes]", &line[..cut], omitted))
}

#[derive(Clone, Copy)]
enum WordKind {
    Word,
    Whitespace,
    Break,
}

fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036F}'
            | '\u{0591}'..='\u{05BD}'
            | '\u{05BF}'
            | '\u{05C1}'..='\u{05C2}'
            | '\u{05C4}'..='\u{05C5}'
            | '\u{05C7}'
            | '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            | '\u{06D6}'..='\u{06DC}'
            | '\u{06DF}'..='\u{06E4}'
            | '\u{06E7}'..='\u{06E8}'
            | '\u{06EA}'..='\u{06ED}'
            | '\u{08D3}'..='\u{08E1}'
            | '\u{08E3}'..='\u{08FF}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}

fn is_word_character(character: char) -> bool {
    let hebrew_or_arabic = matches!(
        character,
        '\u{0590}'..='\u{05FF}'
            | '\u{0600}'..='\u{06FF}'
            | '\u{0750}'..='\u{077F}'
            | '\u{0870}'..='\u{08FF}'
            | '\u{FB1D}'..='\u{FB4F}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
            | '\u{10EC0}'..='\u{10EFF}'
    ) && (character.is_alphanumeric() || is_combining_mark(character));

    let greek = matches!(character, '\u{0370}'..='\u{03FF}' | '\u{1F00}'..='\u{1FFF}')
        && (character.is_alphanumeric() || is_combining_mark(character));

    let latin_or_cyrillic = matches!(
        character,
        '\u{00C0}'..='\u{024F}'
            | '\u{0400}'..='\u{04FF}'
            | '\u{1E00}'..='\u{1EFF}'
            | '\u{0300}'..='\u{036F}'
    ) && (character.is_alphanumeric() || is_combining_mark(character));

    character == '_'
        || character.is_ascii_alphanumeric()
        || latin_or_cyrillic
        || hebrew_or_arabic
        || greek
        || matches!(
            character,
            '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{AC00}'..='\u{D7A3}'
        )
}

fn word_kind(character: char) -> WordKind {
    if is_word_character(character) {
        WordKind::Word
    } else if character.is_whitespace() && !matches!(character, '\n' | '\r') {
        WordKind::Whitespace
    } else {
        WordKind::Break
    }
}

/// Computes a bounded VS Code / GPUI Base-compatible word range around `offset`.
///
/// Treats ASCII/Latin/Cyrillic/Greek/Hebrew/Arabic/Korean letters, digits,
/// underscores, and combining marks as word characters while breaking on
/// punctuation, math signs (`×`, `÷`), and CJK ideographs.
pub fn word_range(text: &str, offset: usize) -> Option<Range<usize>> {
    let mut offset = clamp_char_boundary(text, offset);
    if offset == text.len() {
        let last = text
            .chars()
            .next_back()
            .filter(|character| !matches!(character, '\n' | '\r'))?;
        offset -= last.len_utf8();
    }
    let character = text[offset..].chars().next()?;
    let kind = word_kind(character);
    let connects = |character: &char| {
        matches!(
            (kind, word_kind(*character)),
            (WordKind::Word, WordKind::Word) | (WordKind::Whitespace, WordKind::Whitespace)
        )
    };
    let start = text[..offset]
        .chars()
        .rev()
        .take(128)
        .take_while(connects)
        .fold(offset, |offset, character| offset - character.len_utf8());
    let end = offset + character.len_utf8();
    let end = text[end..]
        .chars()
        .take(128)
        .take_while(connects)
        .fold(end, |offset, character| offset + character.len_utf8());
    Some(start..end)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextLineReplaceError {
    OutOfRange {
        start_line: usize,
        end_line: usize,
        total_lines: usize,
    },
    ContentMismatch {
        line: usize,
    },
}

fn split_replacement_lines(replacement: &str) -> Vec<&str> {
    if replacement.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = replacement.split('\n').collect();
    if replacement.ends_with('\n') && lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

/// Replaces 1-indexed inclusive `start_line..=end_line` in `source`, verifying
/// `expected_lines` against the current content before mutating. Preserves LF
/// vs CRLF line endings and whether `source` ended with a newline.
pub fn replace_lines_in_text(
    source: &str,
    start_line: usize,
    end_line: usize,
    expected_lines: &[String],
    replacement: &str,
) -> Result<String, TextLineReplaceError> {
    let has_crlf = source.contains("\r\n");
    let eol = if has_crlf { "\r\n" } else { "\n" };
    let trailing_newline = source.ends_with('\n');
    let normalized = source.replace("\r\n", "\n");
    let mut lines: Vec<&str> = if normalized.is_empty() {
        Vec::new()
    } else {
        normalized.split('\n').collect()
    };
    if trailing_newline && lines.last() == Some(&"") {
        lines.pop();
    }

    let total_lines = lines.len();
    if start_line == 0 || end_line < start_line || end_line > total_lines {
        return Err(TextLineReplaceError::OutOfRange {
            start_line,
            end_line,
            total_lines,
        });
    }

    let start_ix = start_line - 1;
    let end_ix = end_line;
    if !expected_lines.is_empty() {
        if expected_lines.len() != (end_ix - start_ix) {
            return Err(TextLineReplaceError::ContentMismatch { line: start_line });
        }
        for (offset, expected) in expected_lines.iter().enumerate() {
            let line_ix = start_ix + offset;
            if lines[line_ix] != expected.as_str() {
                return Err(TextLineReplaceError::ContentMismatch { line: line_ix + 1 });
            }
        }
    }

    let replacement_norm = replacement.replace("\r\n", "\n");
    let replacement_lines = split_replacement_lines(&replacement_norm);

    let mut out_lines: Vec<&str> =
        Vec::with_capacity(lines.len() - (end_ix - start_ix) + replacement_lines.len());
    out_lines.extend_from_slice(&lines[..start_ix]);
    out_lines.extend_from_slice(&replacement_lines);
    out_lines.extend_from_slice(&lines[end_ix..]);

    if out_lines.is_empty() {
        return Ok(String::new());
    }
    let mut result = out_lines.join(eol);
    if trailing_newline {
        result.push_str(eol);
    }
    Ok(result)
}

/// Pure lexical path normalization (collapses `.` and `..` without touching
/// the local filesystem), safe on WASM and remote paths.
pub fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut stack: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match stack.last() {
                Some(Component::Normal(_)) => {
                    stack.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => stack.push(component),
            },
            other => stack.push(other),
        }
    }
    let mut out = PathBuf::new();
    for component in stack {
        out.push(component.as_os_str());
    }
    out
}

/// Format a byte count into a compact human-readable string (B, KB, MB, GB).
pub fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Format a normalized 1-based line or inclusive line range label (`L3` or `L2–L5`).
pub fn format_line_range_label(start: usize, end: usize) -> String {
    let lo = start.min(end).max(1);
    let hi = start.max(end).max(lo);
    if hi > lo {
        format!("L{lo}–L{hi}")
    } else {
        format!("L{lo}")
    }
}

/// Format an optional 1-based line range (`L3`, `L2–L5`, or empty string).
pub fn format_optional_line_range_label(start: Option<u32>, end: Option<u32>) -> String {
    match (start, end) {
        (Some(s), Some(e)) if e > s => format!("L{s}–L{e}"),
        (Some(s), _) => format!("L{s}"),
        (None, Some(e)) => format!("L{e}"),
        (None, None) => String::new(),
    }
}

/// Format a path and 1-based line or line range reference (`src/a.rs:L2–L5`).
pub fn format_line_reference(path: &str, start: usize, end: usize) -> String {
    format!("{path}:{}", format_line_range_label(start, end))
}

/// Converts arbitrary text into a safe ASCII filename segment, falling back to
/// `fallback` if no ASCII alphanumeric, `_`, or `-` characters remain.
pub fn sanitize_filename_segment(raw: &str, fallback: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        fallback.to_owned()
    } else {
        out
    }
}

/// Formats an ISO-8601 date/timestamp prefix as `YYYY-MM-DD HH:MM:SS` or
/// `YYYY-MM-DD`, returning the input unchanged when it does not match.
pub fn format_iso_date(value: &str) -> String {
    let Some(prefix) = value.get(..10) else {
        return value.to_owned();
    };
    let bytes = prefix.as_bytes();
    let month_ok = matches!(
        &bytes[5..7],
        b"01"
            | b"02"
            | b"03"
            | b"04"
            | b"05"
            | b"06"
            | b"07"
            | b"08"
            | b"09"
            | b"10"
            | b"11"
            | b"12"
    );
    let valid_date = bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && month_ok
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit);
    if !valid_date {
        return value.to_owned();
    }
    if let Some(time_part) = value.get(10..19) {
        let tb = time_part.as_bytes();
        let valid_time = matches!(tb[0], b'T' | b't' | b' ')
            && tb[1..3].iter().all(u8::is_ascii_digit)
            && tb[3] == b':'
            && tb[4..6].iter().all(u8::is_ascii_digit)
            && tb[6] == b':'
            && tb[7..9].iter().all(u8::is_ascii_digit);
        if valid_time {
            return format!("{prefix} {}", &time_part[1..]);
        }
    }
    prefix.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_human_scales_across_units() {
        assert_eq!(format_bytes_human(0), "0 B");
        assert_eq!(format_bytes_human(512), "512 B");
        assert_eq!(format_bytes_human(1024), "1.0 KB");
        assert_eq!(format_bytes_human(1536), "1.5 KB");
        assert_eq!(format_bytes_human(1024 * 1024), "1.00 MB");
        assert_eq!(format_bytes_human(2 * 1024 * 1024 * 1024), "2.00 GB");
    }

    #[test]
    fn clamp_and_truncate_respect_utf8_boundaries() {
        let s = "a你好b";
        assert_eq!(clamp_char_boundary(s, 0), 0);
        assert_eq!(clamp_char_boundary(s, 2), 1);
        assert_eq!(clamp_char_boundary(s, 4), 4);
        assert_eq!(clamp_char_boundary(s, 99), s.len());

        let long = "x".repeat(MAX_DISPLAY_LINE_BYTES + 10);
        let truncated = truncate_display_line(&long);
        assert!(truncated.contains("truncated 10 bytes"));
    }

    #[test]
    fn replace_lines_in_text_preserves_endings_and_validates_expected() {
        let src = "a\r\nb\r\nc\r\n";
        let out = replace_lines_in_text(src, 2, 2, &["b".into()], "B1\nB2").unwrap();
        assert_eq!(out, "a\r\nB1\r\nB2\r\nc\r\n");

        let no_nl = "a\nb\nc";
        let out2 = replace_lines_in_text(no_nl, 2, 2, &["b".into()], "X").unwrap();
        assert_eq!(out2, "a\nX\nc");

        assert_eq!(
            replace_lines_in_text(no_nl, 2, 2, &["wrong".into()], "X"),
            Err(TextLineReplaceError::ContentMismatch { line: 2 })
        );
        assert_eq!(
            replace_lines_in_text(no_nl, 0, 1, &[], "X"),
            Err(TextLineReplaceError::OutOfRange {
                start_line: 0,
                end_line: 1,
                total_lines: 3
            })
        );
    }

    #[test]
    fn line_labels_paths_and_filenames_format_cleanly() {
        assert_eq!(format_line_range_label(3, 3), "L3");
        assert_eq!(format_line_range_label(5, 2), "L2–L5");
        assert_eq!(format_line_reference("src/a.rs", 2, 5), "src/a.rs:L2–L5");
        assert_eq!(format_optional_line_range_label(Some(4), Some(9)), "L4–L9");
        assert_eq!(format_optional_line_range_label(Some(4), None), "L4");
        assert_eq!(format_optional_line_range_label(None, None), "");
        assert_eq!(
            normalize_lexical_path(Path::new("/a/./b/../c")),
            PathBuf::from("/a/c")
        );
        assert_eq!(
            sanitize_filename_segment("my repo/v1!", "repo"),
            "my-repo-v1"
        );
        assert_eq!(sanitize_filename_segment("///", "repo"), "repo");
    }

    #[test]
    fn word_range_handles_identifiers_and_cjk_breaks() {
        let s = "let foo_bar = 你好;";
        assert_eq!(word_range(s, 5), Some(4..11));
        assert_eq!(&s[word_range(s, 14).unwrap()], "你");
    }

    #[test]
    fn format_iso_date_normalizes_valid_prefixes_and_preserves_invalid() {
        assert_eq!(
            format_iso_date("2026-12-15T14:30:05Z"),
            "2026-12-15 14:30:05"
        );
        assert_eq!(
            format_iso_date("2026-12-15 08:01:02 +0800"),
            "2026-12-15 08:01:02"
        );
        assert_eq!(format_iso_date("2026-12-15"), "2026-12-15");
        assert_eq!(
            format_iso_date("2026-13-15T10:00:00Z"),
            "2026-13-15T10:00:00Z"
        );
        assert_eq!(format_iso_date("short"), "short");
    }
}
