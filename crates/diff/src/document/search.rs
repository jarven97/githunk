use std::ops::Range;

use githunk_util::CompiledLineQuery;
pub use githunk_util::search::{
    SearchOptions as DiffSearchOptions, has_word_boundaries, is_word_char,
};

use super::DiffDocumentFile;
use crate::types::{DiffLinePosition, DiffSide};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffSearchMatch {
    pub position: DiffLinePosition,
    pub span: Range<usize>,
}

/// Searches a single line using `options`, returning all non-overlapping UTF-8
/// byte spans (or an empty vector for empty queries or invalid regexes).
pub fn search_line(line: &str, query: &str, options: DiffSearchOptions) -> Vec<Range<usize>> {
    match CompiledLineQuery::compile(query, options) {
        Ok(Some(compiled)) => compiled.find_spans(line),
        _ => Vec::new(),
    }
}

pub fn search_lines<'a>(
    lines: impl IntoIterator<Item = (&'a DiffLinePosition, &'a str)>,
    query: &str,
    options: DiffSearchOptions,
) -> (Vec<DiffSearchMatch>, Option<String>) {
    let compiled = match CompiledLineQuery::compile(query, options) {
        Ok(Some(compiled)) => compiled,
        Ok(None) => return (Vec::new(), None),
        Err(err) => return (Vec::new(), Some(err)),
    };
    let mut results = Vec::new();
    for (pos, line_text) in lines {
        for span in compiled.find_spans(line_text) {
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
    let compiled = match CompiledLineQuery::compile(query, options) {
        Ok(Some(compiled)) => compiled,
        Ok(None) => return (Vec::new(), None),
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
                        for span in compiled.find_spans(line.text.as_ref()) {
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
                for span in compiled.find_spans(line_text) {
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
