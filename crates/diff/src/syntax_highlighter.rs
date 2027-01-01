//! Unified pure-Rust syntax highlighter backed by `syntect` + `two-face`.
//!
//! Uses the exact same syntax collection (`two_face::syntax::extra_newlines`)
//! and TextMate-scope -> `HighlightTheme` semantic mapping as `gpui-component`'s
//! `syntect` backend, so Diff, Conflict, Blame, Copy-as-Image, Editor, and
//! Markdown render with identical syntax highlighting on both Desktop and WASM.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use gpui_kit::HighlightStyle;
use gpui_kit::component::highlighter::HighlightTheme;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

use crate::highlight::{MAX_SYNTAX_HIGHLIGHT_LINE_BYTES, exceeds_syntax_highlight_limits};

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// Eagerly deserializes the bundled `two-face` syntax set. Intended to be
/// called on a background thread at app startup so the first diff render never
/// stalls on `LazyLock` initialization.
pub fn warm_up_syntax_set() {
    let _ = &*SYNTAXES;
}

type ScopeNames = HashMap<Scope, Option<&'static str>>;

/// Pre-parsed syntax highlight spans for a document, independent of theme so
/// theme switches resolve against the new `HighlightTheme` without re-parsing.
pub struct SyntaxHighlighter {
    spans: Vec<(Range<usize>, &'static str)>,
}

impl SyntaxHighlighter {
    /// Parses `text` using the `syntect` + `two-face` syntax for `language`.
    pub fn new(language: &str, text: &str) -> Self {
        let Some(syntax) = find_syntax(language) else {
            return Self { spans: Vec::new() };
        };
        Self {
            spans: parse_spans(syntax, text),
        }
    }

