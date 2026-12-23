mod keywords;
use keywords::*;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use anyhow::Result;
use gpui_kit::component::highlighter::{Diagnostic, DiagnosticSeverity};
use gpui_kit::component::input::{
    CompletionMenuOptions, CompletionProvider, EditorState, HoverProvider, Position, Rope,
    highlight_contains,
};
use gpui_kit::{App, Task, Window, px};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    CompletionTriggerKind, Hover, HoverContents, MarkupContent, MarkupKind, Range, TextEdit,
};

/// Debounce interval for re-running diagnostics while typing in the conflict editor.
pub const CONFLICT_DIAGNOSTICS_DEBOUNCE: std::time::Duration =
    std::time::Duration::from_millis(140);
/// Upper bound for full syntax/lint diagnostic scans so very large files remain instant.
const MAX_DIAGNOSTIC_BYTES: usize = 512 * 1024;
/// Upper bound for identifier extraction during completion/hover so huge files stay responsive.
const MAX_COMPLETION_SCAN_BYTES: usize = 256 * 1024;
/// Maximum number of completion suggestions returned per invocation.
const MAX_COMPLETION_ITEMS: usize = 50;
/// Maximum number of TODO/FIXME annotations emitted per document.
const MAX_ANNOTATION_DIAGNOSTICS: usize = 40;

/// Attaches smart completion and hover providers to an `EditorState`.
pub fn configure_editor_intelligence(editor: &mut EditorState, language: Rc<RefCell<String>>) {
    let lsp = editor.lsp_mut();
    lsp.completion_provider = Some(Rc::new(EditorCompletionProvider {
        language: language.clone(),
    }));
    lsp.hover_provider = Some(Rc::new(EditorHoverProvider { language }));
    lsp.set_completion_highlighter(Rc::new(highlight_contains));
    lsp.completion_menu = CompletionMenuOptions {
        max_width: px(360.),
    };
}

/// Recomputes and applies editor diagnostics (conflict markers, syntax errors, and lint annotations).
pub fn sync_editor_diagnostics(editor: &mut EditorState, language: &str, is_conflict_editor: bool) {
    let text_str = editor.value().to_string();
    let diagnostics = analyze_editor_diagnostics(&text_str, language, is_conflict_editor);
    let rope = Rope::from_str(&text_str);
    if let Some(set) = editor.diagnostics_mut() {
        set.reset(&rope);
        if !diagnostics.is_empty() {
            set.extend(diagnostics);
        }
    }
}

/// Analyzes editor text for unresolved Git conflict markers, JSON syntax errors,
/// unbalanced brackets/delimiters, and TODO/FIXME annotations.
pub fn analyze_editor_diagnostics(
    text: &str,
    language: &str,
    is_conflict_editor: bool,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let scan_slice = if text.len() > MAX_DIAGNOSTIC_BYTES {
        truncate_utf8_boundary(text, MAX_DIAGNOSTIC_BYTES)
    } else {
        text
    };

    collect_conflict_marker_diagnostics(scan_slice, is_conflict_editor, &mut diagnostics);

    if text.len() <= MAX_DIAGNOSTIC_BYTES {
        let lang = language.to_ascii_lowercase();
        if lang == "json" {
            collect_json_diagnostics(text, &mut diagnostics);
        } else if supports_bracket_diagnostics(&lang) {
            collect_bracket_diagnostics(text, &lang, &mut diagnostics);
        }
        collect_annotation_diagnostics(text, &mut diagnostics);
    }

    diagnostics
}

