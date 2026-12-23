use std::ops::Range;

use regex::{Regex, RegexBuilder};

use super::DiffDocumentFile;
use crate::types::{DiffLinePosition, DiffSide};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffSearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffSearchMatch {
    pub position: DiffLinePosition,
    pub span: Range<usize>,
}

pub fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

pub fn has_word_boundaries(text: &str, start: usize, end: usize) -> bool {
    let left_ok = text[..start]
        .chars()
        .next_back()
        .is_none_or(|ch| !is_word_char(ch));
    let right_ok = text[end..]
        .chars()
        .next()
        .is_none_or(|ch| !is_word_char(ch));
    left_ok && right_ok
}

fn compile_query_regex(query: &str, options: DiffSearchOptions) -> Result<Option<Regex>, String> {
    if !options.regex {
        return Ok(None);
    }
    let pattern = if options.whole_word {
        format!(r"\b(?:{query})\b")
    } else {
        query.to_owned()
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(!options.case_sensitive)
        .build()
        .map(Some)
        .map_err(|err| err.to_string())
}

pub fn search_line(
    line: &str,
    query: &str,
    options: DiffSearchOptions,
    compiled_regex: Option<&Regex>,
) -> Vec<Range<usize>> {
    if query.is_empty() || line.is_empty() {
        return Vec::new();
    }
    if let Some(re) = compiled_regex {
        return re
            .find_iter(line)
            .filter(|m| m.start() < m.end())
            .map(|m| m.start()..m.end())
            .collect();
    }

    let mut spans = Vec::new();
    if options.case_sensitive {
        let mut offset = 0;
        while let Some(pos) = line[offset..].find(query) {
            let start = offset + pos;
            let end = start + query.len();
            if !options.whole_word || has_word_boundaries(line, start, end) {
                spans.push(start..end);
            }
            offset = end;
        }
    } else if query.is_ascii() && line.is_ascii() {
        let query_lower = query.to_ascii_lowercase();
        let line_lower = line.to_ascii_lowercase();
        let mut offset = 0;
        while let Some(pos) = line_lower[offset..].find(&query_lower) {
            let start = offset + pos;
            let end = start + query_lower.len();
            if !options.whole_word || has_word_boundaries(line, start, end) {
                spans.push(start..end);
            }
            offset = end;
        }
    } else {
        let query_chars: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
        if query_chars.is_empty() {
            return spans;
        }
        let char_offsets: Vec<(usize, char)> = line.char_indices().collect();
        let lowered_chars: Vec<(usize, usize, char)> = char_offsets
            .iter()
            .enumerate()
            .flat_map(|(ix, &(byte_start, ch))| {
                let byte_end = char_offsets
                    .get(ix + 1)
                    .map_or(line.len(), |&(next, _)| next);
                ch.to_lowercase().map(move |lc| (byte_start, byte_end, lc))
            })
            .collect();
        let qlen = query_chars.len();
        let mut i = 0;
        while i + qlen <= lowered_chars.len() {
            if lowered_chars[i..i + qlen]
                .iter()
                .zip(&query_chars)
                .all(|(&(_, _, lc), &qc)| lc == qc)
            {
                let start = lowered_chars[i].0;
                let end = lowered_chars[i + qlen - 1].1;
                if line.is_char_boundary(start)
                    && line.is_char_boundary(end)
                    && (!options.whole_word || has_word_boundaries(line, start, end))
                {
                    spans.push(start..end);
                }
                i += qlen;
            } else {
                i += 1;
            }
        }
    }
    spans
}

pub fn search_lines<'a>(
    lines: impl IntoIterator<Item = (&'a DiffLinePosition, &'a str)>,
    query: &str,
    options: DiffSearchOptions,
) -> (Vec<DiffSearchMatch>, Option<String>) {
    if query.is_empty() {
        return (Vec::new(), None);
    }
    let compiled_regex = match compile_query_regex(query, options) {
        Ok(re) => re,
        Err(err) => return (Vec::new(), Some(err)),
    };
    let mut results = Vec::new();
    for (pos, line_text) in lines {
        for span in search_line(line_text, query, options, compiled_regex.as_ref()) {
            results.push(DiffSearchMatch {
                position: pos.clone(),
                span,
            });
        }
    }
    (results, None)
}

pub fn search_document(
    files: &[DiffDocumentFile],
    query: &str,
    options: DiffSearchOptions,
    side_filter: Option<DiffSide>,
) -> (Vec<DiffSearchMatch>, Option<String>) {
    if query.is_empty() {
        return (Vec::new(), None);
    }
    let compiled_regex = match compile_query_regex(query, options) {
        Ok(re) => re,
        Err(err) => return (Vec::new(), Some(err)),
    };
    let mut results = Vec::new();
    for file in files {
        if let Some(side) = side_filter {
            for hunk in &file.hunks {
                for line in &hunk.lines {
                    let (line_no, include) = match side {
                        DiffSide::Original => {
                            (line.old_line, line.kind != crate::types::LineKind::Added)
                        }
                        DiffSide::Modified => {
                            (line.new_line, line.kind != crate::types::LineKind::Removed)
                        }
                    };
                    if include && let Some(no) = line_no {
                        let pos = DiffLinePosition::new(file.path.as_str(), side, no);
                        for span in
                            search_line(line.text.as_ref(), query, options, compiled_regex.as_ref())
                        {
                            results.push(DiffSearchMatch {
                                position: pos.clone(),
                                span,
                            });
                        }
                    }
                }
            }
        } else {
            for (pos, line_text) in file.source_lines() {
                for span in search_line(line_text, query, options, compiled_regex.as_ref()) {
                    results.push(DiffSearchMatch {
                        position: pos.clone(),
                        span,
                    });
                }
            }
        }
    }
    (results, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_PATCH: &str = "\
diff --git a/src/lib.rs b/src/lib.rs
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,4 +1,4 @@
 fn foo() { let foo_bar = 1; }
-let Foo = old_value;
+let Foo = new_value;
 // 中文测试 foo 与 FOO
 return foo;
";

    #[test]
    fn search_document_supports_case_word_unicode_and_regex() {
        let files = DiffDocumentFile::parse(SAMPLE_PATCH).unwrap();

        let (ci, err) = search_document(
            &files,
            "foo",
            DiffSearchOptions {
                case_sensitive: false,
                whole_word: false,
                regex: false,
            },
            Some(DiffSide::Modified),
        );
        assert!(err.is_none());
        assert_eq!(ci.len(), 6);

        let (ww, err) = search_document(
            &files,
            "foo",
            DiffSearchOptions {
                case_sensitive: true,
                whole_word: true,
                regex: false,
            },
            Some(DiffSide::Modified),
        );
        assert!(err.is_none());
        assert_eq!(ww.len(), 3);

        let (re, err) = search_document(
            &files,
            "new_\\w+",
            DiffSearchOptions {
                case_sensitive: true,
                whole_word: false,
                regex: true,
            },
            Some(DiffSide::Modified),
        );
        assert!(err.is_none());
        assert_eq!(re.len(), 1);
        assert_eq!(re[0].position.line(), 2);

        let (bad, err) = search_document(
            &files,
            "[unclosed",
            DiffSearchOptions {
                regex: true,
                ..Default::default()
            },
            None,
        );
        assert!(bad.is_empty());
        assert!(err.is_some());
    }
}
