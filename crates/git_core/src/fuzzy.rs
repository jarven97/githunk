use std::ops::Range;

/// Pre-parsed fuzzy query that avoids re-trimming and re-splitting whitespace
/// tokens on every candidate string when scanning 100k+ commits or refs.
pub struct ParsedFuzzyQuery {
    ascii_tokens: Vec<Vec<u8>>,
    unicode_tokens: Vec<Vec<char>>,
    is_ascii: bool,
}

impl ParsedFuzzyQuery {
    pub fn new(query: &str) -> Option<Self> {
        let query = query.trim();
        if query.is_empty() {
            return None;
        }
        let is_ascii = query.is_ascii();
        let ascii_tokens = if is_ascii {
            query
                .split_ascii_whitespace()
                .map(|t| t.as_bytes().to_vec())
                .collect()
        } else {
            Vec::new()
        };
        let unicode_tokens = query
            .split_whitespace()
            .map(|t| t.chars().flat_map(char::to_lowercase).collect())
            .collect();
        Some(Self {
            ascii_tokens,
            unicode_tokens,
            is_ascii,
        })
    }

    #[inline]
    pub fn matches(&self, text: &str) -> bool {
        if self.is_ascii && text.is_ascii() {
            let bytes = text.as_bytes();
            return self
                .ascii_tokens
                .iter()
                .all(|token| ascii_subsequence_matches(bytes, token));
        }
        self.unicode_tokens
            .iter()
            .all(|token| unicode_subsequence_matches_chars(text, token))
    }
}

/// Returns whether every whitespace-separated token in `query` matches `text`
/// case-insensitively as a subsequence (which includes contiguous substrings).
pub fn fuzzy_matches(text: &str, query: &str) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return false;
    }

    if text.is_ascii() && query.is_ascii() {
        return query
            .split_ascii_whitespace()
            .all(|token| ascii_subsequence_matches(text.as_bytes(), token.as_bytes()));
    }

    query
        .split_whitespace()
        .all(|token| unicode_subsequence_matches(text, token))
}

/// Returns merged byte ranges in `text` that match `query` (exact UTF-8 char
/// boundaries), or `None` when `query` does not match or is empty.
///
/// Prefers exact case-insensitive contiguous substrings first, then falls back
/// to per-token contiguous substrings or word-boundary-aware fuzzy alignment.
pub fn fuzzy_match_ranges(text: &str, query: &str) -> Option<Vec<Range<usize>>> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }

    let contiguous = contiguous_match_ranges(text, query);
    if !contiguous.is_empty() {
        return Some(contiguous);
    }

    let mut tokens = query.split_whitespace().peekable();
    tokens.peek()?;

    let mut ranges = Vec::new();
    for token in tokens {
        let token_contiguous = contiguous_match_ranges(text, token);
        if !token_contiguous.is_empty() {
            ranges.extend(token_contiguous);
            continue;
        }
        let aligned = fuzzy_token_ranges(text, token)?;
        ranges.extend(aligned);
    }

    let merged = merge_ranges(ranges);
    (!merged.is_empty()).then_some(merged)
}

/// Returns the highlighted prefix range inside a formatted short OID when
/// `query` is an ASCII hexadecimal prefix of `oid`.
pub fn oid_prefix_match_range(
    oid: &[u8; 20],
    short_oid_len: usize,
    query: &str,
) -> Option<Range<usize>> {
    let query = query.trim();
    if query.is_empty() || short_oid_len == 0 || query.len() > 40 {
        return None;
    }
    let query_bytes = query.as_bytes();
    if !query_bytes.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let matches = oid
        .iter()
        .flat_map(|byte| [hex_digit(byte >> 4), hex_digit(byte & 0x0f)])
        .zip(query_bytes.iter())
        .take_while(|(hex, q)| *hex == q.to_ascii_lowercase())
        .count()
        == query_bytes.len();
    if !matches {
        return None;
    }
    let end = query_bytes.len().min(short_oid_len);
    (end > 0).then_some(0..end)
}

fn hex_digit(value: u8) -> u8 {
    if value < 10 {
        b'0' + value
    } else {
        b'a' + value - 10
    }
}

fn ascii_subsequence_matches(text: &[u8], token: &[u8]) -> bool {
    if token.is_empty() {
        return true;
    }
    let mut qi = 0;
    for &byte in text {
        if byte.eq_ignore_ascii_case(&token[qi]) {
            qi += 1;
            if qi == token.len() {
                return true;
            }
        }
    }
    false
}