fn truncate_utf8_boundary(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn supports_bracket_diagnostics(lang: &str) -> bool {
    !matches!(
        lang,
        "" | "plain" | "text" | "markdown" | "md" | "diff" | "html" | "xml" | "yaml" | "yml"
    )
}

fn uses_hash_comments(lang: &str) -> bool {
    matches!(
        lang,
        "python" | "py" | "toml" | "bash" | "sh" | "zsh" | "shell" | "ruby" | "rb" | "perl"
    )
}

fn uses_slash_comments(lang: &str) -> bool {
    matches!(
        lang,
        "rust"
            | "rs"
            | "javascript"
            | "js"
            | "jsx"
            | "typescript"
            | "ts"
            | "tsx"
            | "vue"
            | "go"
            | "golang"
            | "c"
            | "cpp"
            | "cc"
            | "h"
            | "hpp"
            | "java"
            | "kotlin"
            | "kt"
            | "swift"
            | "csharp"
            | "cs"
            | "css"
            | "scss"
            | "less"
    )
}

fn utf16_len(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}

fn collect_conflict_marker_diagnostics(
    text: &str,
    is_conflict_editor: bool,
    out: &mut Vec<Diagnostic>,
) {
    for (line_idx, raw_line) in text.split('\n').enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let marker = if line.starts_with("<<<<<<<") {
            Some(
                "Unresolved Git conflict start marker (`<<<<<<<`). Choose a side or remove the marker.",
            )
        } else if line.starts_with("|||||||") {
            Some("Unresolved Git diff3 base marker (`|||||||`). Remove before saving.")
        } else if line == "=======" || line.starts_with("======= ") {
            Some(
                "Unresolved Git conflict separator (`=======`). Choose a side or remove the marker.",
            )
        } else if line.starts_with(">>>>>>>") {
            Some(
                "Unresolved Git conflict end marker (`>>>>>>>`). Choose a side or remove the marker.",
            )
        } else {
            None
        };

        if let Some(msg) = marker {
            let end_col = utf16_len(line).max(1);
            let start = Position::new(line_idx as u32, 0);
            let end = Position::new(line_idx as u32, end_col);
            let severity = if is_conflict_editor {
                DiagnosticSeverity::Error
            } else {
                DiagnosticSeverity::Warning
            };
            out.push(
                Diagnostic::new(start..end, msg)
                    .with_severity(severity)
                    .with_source("git-conflict")
                    .with_code("conflict-marker"),
            );
        }
    }
}

fn collect_json_diagnostics(text: &str, out: &mut Vec<Diagnostic>) {
    if text.trim().is_empty() {
        return;
    }
    if let Err(err) = serde_json::from_str::<serde_json::Value>(text) {
        let line_idx = err.line().saturating_sub(1);
        let col_idx = err.column().saturating_sub(1);
        let line_str = text
            .split('\n')
            .nth(line_idx)
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .unwrap_or("");
        let line_utf16 = utf16_len(line_str);
        let start_col = (col_idx as u32).min(line_utf16);
        let end_col = if start_col < line_utf16 {
            start_col + 1
        } else {
            start_col.max(1)
        };
        let start = Position::new(line_idx as u32, start_col);
        let end = Position::new(line_idx as u32, end_col);
        out.push(
            Diagnostic::new(start..end, format!("JSON syntax error: {err}"))
                .with_severity(DiagnosticSeverity::Error)
                .with_source("json")
                .with_code("json-syntax"),
        );
    }
}

