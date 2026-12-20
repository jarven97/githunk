use std::ops::Range;

use super::{ParsedSubstringQuery, contiguous_match_ranges, merge_ranges, substring_match_ranges};

/// VS Code-style search mode toggles shared across all search inputs in GitHunk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

impl SearchOptions {
    #[inline]
    pub fn is_default(self) -> bool {
        !self.case_sensitive && !self.whole_word && !self.regex
    }
}

/// Compiled VS Code-style search matcher supporting case-sensitive, whole-word,
/// and regular-expression modes with zero-regex fast paths for default searches.
pub enum CompiledSearchQuery {
    DefaultSubstring(ParsedSubstringQuery),
    CaseSensitiveTokens(Vec<String>),
    Regex(regex::Regex),
}

impl CompiledSearchQuery {
    pub fn compile(query: &str, options: SearchOptions) -> Result<Option<Self>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        if options.regex {
            let pattern = if options.whole_word {
                format!(r"\b(?:{trimmed})\b")
            } else {
                trimmed.to_owned()
            };
            let re = regex::RegexBuilder::new(&pattern)
                .case_insensitive(!options.case_sensitive)
                .build()
                .map_err(|err| err.to_string())?;
            return Ok(Some(Self::Regex(re)));
        }
        if options.whole_word {
            let escaped = regex::escape(trimmed);
            let pattern = format!(r"\b(?:{escaped})\b");
            let re = regex::RegexBuilder::new(&pattern)
                .case_insensitive(!options.case_sensitive)
                .build()
                .map_err(|err| err.to_string())?;
            return Ok(Some(Self::Regex(re)));
        }
        if options.case_sensitive {
            let tokens: Vec<String> = trimmed.split_whitespace().map(ToOwned::to_owned).collect();
            if tokens.is_empty() {
                return Ok(None);
            }
            return Ok(Some(Self::CaseSensitiveTokens(tokens)));
        }
        Ok(ParsedSubstringQuery::new(trimmed).map(Self::DefaultSubstring))
    }

    #[inline]
    pub fn matches(&self, text: &str) -> bool {
        match self {
            Self::DefaultSubstring(parsed) => parsed.matches(text),
            Self::CaseSensitiveTokens(tokens) => tokens.iter().all(|t| text.contains(t.as_str())),
            Self::Regex(re) => re.is_match(text),
        }
    }

    /// Evaluates whether all tokens (or the compiled regex) match across one or
    /// more fields provided by `fields`.
    pub fn matches_any_field(&self, fields: &[&str]) -> bool {
        match self {
            Self::DefaultSubstring(parsed) => {
                parsed.matches_across(|token| fields.iter().any(|field| token.matches(field)))
            }
            Self::CaseSensitiveTokens(tokens) => tokens
                .iter()
                .all(|t| fields.iter().any(|field| field.contains(t.as_str()))),
            Self::Regex(re) => fields.iter().any(|field| re.is_match(field)),
        }
    }

    /// Returns merged byte ranges in `text` matching this compiled query.
    pub fn find_ranges(&self, text: &str) -> Vec<Range<usize>> {
        match self {
            Self::DefaultSubstring(parsed) => {
                let mut ranges = Vec::new();
                if parsed.is_ascii {
                    for token in &parsed.ascii_tokens {
                        if let Ok(token_str) = std::str::from_utf8(token) {
                            ranges.extend(contiguous_match_ranges(text, token_str));
                        }
                    }
                } else {
                    for token in &parsed.unicode_tokens {
                        let token_str: String = token.iter().collect();
                        ranges.extend(contiguous_match_ranges(text, &token_str));
                    }
                }
                merge_ranges(ranges)
            }
            Self::CaseSensitiveTokens(tokens) => {
                let mut ranges = Vec::new();
                for token in tokens {
                    if token.is_empty() {
                        continue;
                    }
                    let mut start = 0;
                    while let Some(pos) = text[start..].find(token.as_str()) {
                        let abs_start = start + pos;
                        let abs_end = abs_start + token.len();
                        ranges.push(abs_start..abs_end);
                        start = abs_end;
                    }
                }
                merge_ranges(ranges)
            }
            Self::Regex(re) => {
                let mut ranges = Vec::new();
                for m in re.find_iter(text) {
                    if m.start() < m.end() {
                        ranges.push(m.start()..m.end());
                    }
                }
                merge_ranges(ranges)
            }
        }
    }
}

/// Convenience helper returning highlight ranges for `query` under `options`,
/// or `None` if `query` is empty, invalid regex, or has no matches in `text`.
pub fn search_match_ranges(
    text: &str,
    query: &str,
    options: SearchOptions,
) -> Option<Vec<Range<usize>>> {
    if options.is_default() {
        return substring_match_ranges(text, query);
    }
    let compiled = CompiledSearchQuery::compile(query, options).ok()??;
    let ranges = compiled.find_ranges(text);
    (!ranges.is_empty()).then_some(ranges)
}
