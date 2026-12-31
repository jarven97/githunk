//! Pure, non-destructive text & JSON comparison transforms used by both
//! Scratch Compare and the JetBrains-inspired Detached Repo Diff window.

use std::path::Path;

use serde_json::Value;

use crate::FileDiff;
use crate::diff_engine::diff_contents;

/// View-level transformation options applied before diffing two text buffers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct CompareTransformOptions {
    /// Pretty-print valid JSON with 2-space indentation.
    pub format_json: bool,
    /// Recursively sort JSON object keys alphabetically (implies JSON parsing;
    /// preserves array element order).
    pub sort_json_keys: bool,
    /// Normalize line endings (`\r\n`/`\r` -> `\n`) and trim trailing horizontal whitespace.
    pub ignore_whitespace: bool,
}

impl CompareTransformOptions {
    pub const fn wants_json_transform(self) -> bool {
        self.format_json || self.sort_json_keys
    }
}

/// Structured location of a JSON syntax error for inline UI pills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonErrorLocation {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

/// Outcome of computing a transformed scratch or repo JSON diff.
#[derive(Debug, Clone)]
pub struct ScratchCompareResult {
    pub file_diff: FileDiff,
    pub left_json_error: Option<JsonErrorLocation>,
    pub right_json_error: Option<JsonErrorLocation>,
    pub left_formatted: bool,
    pub right_formatted: bool,
}

/// Heuristic check for whether a path or text buffer looks like JSON.
pub fn looks_like_json(path: Option<&Path>, text: &str) -> bool {
    if let Some(ext) = path.and_then(|p| p.extension()).and_then(|e| e.to_str())
        && matches!(
            ext.to_ascii_lowercase().as_str(),
            "json" | "jsonc" | "geojson" | "ipynb" | "webmanifest" | "arb"
        )
    {
        return true;
    }
    let trimmed = text.trim();
    (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
}

/// Recursively sort all JSON object keys alphabetically while preserving array order.
fn sort_json_value(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map
                .into_iter()
                .map(|(k, v)| (k, sort_json_value(v)))
                .collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let mut sorted = serde_json::Map::with_capacity(entries.len());
            for (k, v) in entries {
                sorted.insert(k, v);
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sort_json_value).collect()),
        other => other,
    }
}

/// Parse and pretty-print JSON with 2-space indentation.
///
/// When `sort_keys` is true, object keys are recursively sorted alphabetically
/// while array order is strictly preserved.
pub fn format_json_text(input: &str, sort_keys: bool) -> Result<String, JsonErrorLocation> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let parsed: Value = serde_json::from_str(trimmed).map_err(|err| JsonErrorLocation {
        line: err.line(),
        column: err.column(),
        message: err.to_string(),
    })?;
    let transformed = if sort_keys {
        sort_json_value(parsed)
    } else {
        parsed
    };
    let mut formatted =
        serde_json::to_string_pretty(&transformed).map_err(|err| JsonErrorLocation {
            line: err.line(),
            column: err.column(),
            message: err.to_string(),
        })?;
    if !formatted.ends_with('\n') {
        formatted.push('\n');
    }
    Ok(formatted)
}

/// Normalize CRLF/CR line endings to LF and strip trailing spaces/tabs on each line.
pub fn normalize_whitespace(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let had_trailing_newline = normalized.ends_with('\n');
    let mut out = String::with_capacity(normalized.len());
    let mut lines = normalized.lines().peekable();
    while let Some(line) = lines.next() {
        out.push_str(line.trim_end_matches([' ', '\t']));
        if lines.peek().is_some() || had_trailing_newline {
            out.push('\n');
        }
    }
    out
}