fn collect_bracket_diagnostics(text: &str, lang: &str, out: &mut Vec<Diagnostic>) {
    let slash_comments = uses_slash_comments(lang);
    let hash_comments = uses_hash_comments(lang);
    let sql_comments = lang == "sql";
    let is_rust = matches!(lang, "rust" | "rs");

    let mut stack: Vec<(char, Position)> = Vec::new();
    let mut in_block_comment = false;
    let mut in_backtick = false;

    for (line_idx, raw_line) in text.split('\n').enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0usize;
        let mut utf16_col = 0u32;

        // Single-line strings reset at newline unless multiline backtick.
        let mut in_double_quote = false;
        let mut in_single_quote = false;

        while i < chars.len() {
            let ch = chars[i];
            let next = chars.get(i + 1).copied();
            let ch_utf16 = ch.len_utf16() as u32;

            if in_block_comment {
                if ch == '*' && next == Some('/') {
                    in_block_comment = false;
                    utf16_col += 2;
                    i += 2;
                    continue;
                }
                utf16_col += ch_utf16;
                i += 1;
                continue;
            }

            if in_double_quote {
                if ch == '\\'
                    && let Some(next_ch) = next
                {
                    utf16_col += ch_utf16 + next_ch.len_utf16() as u32;
                    i += 2;
                    continue;
                }
                if ch == '"' {
                    in_double_quote = false;
                }
                utf16_col += ch_utf16;
                i += 1;
                continue;
            }

            if in_single_quote {
                if ch == '\\'
                    && let Some(next_ch) = next
                {
                    utf16_col += ch_utf16 + next_ch.len_utf16() as u32;
                    i += 2;
                    continue;
                }
                if ch == '\'' {
                    in_single_quote = false;
                }
                utf16_col += ch_utf16;
                i += 1;
                continue;
            }

            if in_backtick {
                if ch == '\\'
                    && let Some(next_ch) = next
                {
                    utf16_col += ch_utf16 + next_ch.len_utf16() as u32;
                    i += 2;
                    continue;
                }
                if ch == '`' {
                    in_backtick = false;
                }
                utf16_col += ch_utf16;
                i += 1;
                continue;
            }

            // Comment starts
            if slash_comments && ch == '/' && next == Some('/') {
                break;
            }
            if slash_comments && ch == '/' && next == Some('*') {
                in_block_comment = true;
                utf16_col += 2;
                i += 2;
                continue;
            }
            if hash_comments && ch == '#' {
                break;
            }
            if sql_comments && ch == '-' && next == Some('-') {
                break;
            }

            // String starts
            if ch == '"' {
                in_double_quote = true;
                utf16_col += ch_utf16;
                i += 1;
                continue;
            }
            if ch == '`' && !is_rust {
                in_backtick = true;
                utf16_col += ch_utf16;
                i += 1;
                continue;
            }
            if ch == '\'' {
                if is_rust {
                    // Distinguish Rust char literals ('a', '\n') from lifetimes ('a, 'static).
                    if next == Some('\\') {
                        if let Some(close_rel) = chars[i + 2..].iter().position(|&c| c == '\'')
                            && close_rel <= 8
                        {
                            for &c in &chars[i..=i + 2 + close_rel] {
                                utf16_col += c.len_utf16() as u32;
                            }
                            i = i + 3 + close_rel;
                            continue;
                        }
                    } else if chars.get(i + 2) == Some(&'\'') {
                        utf16_col += 1 + next.map_or(0, |c| c.len_utf16() as u32) + 1;
                        i += 3;
                        continue;
                    }
                    // Otherwise treat as a Rust lifetime and move on.
                    utf16_col += ch_utf16;
                    i += 1;
                    continue;
                } else {
                    in_single_quote = true;
                    utf16_col += ch_utf16;
                    i += 1;
                    continue;
                }
            }

            let pos = Position::new(line_idx as u32, utf16_col);
            match ch {
                '(' | '[' | '{' => stack.push((ch, pos)),
                ')' | ']' | '}' => {
                    let expected_open = match ch {
                        ')' => '(',
                        ']' => '[',
                        '}' => '{',
                        _ => unreachable!(),
                    };
                    if let Some(&(open_ch, _)) = stack.last() {
                        if open_ch == expected_open {
                            stack.pop();
                        } else {
                            let expected_close = matching_close(open_ch);
                            out.push(
                                Diagnostic::new(
                                    pos..Position::new(line_idx as u32, utf16_col + 1),
                                    format!(
                                        "Mismatched closing delimiter `{ch}` (expected `{expected_close}`)."
                                    ),
                                )
                                .with_severity(DiagnosticSeverity::Error)
                                .with_source("syntax")
                                .with_code("mismatched-delimiter"),
                            );
                        }
                    } else {
                        out.push(
                            Diagnostic::new(
                                pos..Position::new(line_idx as u32, utf16_col + 1),
                                format!("Unmatched closing delimiter `{ch}`."),
                            )
                            .with_severity(DiagnosticSeverity::Error)
                            .with_source("syntax")
                            .with_code("unmatched-delimiter"),
                        );
                    }
                }
                _ => {}
            }

            utf16_col += ch_utf16;
            i += 1;
        }
    }

    // Report unclosed opening brackets (cap at 10 to stay readable).
    for (open_ch, pos) in stack.into_iter().take(10) {
        let expected_close = matching_close(open_ch);
        out.push(
            Diagnostic::new(
                pos..Position::new(pos.line, pos.character + 1),
                format!("Unclosed delimiter `{open_ch}` (missing `{expected_close}`)."),
            )
            .with_severity(DiagnosticSeverity::Error)
            .with_source("syntax")
            .with_code("unclosed-delimiter"),
        );
    }
}

fn matching_close(open: char) -> char {
    match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        other => other,
    }
}