    /// Resolves non-empty highlight styles overlapping `range` against `theme`.
    pub fn styles(
        &self,
        range: &Range<usize>,
        theme: &HighlightTheme,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        if range.is_empty() || self.spans.is_empty() {
            return Vec::new();
        }
        let first = self
            .spans
            .partition_point(|(span, _)| span.end <= range.start);
        let mut out = Vec::new();
        for (span, name) in &self.spans[first..] {
            if span.start >= range.end {
                break;
            }
            let start = span.start.max(range.start);
            let end = span.end.min(range.end);
            if start < end
                && let Some(style) = theme.style(name)
            {
                out.push((start..end, style));
            }
        }
        out
    }
}

/// One-shot syntax highlighting for `text` in `language` against `theme`,
/// honoring GitHunk's byte/line-length circuit-breaker limits.
pub fn highlight_source(
    language: &str,
    text: &str,
    theme: &HighlightTheme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if text.is_empty() || exceeds_syntax_highlight_limits(text) {
        return Vec::new();
    }
    let hl = SyntaxHighlighter::new(language, text);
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

pub(crate) fn find_syntax(language: &str) -> Option<&'static SyntaxReference> {
    let lower = language.trim().to_ascii_lowercase();
    if lower.is_empty() || matches!(lower.as_str(), "text" | "plain" | "plaintext" | "unknown") {
        return None;
    }
    let alias = match lower.as_str() {
        "csharp" => "cs",
        "make" => "Makefile",
        "markdown_inline" => "md",
        "embedded_template" | "ejs" => "erb",
        "jsx" => "tsx",
        "vue" => "vue",
        "scss" | "sass" => "scss",
        other => other,
    };
    let syntaxes = &*SYNTAXES;
    [language, lower.as_str(), alias]
        .into_iter()
        .find_map(|token| syntaxes.find_syntax_by_token(token))
        .filter(|syntax| syntax.name != "Plain Text")
}

fn parse_spans(syntax: &SyntaxReference, text: &str) -> Vec<(Range<usize>, &'static str)> {
    let mut parser = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    let mut names = ScopeNames::new();
    let mut spans: Vec<(Range<usize>, &'static str)> = Vec::new();
    let mut offset = 0usize;

    for line in LinesWithEndings::from(text) {
        if line.len() <= MAX_SYNTAX_HIGHLIGHT_LINE_BYTES
            && let Ok(operations) = parser.parse_line(line, &SYNTAXES)
        {
            let mut cursor = 0usize;
            for (index, op) in operations {
                push_span(
                    &mut spans,
                    offset + cursor..offset + index,
                    &scopes,
                    &mut names,
                );
                let _ = scopes.apply(&op);
                cursor = index;
            }
            push_span(
                &mut spans,
                offset + cursor..offset + line.len(),
                &scopes,
                &mut names,
            );
        }
        offset += line.len();
    }
    spans
}

fn push_span(
    spans: &mut Vec<(Range<usize>, &'static str)>,
    range: Range<usize>,
    scopes: &ScopeStack,
    names: &mut ScopeNames,
) {
    if range.is_empty() {
        return;
    }
    let name = scopes
        .scopes
        .iter()
        .rev()
        .find_map(|scope| *names.entry(*scope).or_insert_with(|| semantic_name(*scope)));
    let Some(name) = name else {
        return;
    };
    match spans.last_mut() {
        Some((last, last_name)) if last.end == range.start && *last_name == name => {
            last.end = range.end;
        }
        _ => spans.push((range, name)),
    }
}

/// Maps a TextMate scope to `gpui-component`'s `HighlightTheme` semantic name.
fn semantic_name(scope: Scope) -> Option<&'static str> {
    let scope = scope.build_string();
    let is = |prefix: &str| {
        scope == prefix
            || scope
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('.'))
    };

    let name = if is("punctuation.definition.string")
        || is("punctuation.definition.comment")
        || is("invalid")
        || is("meta")
        || is("source")
        || is("text")
    {
        return None;
    } else if is("comment.block.documentation") || is("comment.line.documentation") {
        "comment.doc"
    } else if is("comment") {
        "comment"
    } else if is("constant.character.escape") {
        "string.escape"
    } else if is("string.regexp") {
        "string.regex"
    } else if is("string") {
        "string"
    } else if is("constant.numeric") {
        "number"
    } else if is("constant.language.boolean") {
        "boolean"
    } else if is("constant") || is("support.constant") || is("entity.name.constant") {
        "constant"
    } else if is("keyword.operator") {
        "operator"
    } else if is("meta.preprocessor") {
        "preproc"
    } else if is("keyword") || is("storage.modifier") {
        "keyword"
    } else if is("storage.type") {
        if [
            "class",
            "enum",
            "function",
            "impl",
            "interface",
            "module",
            "namespace",
            "struct",
            "trait",
            "type",
            "let",
            "var",
            "const",
        ]
        .iter()
        .any(|word| scope.contains(word))
        {
            "keyword"
        } else {
            "type"
        }
    } else if is("entity.name.function")
        || is("support.function")
        || is("variable.function")
        || is("meta.function-call")
    {
        "function"
    } else if is("entity.name.type")
        || is("entity.name.class")
        || is("entity.name.struct")
        || is("entity.name.enum")
        || is("entity.name.trait")
        || is("entity.name.interface")
        || is("entity.other.inherited-class")
        || is("support.type")
        || is("support.class")
    {
        "type"
    } else if is("entity.name.tag") {
        "tag"
    } else if is("entity.other.attribute-name") {
        "attribute"
    } else if is("entity.name.label") {
        "label"
    } else if is("entity.name.section") || is("markup.heading") {
        "title"
    } else if is("variable.language") {
        "variable.special"
    } else if is("variable.other.member")
        || is("variable.other.property")
        || is("support.variable.property")
        || is("meta.mapping.key")
    {
        "property"
    } else if is("variable") {
        "variable"
    } else if is("markup.bold") {
        "emphasis.strong"
    } else if is("markup.italic") {
        "emphasis"
    } else if is("markup.underline.link") {
        "link_uri"
    } else if is("markup.raw") {
        "text.literal"
    } else if is("markup.list") {
        "punctuation.list_marker"
    } else if is("punctuation.section") || is("punctuation.definition.block") {
        "punctuation.bracket"
    } else if is("punctuation.separator") || is("punctuation.terminator") {
        "punctuation.delimiter"
    } else if is("punctuation") {
        "punctuation"
    } else {
        return None;
    };
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_common_languages_including_vue_scss_tsx_and_rust() {
        for lang in [
            "rust",
            "typescript",
            "tsx",
            "javascript",
            "jsx",
            "vue",
            "scss",
            "css",
            "html",
            "json",
            "toml",
            "yaml",
            "markdown",
            "python",
            "go",
            "c",
            "cpp",
            "csharp",
            "java",
            "kotlin",
            "swift",
            "ruby",
            "bash",
            "sql",
            "diff",
            "dockerfile",
            "zig",
        ] {
            assert!(
                find_syntax(lang).is_some(),
                "expected syntect/two-face syntax for `{lang}`"
            );
        }
        assert!(find_syntax("text").is_none());
        assert!(find_syntax("plain").is_none());
        assert!(find_syntax("nonexistent-lang-xyz").is_none());
    }

    #[test]
    fn highlights_rust_vue_and_scss_against_highlight_theme() {
        let theme = HighlightTheme::default_light();

        let rust_src = "fn main() {\n    let count: usize = 42;\n}\n";
        let rust_spans = highlight_source("rust", rust_src, &theme);
        assert!(
            rust_spans.iter().any(|(_, s)| s.color.is_some()),
            "expected colored spans for Rust"
        );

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
        let vue_spans = highlight_source("vue", sfc, &theme);
        let script_start = sfc.find("interface Item").expect("script content");
        let script_end = sfc.find("</script>").expect("script close");
        let style_start = sfc.find("$primary:").expect("style content");
        let style_end = sfc.find("</style>").expect("style close");
        assert!(
            vue_spans
                .iter()
                .filter(|(r, s)| r.start >= script_start
                    && r.end <= script_end
                    && s.color.is_some())
                .count()
                >= 3,
            "expected TypeScript highlights inside Vue <script setup lang=\"ts\">"
        );
        assert!(
            vue_spans
                .iter()
                .filter(|(r, s)| r.start >= style_start && r.end <= style_end && s.color.is_some())
                .count()
                >= 2,
            "expected SCSS highlights inside Vue <style scoped lang=\"scss\">"
        );

        let scss_spans = highlight_source(
            "scss",
            "$primary: #fff;\n.box { color: $primary; }\n",
            &theme,
        );
        assert!(
            scss_spans.iter().any(|(_, s)| s.color.is_some()),
            "expected colored spans for SCSS"
        );
    }

    #[test]
    fn range_styles_clips_to_requested_window() {
        let theme = HighlightTheme::default_dark();
        let src = "let a = 1;\nlet b = \"hello\";\n";
        let hl = SyntaxHighlighter::new("rust", src);
        let line2_start = src.find("let b").unwrap();
        let line2_end = src.len() - 1;
        let spans = hl.styles(&(line2_start..line2_end), &theme);
        assert!(!spans.is_empty());
        for (r, _) in &spans {
            assert!(r.start >= line2_start && r.end <= line2_end && r.start < r.end);
        }
    }

    #[test]
    fn highlights_ts_import_keyword_distinct_from_identifier() {
        let theme = HighlightTheme::default_dark();
        let src = "import request from '@/utils/request';\n";
        let spans = highlight_source("typescript", src, &theme);

        let import_start = src.find("import").unwrap();
        let import_end = import_start + "import".len();
        let request_start = src.find("request").unwrap();
        let request_end = request_start + "request".len();

        let import_color = spans
            .iter()
            .find(|(r, _)| r.start <= import_start && r.end >= import_end)
            .and_then(|(_, s)| s.color);
        let request_color = spans
            .iter()
            .find(|(r, _)| r.start <= request_start && r.end >= request_end)
            .and_then(|(_, s)| s.color);

        let expected_keyword = theme.style("keyword").and_then(|s| s.color);
        assert_eq!(
            import_color, expected_keyword,
            "`import` must resolve to keyword color rather than missing preproc"
        );
        assert_ne!(
            import_color, request_color,
            "`import` and identifier `request` must not share the same color"
        );
    }
}
