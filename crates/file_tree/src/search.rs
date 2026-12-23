//! Pure search matching helpers for file tree filtering.

use regex::{Regex, RegexBuilder};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FileTreeSearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

impl FileTreeSearchOptions {
    pub const fn is_default(self) -> bool {
        !self.case_sensitive && !self.whole_word && !self.regex
    }
}

#[inline]
pub fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len())
        .any(|window| window.eq_ignore_ascii_case(n))
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn has_word_boundaries(text: &str, start: usize, end: usize) -> bool {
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

pub enum CompiledFileTreeQuery {
    Regex(Regex),
    Literal {
        query: String,
        case_sensitive: bool,
        whole_word: bool,
    },
}

impl CompiledFileTreeQuery {
    pub fn compile(query: &str, options: FileTreeSearchOptions) -> Result<Option<Self>, String> {
        if query.is_empty() {
            return Ok(None);
        }
        if options.regex {
            let pattern = if options.whole_word {
                format!(r"\b(?:{query})\b")
            } else {
                query.to_owned()
            };
            let re = RegexBuilder::new(&pattern)
                .case_insensitive(!options.case_sensitive)
                .build()
                .map_err(|err| err.to_string())?;
            return Ok(Some(Self::Regex(re)));
        }
        Ok(Some(Self::Literal {
            query: query.to_owned(),
            case_sensitive: options.case_sensitive,
            whole_word: options.whole_word,
        }))
    }

    pub fn matches(&self, text: &str) -> bool {
        match self {
            Self::Regex(re) => re.is_match(text),
            Self::Literal {
                query,
                case_sensitive,
                whole_word,
            } => {
                if *case_sensitive {
                    let mut offset = 0;
                    while let Some(pos) = text[offset..].find(query.as_str()) {
                        let start = offset + pos;
                        let end = start + query.len();
                        if !*whole_word || has_word_boundaries(text, start, end) {
                            return true;
                        }
                        offset = start + text[start..].chars().next().map_or(1, char::len_utf8);
                    }
                    false
                } else if query.is_ascii() && text.is_ascii() {
                    let query_lower = query.to_ascii_lowercase();
                    let text_lower = text.to_ascii_lowercase();
                    let mut offset = 0;
                    while let Some(pos) = text_lower[offset..].find(&query_lower) {
                        let start = offset + pos;
                        let end = start + query_lower.len();
                        if !*whole_word || has_word_boundaries(text, start, end) {
                            return true;
                        }
                        offset = start + 1;
                    }
                    false
                } else {
                    let query_chars: Vec<char> =
                        query.chars().flat_map(char::to_lowercase).collect();
                    if query_chars.is_empty() {
                        return true;
                    }
                    let char_offsets: Vec<(usize, char)> = text.char_indices().collect();
                    let lowered: Vec<(usize, usize, char)> = char_offsets
                        .iter()
                        .enumerate()
                        .flat_map(|(ix, &(byte_start, ch))| {
                            let byte_end = char_offsets
                                .get(ix + 1)
                                .map_or(text.len(), |&(next, _)| next);
                            ch.to_lowercase().map(move |lc| (byte_start, byte_end, lc))
                        })
                        .collect();
                    let qlen = query_chars.len();
                    if qlen > lowered.len() {
                        return false;
                    }
                    for i in 0..=lowered.len() - qlen {
                        if lowered[i..i + qlen]
                            .iter()
                            .zip(&query_chars)
                            .all(|(&(_, _, lc), &qc)| lc == qc)
                        {
                            let start = lowered[i].0;
                            let end = lowered[i + qlen - 1].1;
                            if !*whole_word || has_word_boundaries(text, start, end) {
                                return true;
                            }
                        }
                    }
                    false
                }
            }
        }
    }
}