fn collect_annotation_diagnostics(text: &str, out: &mut Vec<Diagnostic>) {
    let mut count = 0usize;
    for (line_idx, raw_line) in text.split('\n').enumerate() {
        if count >= MAX_ANNOTATION_DIAGNOSTICS {
            break;
        }
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        for (tag, severity) in [
            ("FIXME", DiagnosticSeverity::Warning),
            ("XXX", DiagnosticSeverity::Warning),
            ("TODO", DiagnosticSeverity::Info),
        ] {
            if let Some(byte_pos) = find_whole_word_ascii(line, tag) {
                let start_col = utf16_len(&line[..byte_pos]);
                let end_col = utf16_len(line);
                let detail = line[byte_pos..].trim();
                out.push(
                    Diagnostic::new(
                        Position::new(line_idx as u32, start_col)
                            ..Position::new(
                                line_idx as u32,
                                end_col.max(start_col + tag.len() as u32),
                            ),
                        detail.to_owned(),
                    )
                    .with_severity(severity)
                    .with_source("lint")
                    .with_code(tag.to_ascii_lowercase()),
                );
                count += 1;
                break;
            }
        }
    }
}

fn find_whole_word_ascii(line: &str, word: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut search_from = 0usize;
    while let Some(rel) = line[search_from..].find(word) {
        let start = search_from + rel;
        let end = start + word.len();
        let before_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
        let after_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if before_ok && after_ok {
            return Some(start);
        }
        search_from = start + 1;
    }
    None
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn byte_offset_to_position(text: &str, byte_offset: usize) -> Position {
    let clamped = byte_offset.min(text.len());
    let mut boundary = clamped;
    while boundary > 0 && !text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    let prefix = &text[..boundary];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() as u32;
    let line_start = prefix.rfind('\n').map_or(0, |idx| idx + 1);
    let col = utf16_len(&prefix[line_start..]);
    Position::new(line, col)
}

fn extract_prefix_at(text: &str, byte_offset: usize) -> (usize, &str) {
    let mut end = byte_offset.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let bytes = text.as_bytes();
    let mut start = end;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    (start, &text[start..end])
}

fn extract_word_at(text: &str, byte_offset: usize) -> Option<(usize, usize, &str)> {
    if text.is_empty() {
        return None;
    }
    let mut pos = byte_offset.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    let bytes = text.as_bytes();
    if pos == bytes.len() || !is_ident_byte(bytes[pos]) {
        if pos > 0 && is_ident_byte(bytes[pos - 1]) {
            pos -= 1;
        } else {
            return None;
        }
    }
    let mut start = pos;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = pos + 1;
    while end < bytes.len() && is_ident_byte(bytes[end]) {
        end += 1;
    }
    Some((start, end, &text[start..end]))
}

pub fn compute_completions(
    text: &str,
    byte_offset: usize,
    language: &str,
    trigger_kind: CompletionTriggerKind,
) -> Vec<CompletionItem> {
    let (prefix_start, prefix) = extract_prefix_at(text, byte_offset);
    if prefix.is_empty() && trigger_kind != CompletionTriggerKind::INVOKED {
        return Vec::new();
    }

    let replace_range = Range {
        start: byte_offset_to_position(text, prefix_start),
        end: byte_offset_to_position(text, byte_offset),
    };
    let prefix_lower = prefix.to_ascii_lowercase();

    let mut seen = HashSet::<String>::new();
    let mut scored: Vec<(u8, String, CompletionItem)> = Vec::new();

    // 1. Language keywords & built-ins
    for hint in language_keywords(language) {
        if !matches_completion(hint.keyword, &prefix_lower) {
            continue;
        }
        if !seen.insert(hint.keyword.to_owned()) {
            continue;
        }
        let rank = completion_rank(hint.keyword, &prefix_lower, true);
        scored.push((
            rank,
            hint.keyword.to_owned(),
            CompletionItem {
                label: hint.keyword.to_owned(),
                kind: Some(hint.kind),
                detail: Some(hint.detail.to_owned()),
                documentation: Some(lsp_types::Documentation::String(
                    hint.description.to_owned(),
                )),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                    range: replace_range,
                    new_text: hint.keyword.to_owned(),
                })),
                ..Default::default()
            },
        ));
    }

    // 2. Document identifiers (excluding the exact prefix span being typed)
    let scan = truncate_utf8_boundary(text, MAX_COMPLETION_SCAN_BYTES);
    let mut ident_counts: HashMap<&str, usize> = HashMap::new();
    let bytes = scan.as_bytes();
    let mut idx = 0usize;
    while idx < bytes.len() {
        if bytes[idx].is_ascii_alphabetic() || bytes[idx] == b'_' {
            let start = idx;
            idx += 1;
            while idx < bytes.len() && is_ident_byte(bytes[idx]) {
                idx += 1;
            }
            // Skip the token currently being typed at the cursor.
            if start == prefix_start && idx == byte_offset {
                continue;
            }
            let ident = &scan[start..idx];
            if ident.len() >= 2 && ident.len() <= 80 {
                *ident_counts.entry(ident).or_insert(0) += 1;
            }
        } else {
            idx += 1;
        }
    }

    for (ident, count) in ident_counts {
        if ident == prefix || !matches_completion(ident, &prefix_lower) {
            continue;
        }
        if !seen.insert(ident.to_owned()) {
            continue;
        }
        let rank = completion_rank(ident, &prefix_lower, false);
        let detail = if count > 1 {
            format!("Document symbol ({count}×)")
        } else {
            "Document symbol".to_owned()
        };
        scored.push((
            rank,
            ident.to_owned(),
            CompletionItem {
                label: ident.to_owned(),
                kind: Some(CompletionItemKind::VARIABLE),
                detail: Some(detail),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                    range: replace_range,
                    new_text: ident.to_owned(),
                })),
                ..Default::default()
            },
        ));
    }

    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(MAX_COMPLETION_ITEMS)
        .map(|(_, _, item)| item)
        .collect()
}