fn unicode_subsequence_matches(text: &str, token: &str) -> bool {
    let query_chars: Vec<char> = token.chars().flat_map(char::to_lowercase).collect();
    unicode_subsequence_matches_chars(text, &query_chars)
}

fn unicode_subsequence_matches_chars(text: &str, query_chars: &[char]) -> bool {
    if query_chars.is_empty() {
        return true;
    }
    let mut qi = 0;
    for ch in text.chars() {
        for lower in ch.to_lowercase() {
            if lower == query_chars[qi] {
                qi += 1;
                if qi == query_chars.len() {
                    return true;
                }
            }
        }
    }
    false
}

fn contiguous_match_ranges(text: &str, needle: &str) -> Vec<Range<usize>> {
    let query: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if query.is_empty() {
        return Vec::new();
    }

    let mut ranges = Vec::new();
    let mut next_start = 0;
    for (start, _) in text.char_indices() {
        if start < next_start {
            continue;
        }
        if let Some(len) = contiguous_match_len(&text[start..], &query) {
            ranges.push(start..start + len);
            next_start = start + len;
        }
    }
    ranges
}

fn contiguous_match_len(text: &str, query: &[char]) -> Option<usize> {
    let mut rest = query;
    for (offset, ch) in text.char_indices() {
        for lower in ch.to_lowercase() {
            let (first, tail) = rest.split_first()?;
            if *first != lower {
                return None;
            }
            rest = tail;
        }
        if rest.is_empty() {
            return Some(offset + ch.len_utf8());
        }
    }
    None
}

#[derive(Clone, Copy)]
struct IndexedChar {
    byte_start: usize,
    byte_end: usize,
    lower: char,
    boundary: bool,
}

fn is_separator(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '/' | '-' | '_' | '.' | ':' | ',' | '(' | ')' | '[' | ']'
        )
}

fn index_text(text: &str) -> Vec<IndexedChar> {
    let mut indexed = Vec::with_capacity(text.chars().count());
    let mut prev: Option<char> = None;
    for (byte_start, ch) in text.char_indices() {
        let byte_end = byte_start + ch.len_utf8();
        let boundary = match prev {
            None => true,
            Some(prev_ch) => is_separator(prev_ch) || (prev_ch.is_lowercase() && ch.is_uppercase()),
        };
        for lower in ch.to_lowercase() {
            indexed.push(IndexedChar {
                byte_start,
                byte_end,
                lower,
                boundary,
            });
        }
        prev = Some(ch);
    }
    indexed
}

fn fuzzy_token_ranges(text: &str, token: &str) -> Option<Vec<Range<usize>>> {
    let needle: Vec<char> = token.chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return Some(Vec::new());
    }
    let haystack = index_text(text);
    if needle.len() > haystack.len() {
        return None;
    }

    // Standard Smith-Waterman-style forward subsequence DP is O(N*M) only if needed,
    // and branch/commit strings are short. Cap the DP table to keep huge subjects fast,
    // falling back cleanly to the best forward greedy pass if a string is exceptionally long.
    let positions = if haystack.len() * needle.len() <= 8192 {
        best_subsequence_positions(&haystack, &needle)
    } else {
        first_subsequence_positions(&haystack, &needle)
    }?;

    Some(
        positions
            .into_iter()
            .filter_map(|index| {
                let item = haystack[index];
                (item.byte_start < item.byte_end).then_some(item.byte_start..item.byte_end)
            })
            .collect(),
    )
}

fn first_subsequence_positions(haystack: &[IndexedChar], needle: &[char]) -> Option<Vec<usize>> {
    let mut positions = Vec::with_capacity(needle.len());
    let mut qi = 0;
    for (hi, item) in haystack.iter().enumerate() {
        if item.lower == needle[qi] {
            positions.push(hi);
            qi += 1;
            if qi == needle.len() {
                return Some(positions);
            }
        }
    }
    None
}

