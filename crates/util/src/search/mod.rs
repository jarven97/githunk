//! Shared search, fuzzy matching, and single-line span-search utilities.
//!
//! Two distinct semantics are intentionally separated:
//! - [`fuzzy`] & [`query`]: whitespace-tokenized AND filtering / word-boundary
//!   scoring for command palettes, sidebars, commit search, and list filters.
//! - [`mod@line`]: non-whitespace-splitting exact/whole-word/regex matching across
//!   single lines or file paths returning all non-overlapping UTF-8 byte spans.

pub mod fuzzy;
pub mod line;
pub mod query;

#[cfg(test)]
mod tests;

use std::ops::Range;

pub use self::fuzzy::{
    ParsedFuzzyQuery, ParsedSubstringQuery, SubstringToken, fuzzy_match_ranges,
    fuzzy_match_score_and_ranges, fuzzy_matches, substring_match_ranges,
};
pub use self::line::CompiledLineQuery;
pub use self::query::{CompiledSearchQuery, search_match_ranges};

/// VS Code-style search mode toggles shared across all search inputs in GitHunk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

impl SearchOptions {
    #[inline]
    pub const fn is_default(self) -> bool {
        !self.case_sensitive && !self.whole_word && !self.regex
    }
}

#[inline]
pub fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Checks whether the byte slice `start..end` in `text` sits on word boundaries.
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

/// Fast ASCII case-insensitive substring check.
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

/// Returns the byte range of the first case-insensitive contiguous occurrence
/// of `needle` inside `haystack` (fast ASCII path, full Unicode fallback).
pub fn find_case_insensitive_substring(haystack: &str, needle: &str) -> Option<Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    if haystack.is_ascii() {
        if !needle.is_ascii() {
            return None;
        }
        let hay = haystack.as_bytes();
        let needle_bytes = needle.as_bytes();
        if needle_bytes.len() > hay.len() {
            return None;
        }
        return hay
            .windows(needle_bytes.len())
            .position(|window| window.eq_ignore_ascii_case(needle_bytes))
            .map(|start| start..start + needle_bytes.len());
    }
    let needle_chars: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle_chars.is_empty() {
        return None;
    }
    let lowered = build_lowered_char_map(haystack);
    let qlen = needle_chars.len();
    if qlen > lowered.len() {
        return None;
    }
    for i in 0..=lowered.len() - qlen {
        if lowered[i..i + qlen]
            .iter()
            .zip(&needle_chars)
            .all(|(&(_, _, lc), &nc)| lc == nc)
        {
            return Some(lowered[i].0..lowered[i + qlen - 1].1);
        }
    }
    None
}

/// Maps each lowercased Unicode scalar in `text` back to its originating UTF-8
/// byte span `(byte_start, byte_end, lowered_char)`.
pub(super) fn build_lowered_char_map(text: &str) -> Vec<(usize, usize, char)> {
    let char_offsets: Vec<(usize, char)> = text.char_indices().collect();
    char_offsets
        .iter()
        .enumerate()
        .flat_map(|(ix, &(byte_start, ch))| {
            let byte_end = char_offsets
                .get(ix + 1)
                .map_or(text.len(), |&(next, _)| next);
            ch.to_lowercase().map(move |lc| (byte_start, byte_end, lc))
        })
        .collect()
}

/// Drops empty intervals, sorts, and merges overlapping or adjacent byte ranges.
pub fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|range| range.start < range.end);
    if ranges.len() <= 1 {
        return ranges;
    }
    ranges.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.end.cmp(&b.end)));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && last.end >= range.start
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}