fn matches_completion(candidate: &str, prefix_lower: &str) -> bool {
    if prefix_lower.is_empty() {
        return true;
    }
    candidate.to_ascii_lowercase().contains(prefix_lower)
}

fn completion_rank(candidate: &str, prefix_lower: &str, is_keyword: bool) -> u8 {
    if prefix_lower.is_empty() {
        return if is_keyword { 1 } else { 2 };
    }
    let cand_lower = candidate.to_ascii_lowercase();
    if cand_lower.starts_with(prefix_lower) {
        if is_keyword { 0 } else { 1 }
    } else if is_keyword {
        2
    } else {
        3
    }
}

fn is_conflict_marker_line(line: &str) -> bool {
    line.starts_with("<<<<<<<")
        || line.starts_with("|||||||")
        || line == "======="
        || line.starts_with("======= ")
        || line.starts_with(">>>>>>>")
}

fn count_whole_word_in_line(raw_line: &str, word: &str) -> usize {
    let bytes = raw_line.as_bytes();
    let mut count = 0usize;
    let mut search_from = 0usize;
    while let Some(rel) = raw_line[search_from..].find(word) {
        let s = search_from + rel;
        let e = s + word.len();
        let before_ok = s == 0 || !is_ident_byte(bytes[s - 1]);
        let after_ok = e == bytes.len() || !is_ident_byte(bytes[e]);
        if before_ok && after_ok {
            count += 1;
        }
        search_from = s + 1;
    }
    count
}

fn format_keyword_hover_markdown(hint: &KeywordHint) -> String {
    format!(
        "**`{}`** — *{}*\n\n{}",
        hint.keyword, hint.detail, hint.description
    )
}

fn format_symbol_hover_markdown(
    word: &str,
    language: &str,
    occurrences: usize,
    first_line: usize,
) -> String {
    let lang_label = if language.is_empty() || language == "plain" {
        "Document symbol".to_owned()
    } else {
        format!("{language} symbol")
    };
    format!(
        "**`{word}`** — *{lang_label}*\n\n{occurrences} occurrence{} in file (first seen on line {first_line}).",
        if occurrences == 1 { "" } else { "s" }
    )
}

const CONFLICT_MARKER_HOVER_MD: &str = "**Git Conflict Marker**\n\nResolve this conflict hunk by choosing Current, Incoming, or Both, or edit the result directly and remove the marker line.";