fn best_subsequence_positions(haystack: &[IndexedChar], needle: &[char]) -> Option<Vec<usize>> {
    let n = haystack.len();
    let m = needle.len();
    let neg_inf = i32::MIN / 4;

    let mut prev_best = vec![neg_inf; n];
    let mut back = vec![usize::MAX; m * n];

    for (hi, item) in haystack.iter().enumerate() {
        if item.lower == needle[0] {
            let mut score = if item.boundary { 24 } else { 0 };
            score -= (hi as i32).min(32);
            prev_best[hi] = score;
        }
    }

    let mut curr = vec![neg_inf; n];
    for qi in 1..m {
        curr.fill(neg_inf);
        let mut best_prev_score = neg_inf;
        let mut best_prev_hi = usize::MAX;

        for hi in 0..n {
            if hi > 0 && prev_best[hi - 1] > best_prev_score {
                best_prev_score = prev_best[hi - 1];
                best_prev_hi = hi - 1;
            }
            if haystack[hi].lower != needle[qi] {
                continue;
            }

            let adj_score = if hi > 0 && prev_best[hi - 1] > neg_inf {
                prev_best[hi - 1] + 28 + if haystack[hi].boundary { 12 } else { 0 }
            } else {
                neg_inf
            };

            let gap_score = if best_prev_score > neg_inf {
                let gap = (hi - best_prev_hi - 1) as i32;
                best_prev_score + if haystack[hi].boundary { 18 } else { 0 } - gap * 2
            } else {
                neg_inf
            };

            if adj_score >= gap_score && adj_score > neg_inf {
                curr[hi] = adj_score;
                back[qi * n + hi] = hi - 1;
            } else if gap_score > neg_inf {
                curr[hi] = gap_score;
                back[qi * n + hi] = best_prev_hi;
            }
        }
        std::mem::swap(&mut prev_best, &mut curr);
    }

    let (mut cur_hi, _) = prev_best
        .iter()
        .enumerate()
        .filter(|(_, score)| **score > neg_inf)
        .max_by(|(a_idx, a_score), (b_idx, b_score)| {
            a_score.cmp(b_score).then_with(|| b_idx.cmp(a_idx))
        })?;

    let mut positions = vec![0; m];
    for qi in (0..m).rev() {
        positions[qi] = cur_hi;
        if qi > 0 {
            let prev = back[qi * n + cur_hi];
            if prev == usize::MAX {
                return None;
            }
            cur_hi = prev;
        }
    }
    Some(positions)
}

fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|range| range.start < range.end);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_matches_handles_substrings_and_multi_token_subsequences() {
        assert!(!fuzzy_matches("main", ""));
        assert!(!fuzzy_matches("main", "   "));
        assert!(fuzzy_matches(
            "20260115-dev-featSampleItemsPanelSimpleBatchEdit",
            "featedit"
        ));
        assert!(fuzzy_matches(
            "20260115-dev-featSampleItemsPanelSimpleBatchEdit",
            "dev batch edit"
        ));
        assert!(!fuzzy_matches("feature/login", "z"));
        assert!(!fuzzy_matches("Fix graph", "graph fix z"));
    }

    #[test]
    fn fuzzy_match_ranges_prefers_contiguous_and_word_boundaries() {
        assert_eq!(
            fuzzy_match_ranges("fix: hotfix", "fix"),
            Some(vec![0..3, 8..11])
        );

        let text = "20260115-dev-featSampleItemsPanelSimpleBatchEdit";
        let ranges = fuzzy_match_ranges(text, "featedit").expect("matches featedit");
        let matched: String = ranges.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(matched, "featEdit");
        assert!(ranges.iter().all(|r| {
            text.is_char_boundary(r.start) && text.is_char_boundary(r.end) && r.start < r.end
        }));

        let spaced = fuzzy_match_ranges(text, "dev batch").expect("matches space-separated tokens");
        let slices: Vec<&str> = spaced.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(slices, vec!["dev", "Batch"]);
    }

    #[test]
    fn fuzzy_match_ranges_respects_cjk_utf8_boundaries() {
        let text = "feat: 修复图谱滚动条";
        assert!(fuzzy_matches(text, "修滚"));
        let ranges = fuzzy_match_ranges(text, "修滚").expect("matches CJK subsequence");
        assert_eq!(
            ranges.iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(),
            vec!["修", "滚"]
        );
        assert!(ranges.iter().all(|r| {
            text.is_char_boundary(r.start) && text.is_char_boundary(r.end) && r.start < r.end
        }));
    }

    #[test]
    fn oid_prefix_match_range_clamps_to_short_oid_and_validates_hex() {
        let mut oid = [0u8; 20];
        oid[0] = 0xab;
        oid[1] = 0xcd;
        oid[2] = 0xef;
        oid[3] = 0x01;
        oid[4] = 0x23;
        assert_eq!(oid_prefix_match_range(&oid, 7, "ABC"), Some(0..3));
        assert_eq!(oid_prefix_match_range(&oid, 7, "abcdef0123"), Some(0..7));
        assert_eq!(oid_prefix_match_range(&oid, 7, "bcdef"), None);
        assert_eq!(oid_prefix_match_range(&oid, 7, "abg"), None);
    }
}
