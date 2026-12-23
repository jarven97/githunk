//! Non-whitespace-splitting single-line search matcher shared by Diff search
//! and file tree exact filtering.

use std::ops::Range;

use super::{SearchOptions, build_lowered_char_map, has_word_boundaries};

pub enum CompiledLineQuery {
    Regex(regex::Regex),
    CaseSensitive {
        query: String,
        whole_word: bool,
    },
    AsciiCaseInsensitive {
        query_lower: String,
        whole_word: bool,
    },
    UnicodeCaseInsensitive {
        query_chars: Vec<char>,
        whole_word: bool,
    },
}

impl CompiledLineQuery {
    /// Compiles `query` without trimming or splitting whitespace. Returns
    /// `Ok(None)` only when `query` is empty.
    pub fn compile(query: &str, options: SearchOptions) -> Result<Option<Self>, String> {
        if query.is_empty() {
            return Ok(None);
        }
        if options.regex {
            let pattern = if options.whole_word {
                format!(r"\b(?:{query})\b")
            } else {
                query.to_owned()
            };
            let re = regex::RegexBuilder::new(&pattern)
                .case_insensitive(!options.case_sensitive)
                .build()
                .map_err(|err| err.to_string())?;
            return Ok(Some(Self::Regex(re)));
        }
        if options.case_sensitive {
            return Ok(Some(Self::CaseSensitive {
                query: query.to_owned(),
                whole_word: options.whole_word,
            }));
        }
        if query.is_ascii() {
            return Ok(Some(Self::AsciiCaseInsensitive {
                query_lower: query.to_ascii_lowercase(),
                whole_word: options.whole_word,
            }));
        }
        let query_chars: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
        if query_chars.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self::UnicodeCaseInsensitive {
            query_chars,
            whole_word: options.whole_word,
        }))
    }

    /// Short-circuit check returning whether `text` contains at least one match.
    pub fn matches(&self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        match self {
            Self::Regex(re) => re.is_match(text),
            Self::CaseSensitive { query, whole_word } => {
                !find_literal_case_sensitive(text, query, *whole_word, true).is_empty()
            }
            Self::AsciiCaseInsensitive {
                query_lower,
                whole_word,
            } => {
                if text.is_ascii() {
                    !find_literal_ascii_ci(text, query_lower, *whole_word, true).is_empty()
                } else {
                    let query_chars: Vec<char> = query_lower.chars().collect();
                    !find_literal_unicode_ci(text, &query_chars, *whole_word, true).is_empty()
                }
            }
            Self::UnicodeCaseInsensitive {
                query_chars,
                whole_word,
            } => !find_literal_unicode_ci(text, query_chars, *whole_word, true).is_empty(),
        }
    }

    /// Returns all non-overlapping UTF-8 byte ranges matching on `line`.
    pub fn find_spans(&self, line: &str) -> Vec<Range<usize>> {
        if line.is_empty() {
            return Vec::new();
        }
        match self {
            Self::Regex(re) => re
                .find_iter(line)
                .filter(|m| m.start() < m.end())
                .map(|m| m.start()..m.end())
                .collect(),
            Self::CaseSensitive { query, whole_word } => {
                find_literal_case_sensitive(line, query, *whole_word, false)
            }
            Self::AsciiCaseInsensitive {
                query_lower,
                whole_word,
            } => {
                if line.is_ascii() {
                    find_literal_ascii_ci(line, query_lower, *whole_word, false)
                } else {
                    let query_chars: Vec<char> = query_lower.chars().collect();
                    find_literal_unicode_ci(line, &query_chars, *whole_word, false)
                }
            }
            Self::UnicodeCaseInsensitive {
                query_chars,
                whole_word,
            } => find_literal_unicode_ci(line, query_chars, *whole_word, false),
        }
    }
}

fn find_literal_case_sensitive(
    line: &str,
    query: &str,
    whole_word: bool,
    stop_at_first: bool,
) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut offset = 0;
    while let Some(pos) = line[offset..].find(query) {
        let start = offset + pos;
        let end = start + query.len();
        if !whole_word || has_word_boundaries(line, start, end) {
            spans.push(start..end);
            if stop_at_first {
                break;
            }
            offset = end;
        } else {
            let step = line[start..].chars().next().map_or(1, char::len_utf8);
            offset = start + step;
        }
    }
    spans
}

fn find_literal_ascii_ci(
    line: &str,
    query_lower: &str,
    whole_word: bool,
    stop_at_first: bool,
) -> Vec<Range<usize>> {
    let hay = line.as_bytes();
    let needle = query_lower.as_bytes();
    if needle.is_empty() || needle.len() > hay.len() {
        return Vec::new();
    }
    let mut spans = Vec::new();
    let mut offset = 0;
    let limit = hay.len() - needle.len();
    while offset <= limit {
        if hay[offset..offset + needle.len()].eq_ignore_ascii_case(needle) {
            let start = offset;
            let end = start + needle.len();
            if !whole_word || has_word_boundaries(line, start, end) {
                spans.push(start..end);
                if stop_at_first {
                    break;
                }
                offset = end;
            } else {
                offset = start + 1;
            }
        } else {
            offset += 1;
        }
    }
    spans
}

fn find_literal_unicode_ci(
    line: &str,
    query_chars: &[char],
    whole_word: bool,
    stop_at_first: bool,
) -> Vec<Range<usize>> {
    let qlen = query_chars.len();
    if qlen == 0 {
        return Vec::new();
    }
    let lowered = build_lowered_char_map(line);
    let mut spans = Vec::new();
    let mut i = 0;
    while i + qlen <= lowered.len() {
        if lowered[i..i + qlen]
            .iter()
            .zip(query_chars)
            .all(|(&(_, _, lc), &qc)| lc == qc)
        {
            let start = lowered[i].0;
            let end = lowered[i + qlen - 1].1;
            if line.is_char_boundary(start)
                && line.is_char_boundary(end)
                && (!whole_word || has_word_boundaries(line, start, end))
            {
                spans.push(start..end);
                if stop_at_first {
                    break;
                }
                i += qlen;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    spans
}