fn transform_side_bytes(
    raw: &[u8],
    opts: CompareTransformOptions,
) -> (Vec<u8>, Option<JsonErrorLocation>, bool) {
    if !opts.wants_json_transform() && !opts.ignore_whitespace {
        return (raw.to_vec(), None, false);
    }
    let Ok(text) = std::str::from_utf8(raw) else {
        // Binary or non-UTF-8 content passes through untouched.
        return (raw.to_vec(), None, false);
    };
    let mut current = text.to_string();
    let mut json_error = None;
    let mut formatted = false;

    if opts.wants_json_transform() {
        match format_json_text(&current, opts.sort_json_keys) {
            Ok(pretty) => {
                if !current.trim().is_empty() {
                    formatted = true;
                }
                current = pretty;
            }
            Err(err) => {
                json_error = Some(err);
            }
        }
    }
    if opts.ignore_whitespace {
        current = normalize_whitespace(&current);
    }
    (current.into_bytes(), json_error, formatted)
}

/// Compute a `FileDiff` between two arbitrary byte buffers after applying
/// non-destructive view transforms (JSON formatting, key sorting, whitespace normalization).
///
/// Invalid JSON on either side never blocks diffing: the error location is reported
/// in `left_json_error` / `right_json_error` and raw text diff still proceeds.
pub fn compute_scratch_diff(
    path_hint: &Path,
    left: &[u8],
    right: &[u8],
    opts: CompareTransformOptions,
) -> std::io::Result<ScratchCompareResult> {
    let (left_bytes, left_json_error, left_formatted) = transform_side_bytes(left, opts);
    let (right_bytes, right_json_error, right_formatted) = transform_side_bytes(right, opts);
    let file_diff = diff_contents(path_hint, &left_bytes, &right_bytes)?;
    Ok(ScratchCompareResult {
        file_diff,
        left_json_error,
        right_json_error,
        left_formatted,
        right_formatted,
    })
}

/// Reconstruct the complete `before` and `after` text buffers from a full-context
/// unified diff patch (such as `FileDiff.full_patch`).
///
/// Returns `None` if the patch contains no hunk headers or appears empty/binary.
pub fn extract_before_after_from_full_patch(full_patch: &str) -> Option<(String, String)> {
    let mut before_lines: Vec<&str> = Vec::new();
    let mut after_lines: Vec<&str> = Vec::new();
    let mut in_hunk = false;
    let mut seen_hunk = false;
    let mut last_kind: Option<char> = None;
    let mut before_no_newline = false;
    let mut after_no_newline = false;

    for raw_line in full_patch.lines() {
        if raw_line.starts_with("@@ ") {
            in_hunk = true;
            seen_hunk = true;
            last_kind = None;
            continue;
        }
        if !in_hunk {
            if raw_line.starts_with("Binary files ") || raw_line.starts_with("GIT binary patch") {
                return None;
            }
            continue;
        }
        if raw_line.starts_with("\\ No newline at end of file") {
            match last_kind {
                Some('-') => before_no_newline = true,
                Some('+') => after_no_newline = true,
                Some(' ') => {
                    before_no_newline = true;
                    after_no_newline = true;
                }
                _ => {}
            }
            continue;
        }
        if let Some(rest) = raw_line.strip_prefix(' ') {
            before_lines.push(rest);
            after_lines.push(rest);
            last_kind = Some(' ');
        } else if let Some(rest) = raw_line.strip_prefix('-') {
            before_lines.push(rest);
            last_kind = Some('-');
        } else if let Some(rest) = raw_line.strip_prefix('+') {
            after_lines.push(rest);
            last_kind = Some('+');
        }
    }

    if !seen_hunk {
        return None;
    }

    let mut before = before_lines.join("\n");
    if !before_lines.is_empty() && !before_no_newline {
        before.push('\n');
    }
    let mut after = after_lines.join("\n");
    if !after_lines.is_empty() && !after_no_newline {
        after.push('\n');
    }
    Some((before, after))
}