/// Computes Markdown hover tooltip content for a single line inside a diff
/// without allocating a joined copy of the entire file.
pub fn compute_diff_line_hover(
    side_lines: &[(usize, &str)],
    target_line: usize,
    byte_offset: usize,
    language: &str,
) -> Option<String> {
    let current_line = side_lines
        .iter()
        .find_map(|(no, text)| (*no == target_line).then_some(*text))?;
    let trimmed = current_line.strip_suffix('\r').unwrap_or(current_line);
    if is_conflict_marker_line(trimmed) {
        return Some(CONFLICT_MARKER_HOVER_MD.to_owned());
    }
    let (_, _, word) = extract_word_at(current_line, byte_offset)?;
    if let Some(hint) = language_keywords(language)
        .iter()
        .find(|hint| hint.keyword == word)
    {
        return Some(format_keyword_hover_markdown(hint));
    }
    let mut scanned = 0usize;
    let mut occurrences = 0usize;
    let mut first_line: Option<usize> = None;
    for (line_no, raw_line) in side_lines {
        if scanned >= MAX_COMPLETION_SCAN_BYTES {
            break;
        }
        scanned = scanned.saturating_add(raw_line.len() + 1);
        let hits = count_whole_word_in_line(raw_line, word);
        if hits > 0 {
            occurrences += hits;
            if first_line.is_none() {
                first_line = Some(*line_no);
            }
        }
    }
    (occurrences > 0)
        .then(|| format_symbol_hover_markdown(word, language, occurrences, first_line.unwrap_or(1)))
}

pub fn compute_hover(text: &str, byte_offset: usize, language: &str) -> Option<Hover> {
    let clamped = byte_offset.min(text.len());
    let mut boundary = clamped;
    while boundary > 0 && !text.is_char_boundary(boundary) {
        boundary -= 1;
    }

    // Check if hovering over a Git conflict marker line first.
    let line_start = text[..boundary].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[boundary..]
        .find('\n')
        .map_or(text.len(), |rel| boundary + rel);
    let current_line = text[line_start..line_end]
        .strip_suffix('\r')
        .unwrap_or(&text[line_start..line_end]);
    if is_conflict_marker_line(current_line) {
        return Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: CONFLICT_MARKER_HOVER_MD.to_owned(),
            }),
            range: Some(Range {
                start: byte_offset_to_position(text, line_start),
                end: byte_offset_to_position(text, line_end),
            }),
        });
    }

    let (word_start, word_end, word) = extract_word_at(text, byte_offset)?;
    let word_range = Range {
        start: byte_offset_to_position(text, word_start),
        end: byte_offset_to_position(text, word_end),
    };

    if let Some(hint) = language_keywords(language)
        .iter()
        .find(|hint| hint.keyword == word)
    {
        return Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: format_keyword_hover_markdown(hint),
            }),
            range: Some(word_range),
        });
    }

    // Document symbol occurrence summary.
    let scan = truncate_utf8_boundary(text, MAX_COMPLETION_SCAN_BYTES);
    let mut occurrences = 0usize;
    let mut first_line: Option<usize> = None;
    for (line_idx, raw_line) in scan.split('\n').enumerate() {
        let hits = count_whole_word_in_line(raw_line, word);
        if hits > 0 {
            occurrences += hits;
            if first_line.is_none() {
                first_line = Some(line_idx + 1);
            }
        }
    }

    if occurrences > 0 {
        return Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: format_symbol_hover_markdown(
                    word,
                    language,
                    occurrences,
                    first_line.unwrap_or(1),
                ),
            }),
            range: Some(word_range),
        });
    }

    None
}

struct EditorCompletionProvider {
    language: Rc<RefCell<String>>,
}

impl CompletionProvider for EditorCompletionProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let content = text.to_string();
        let language = self.language.borrow().clone();
        let items = compute_completions(&content, offset, &language, trigger.trigger_kind);
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _offset: usize, new_text: &str, _cx: &mut App) -> bool {
        new_text
            .chars()
            .last()
            .is_some_and(|ch| is_ident_char(ch) || matches!(ch, '.' | ':' | '/'))
    }
}

struct EditorHoverProvider {
    language: Rc<RefCell<String>>,
}

impl HoverProvider for EditorHoverProvider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        let content = text.to_string();
        let language = self.language.borrow().clone();
        let hover = compute_hover(&content, offset, &language);
        Task::ready(Ok(hover))
    }
}