/// Apply JSON formatting / key sorting / whitespace transforms to an existing
/// repository diff by reconstructing before/after from its `full_patch`.
pub fn transform_full_patch(
    path: &Path,
    full_patch: &str,
    opts: CompareTransformOptions,
) -> std::io::Result<Option<ScratchCompareResult>> {
    let Some((before, after)) = extract_before_after_from_full_patch(full_patch) else {
        return Ok(None);
    };
    compute_scratch_diff(path, before.as_bytes(), after.as_bytes(), opts).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_like_json_detects_extension_and_braces() {
        assert!(looks_like_json(Some(Path::new("config.json")), "invalid"));
        assert!(looks_like_json(Some(Path::new("data.JSON")), ""));
        assert!(looks_like_json(None, "  {\"a\": 1}  "));
        assert!(looks_like_json(None, "[1, 2, 3]"));
        assert!(!looks_like_json(Some(Path::new("main.rs")), "fn main() {}"));
        assert!(!looks_like_json(None, "plain text"));
    }

    #[test]
    fn format_json_sorts_nested_keys_and_preserves_array_order() {
        let input = r#"{"z":1,"a":{"d":4,"b":2},"arr":[3,1,2]}"#;
        let out = format_json_text(input, true).expect("valid json");
        let expected = "{\n  \"a\": {\n    \"b\": 2,\n    \"d\": 4\n  },\n  \"arr\": [\n    3,\n    1,\n    2\n  ],\n  \"z\": 1\n}\n";
        assert_eq!(out, expected);
    }

    #[test]
    fn format_json_reports_line_and_column_on_invalid_input() {
        let invalid = "{\n  \"a\": 1,\n  \"b\": \n}";
        let err = format_json_text(invalid, false).expect_err("should fail");
        assert!(err.line >= 3);
        assert!(err.column >= 1);
        assert!(!err.message.is_empty());
    }

    #[test]
    fn normalize_whitespace_strips_crlf_and_trailing_spaces() {
        let input = "alpha   \r\nbeta\t \rgamma  \n";
        assert_eq!(normalize_whitespace(input), "alpha\nbeta\ngamma\n");
    }

    #[test]
    fn compute_scratch_diff_eliminates_key_order_noise_when_sorted() {
        let left = br#"{"b":2,"a":1}"#;
        let right = br#"{"a": 1, "b": 2}"#;
        let opts = CompareTransformOptions {
            format_json: true,
            sort_json_keys: true,
            ignore_whitespace: false,
        };
        let res = compute_scratch_diff(Path::new("compare.json"), left, right, opts)
            .expect("diff ok");
        assert!(res.left_formatted);
        assert!(res.right_formatted);
        assert!(res.left_json_error.is_none());
        assert!(res.right_json_error.is_none());
        assert_eq!(res.file_diff.added, 0);
        assert_eq!(res.file_diff.removed, 0);
    }

    #[test]
    fn compute_scratch_diff_allows_raw_diff_on_invalid_json() {
        let left = b"{\"a\": 1,}";
        let right = b"{\"a\": 2}";
        let opts = CompareTransformOptions {
            format_json: true,
            sort_json_keys: false,
            ignore_whitespace: false,
        };
        let res = compute_scratch_diff(Path::new("broken.json"), left, right, opts)
            .expect("diff ok");
        assert!(res.left_json_error.is_some());
        assert!(res.right_json_error.is_none());
        assert!(!res.left_formatted);
        assert!(res.right_formatted);
        assert!(res.file_diff.added > 0 || res.file_diff.removed > 0);
    }

    #[test]
    fn extract_before_after_from_full_patch_round_trips_and_formats() {
        let before = br#"{"b":1,"a":2}"#;
        let after = br#"{"a":2,"b":3}"#;
        let raw_diff = diff_contents(Path::new("settings.json"), before, after).expect("raw diff");
        let full_patch = raw_diff.full_patch.as_str();

        let (extracted_before, extracted_after) =
            extract_before_after_from_full_patch(full_patch).expect("extracted");
        assert_eq!(extracted_before, r#"{"b":1,"a":2}"#);
        assert_eq!(extracted_after, r#"{"a":2,"b":3}"#);

        let transformed = transform_full_patch(
            Path::new("settings.json"),
            full_patch,
            CompareTransformOptions {
                format_json: true,
                sort_json_keys: true,
                ignore_whitespace: false,
            },
        )
        .expect("transform ok")
        .expect("some result");
        assert_eq!(transformed.file_diff.added, 1);
        assert_eq!(transformed.file_diff.removed, 1);
        assert!(transformed.file_diff.patch.contains("\"b\": 3"));
    }
}
