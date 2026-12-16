use std::ops::Range;

/// Pre-parsed case-insensitive substring query (whitespace tokens ANDed).
/// Used by commit search so short hashes or words never match scattered letters
/// across unrelated commit subjects or branch names.
pub struct ParsedSubstringQuery {
    ascii_tokens: Vec<Vec<u8>>,
    unicode_tokens: Vec<Vec<char>>,
    is_ascii: bool,
}

#[derive(Clone, Copy)]
pub enum SubstringToken<'a> {
    Ascii(&'a [u8]),
    Unicode(&'a [char]),
}

impl SubstringToken<'_> {
    #[inline]
    pub fn matches(&self, text: &str) -> bool {
        match self {
            Self::Ascii(token) if text.is_ascii() => {
                ascii_contains_ignore_case(text.as_bytes(), token)
            }
            Self::Ascii(token) => {
                let chars: Vec<char> = token
                    .iter()
                    .map(|b| (*b as char).to_ascii_lowercase())
                    .collect();
                unicode_contains_ignore_case(text, &chars)
            }
            Self::Unicode(token) => unicode_contains_ignore_case(text, token),
        }
    }
}

impl ParsedSubstringQuery {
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
        self.matches_across(|token| token.matches(text))
    }

    #[inline]
    pub fn matches_across(&self, mut predicate: impl FnMut(SubstringToken<'_>) -> bool) -> bool {
        if self.is_ascii {
            return self
                .ascii_tokens
                .iter()
                .all(|token| predicate(SubstringToken::Ascii(token)));
        }
        self.unicode_tokens
            .iter()
            .all(|token| predicate(SubstringToken::Unicode(token)))
    }
}

/// Returns merged byte ranges in `text` for case-insensitive contiguous matches
/// of `query` (or every whitespace-separated token of `query`).
pub fn substring_match_ranges(text: &str, query: &str) -> Option<Vec<Range<usize>>> {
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
        if token_contiguous.is_empty() {
            return None;
        }
        ranges.extend(token_contiguous);
    }

    let merged = merge_ranges(ranges);
    (!merged.is_empty()).then_some(merged)
}

/// Pre-parsed VS Code-style word-boundary fuzzy query (whitespace tokens ANDed).
pub struct ParsedFuzzyQuery {
    ascii_tokens: Vec<Vec<u8>>,
    unicode_tokens: Vec<(Vec<char>, Vec<bool>)>,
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
        let unicode_tokens = query.split_whitespace().map(token_chars_and_case).collect();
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
            return self.ascii_tokens.iter().all(|token| {
                ascii_contains_ignore_case(bytes, token)
                    || (ascii_subsequence_matches(bytes, token)
                        && ascii_word_boundary_matches(bytes, token))
            });
        }
        let haystack = index_text(text);
        self.unicode_tokens.iter().all(|(chars, _)| {
            unicode_contains_ignore_case_indexed(&haystack, chars)
                || (unicode_subsequence_matches_indexed(&haystack, chars)
                    && indexed_word_boundary_matches(&haystack, chars))
        })
    }
}

/// Returns whether every whitespace-separated token in `query` matches `text`
/// case-insensitively as a contiguous substring or via VS Code-style
/// word-boundary / camelCase anchored fuzzy alignment.
pub fn fuzzy_matches(text: &str, query: &str) -> bool {
    let Some(parsed) = ParsedFuzzyQuery::new(query) else {
        return false;
    };
    parsed.matches(text)
}

/// Returns merged byte ranges in `text` that match `query` (exact UTF-8 char
/// boundaries), or `None` when `query` does not match or is empty.
///
/// Prefers exact case-insensitive contiguous substrings first, then falls back
/// to per-token contiguous substrings or VS Code-style word-boundary fuzzy alignment.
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
        let (_, aligned) = fuzzy_token_score_and_ranges(text, token)?;
        ranges.extend(aligned);
    }

    let merged = merge_ranges(ranges);
    (!merged.is_empty()).then_some(merged)
}

/// Matches a single non-empty token using VS Code-style word-boundary fuzzy
/// alignment and returns `(score, merged_ranges)` when matched.
pub fn fuzzy_match_score_and_ranges(text: &str, token: &str) -> Option<(i32, Vec<Range<usize>>)> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    if text.is_ascii() {
        if !token.is_ascii() {
            return None;
        }
        let bytes = text.as_bytes();
        let token_bytes = token.as_bytes();
        if !ascii_subsequence_matches(bytes, token_bytes) {
            return None;
        }
        if ascii_contains_ignore_case(bytes, token_bytes) {
            let contiguous = ascii_contiguous_match_ranges(bytes, token_bytes);
            if !contiguous.is_empty() {
                let first = &contiguous[0];
                let mut score = 48i32;
                if first.start == 0 {
                    score += 40;
                } else if is_separator(bytes[first.start - 1] as char) {
                    score += 24;
                }
                return Some((score, contiguous));
            }
        }
        if !ascii_subsequence_from_boundary(bytes, token_bytes) {
            return None;
        }
        return fuzzy_token_score_and_ranges(text, token);
    }
    let contiguous = contiguous_match_ranges(text, token);
    if !contiguous.is_empty() {
        let first = &contiguous[0];
        let mut score = 48i32;
        if first.start == 0 {
            score += 40;
        } else if text[..first.start]
            .chars()
            .next_back()
            .is_some_and(is_separator)
        {
            score += 24;
        }
        return Some((score, contiguous));
    }
    fuzzy_token_score_and_ranges(text, token)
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

#[inline]
fn ascii_contains_ignore_case(text: &[u8], token: &[u8]) -> bool {
    if token.is_empty() {
        return true;
    }
    text.windows(token.len())
        .any(|window| window.eq_ignore_ascii_case(token))
}

fn unicode_contains_ignore_case(text: &str, needle: &[char]) -> bool {
    if needle.is_empty() {
        return true;
    }
    let haystack: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn unicode_contains_ignore_case_indexed(haystack: &[IndexedChar], needle: &[char]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.windows(needle.len()).any(|window| {
        window
            .iter()
            .zip(needle)
            .all(|(item, ch)| item.lower == *ch)
    })
}

fn ascii_subsequence_from_boundary(bytes: &[u8], token: &[u8]) -> bool {
    if token.is_empty() {
        return true;
    }
    let Some(first_boundary) = (0..bytes.len())
        .find(|&i| is_ascii_word_boundary(bytes, i) && bytes[i].eq_ignore_ascii_case(&token[0]))
    else {
        return false;
    };
    ascii_subsequence_matches(&bytes[first_boundary + 1..], &token[1..])
}

fn ascii_contiguous_match_ranges(bytes: &[u8], needle: &[u8]) -> Vec<Range<usize>> {
    if needle.is_empty() || needle.len() > bytes.len() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut i = 0;
    let limit = bytes.len() - needle.len();
    while i <= limit {
        if bytes[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            ranges.push(i..i + needle.len());
            i += needle.len();
        } else {
            i += 1;
        }
    }
    ranges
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

fn unicode_subsequence_matches_indexed(haystack: &[IndexedChar], query_chars: &[char]) -> bool {
    if query_chars.is_empty() {
        return true;
    }
    let mut qi = 0;
    for item in haystack {
        if item.lower == query_chars[qi] {
            qi += 1;
            if qi == query_chars.len() {
                return true;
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
    orig_upper: bool,
    boundary: bool,
}

#[inline]
fn is_separator(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '/' | '-' | '_' | '.' | ':' | ',' | '(' | ')' | '[' | ']' | '：' | '@'
        )
}

#[inline]
fn is_cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

#[inline]
fn is_ascii_word_boundary(bytes: &[u8], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let ch = bytes[idx];
    let prev = bytes[idx - 1];
    if is_separator(prev as char) {
        return true;
    }
    if prev.is_ascii_lowercase() && ch.is_ascii_uppercase() {
        return true;
    }
    if prev.is_ascii_uppercase()
        && ch.is_ascii_uppercase()
        && bytes.get(idx + 1).is_some_and(u8::is_ascii_lowercase)
    {
        return true;
    }
    (prev.is_ascii_alphabetic() && ch.is_ascii_digit())
        || (prev.is_ascii_digit() && ch.is_ascii_alphabetic())
}

fn ascii_word_boundary_matches(bytes: &[u8], token: &[u8]) -> bool {
    if token.is_empty() {
        return true;
    }
    let n = bytes.len();
    let m = token.len();
    if m > n {
        return false;
    }
    let boundaries: Vec<bool> = (0..n).map(|i| is_ascii_word_boundary(bytes, i)).collect();
    let mut prev = vec![false; n];
    let mut curr = vec![false; n];
    let mut any = false;
    for hi in 0..n {
        if boundaries[hi] && bytes[hi].eq_ignore_ascii_case(&token[0]) {
            prev[hi] = true;
            any = true;
        }
    }
    if !any {
        return false;
    }
    for &t_byte in &token[1..] {
        curr.fill(false);
        let mut seen_prev = false;
        let mut any_curr = false;
        for hi in 0..n {
            if bytes[hi].eq_ignore_ascii_case(&t_byte)
                && ((hi > 0 && prev[hi - 1]) || (boundaries[hi] && seen_prev))
            {
                curr[hi] = true;
                any_curr = true;
            }
            if prev[hi] {
                seen_prev = true;
            }
        }
        if !any_curr {
            return false;
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    true
}

fn indexed_word_boundary_matches(haystack: &[IndexedChar], needle: &[char]) -> bool {
    if needle.is_empty() {
        return true;
    }
    let n = haystack.len();
    let m = needle.len();
    if m > n {
        return false;
    }
    let mut prev = vec![false; n];
    let mut curr = vec![false; n];
    let mut any = false;
    for hi in 0..n {
        if haystack[hi].boundary && haystack[hi].lower == needle[0] {
            prev[hi] = true;
            any = true;
        }
    }
    if !any {
        return false;
    }
    for &needle_ch in &needle[1..] {
        curr.fill(false);
        let mut seen_prev = false;
        let mut any_curr = false;
        for hi in 0..n {
            if haystack[hi].lower == needle_ch
                && ((hi > 0 && prev[hi - 1]) || (haystack[hi].boundary && seen_prev))
            {
                curr[hi] = true;
                any_curr = true;
            }
            if prev[hi] {
                seen_prev = true;
            }
        }
        if !any_curr {
            return false;
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    true
}

fn token_chars_and_case(token: &str) -> (Vec<char>, Vec<bool>) {
    let mut chars = Vec::with_capacity(token.len());
    let mut upper = Vec::with_capacity(token.len());
    for ch in token.chars() {
        let is_up = ch.is_uppercase();
        for lower in ch.to_lowercase() {
            chars.push(lower);
            upper.push(is_up);
        }
    }
    (chars, upper)
}

fn index_text(text: &str) -> Vec<IndexedChar> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut indexed = Vec::with_capacity(chars.len());
    for (pos, &(byte_start, ch)) in chars.iter().enumerate() {
        let byte_end = byte_start + ch.len_utf8();
        let prev = pos.checked_sub(1).map(|i| chars[i].1);
        let next = chars.get(pos + 1).map(|&(_, c)| c);
        let boundary = match prev {
            None => true,
            Some(prev_ch) => {
                is_separator(prev_ch)
                    || is_cjk(ch)
                    || (prev_ch.is_lowercase() && ch.is_uppercase())
                    || (prev_ch.is_uppercase()
                        && ch.is_uppercase()
                        && next.is_some_and(char::is_lowercase))
                    || (prev_ch.is_alphabetic() && ch.is_ascii_digit())
                    || (prev_ch.is_ascii_digit() && ch.is_alphabetic())
            }
        };
        let orig_upper = ch.is_uppercase();
        for (lower_idx, lower) in ch.to_lowercase().enumerate() {
            indexed.push(IndexedChar {
                byte_start,
                byte_end,
                lower,
                orig_upper,
                boundary: boundary && lower_idx == 0,
            });
        }
    }
    indexed
}

fn fuzzy_token_score_and_ranges(text: &str, token: &str) -> Option<(i32, Vec<Range<usize>>)> {
    let (needle, needle_upper) = token_chars_and_case(token);
    if needle.is_empty() {
        return Some((0, Vec::new()));
    }
    let haystack = index_text(text);
    if needle.len() > haystack.len() {
        return None;
    }

    // Standard VS Code word-boundary Smith-Waterman DP (`O(N*M)`). Cap the
    // DP table to keep exceptionally long lines fast, falling back to a strict
    // boundary-anchored greedy pass rather than an unconstrained subsequence.
    let (score, positions) = if haystack.len() * needle.len() <= 8192 {
        best_word_boundary_positions(&haystack, &needle, &needle_upper)
    } else {
        first_word_boundary_positions(&haystack, &needle).map(|pos| (20, pos))
    }?;

    let ranges = positions
        .into_iter()
        .filter_map(|index| {
            let item = haystack[index];
            (item.byte_start < item.byte_end).then_some(item.byte_start..item.byte_end)
        })
        .collect();
    Some((score, merge_ranges(ranges)))
}

fn first_word_boundary_positions(haystack: &[IndexedChar], needle: &[char]) -> Option<Vec<usize>> {
    if !indexed_word_boundary_matches(haystack, needle) {
        return None;
    }
    let mut positions = Vec::with_capacity(needle.len());
    let mut qi = 0;
    let mut prev_hi: Option<usize> = None;
    for (hi, item) in haystack.iter().enumerate() {
        if item.lower != needle[qi] {
            continue;
        }
        let allowed = match prev_hi {
            None => item.boundary,
            Some(prev) => prev + 1 == hi || item.boundary,
        };
        if allowed {
            positions.push(hi);
            prev_hi = Some(hi);
            qi += 1;
            if qi == needle.len() {
                return Some(positions);
            }
        }
    }
    None
}

fn best_word_boundary_positions(
    haystack: &[IndexedChar],
    needle: &[char],
    needle_upper: &[bool],
) -> Option<(i32, Vec<usize>)> {
    let n = haystack.len();
    let m = needle.len();
    let neg_inf = i32::MIN / 4;

    let mut prev_best = vec![neg_inf; n];
    let mut back = vec![usize::MAX; m * n];

    for (hi, item) in haystack.iter().enumerate() {
        if item.boundary && item.lower == needle[0] {
            let mut score = 24;
            if hi == 0 {
                score += 12;
            }
            if item.orig_upper == needle_upper[0] {
                score += 2;
            }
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
            let case_bonus = if haystack[hi].orig_upper == needle_upper[qi] {
                2
            } else {
                0
            };

            let adj_score = if hi > 0 && prev_best[hi - 1] > neg_inf {
                prev_best[hi - 1] + 28 + if haystack[hi].boundary { 12 } else { 0 } + case_bonus
            } else {
                neg_inf
            };

            let gap_score = if haystack[hi].boundary && best_prev_score > neg_inf {
                let gap = (hi - best_prev_hi - 1) as i32;
                best_prev_score + 18 + case_bonus - (gap * 2).min(24)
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

    let (mut cur_hi, best_score) = prev_best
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
    Some((*best_score, positions))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_matches_enforces_vscode_word_boundaries() {
        assert!(!fuzzy_matches("main", ""));
        assert!(!fuzzy_matches("main", "   "));
        assert!(fuzzy_matches(
            "sprint1-dev-featWorkspaceSettings",
            "featsettings"
        ));
        assert!(fuzzy_matches(
            "sprint1-dev-featWorkspaceSettings",
            "dev ws settings"
        ));
        assert!(fuzzy_matches("v1.0.0", "v100"));
        assert!(fuzzy_matches("tab_bar_cache", "tbc"));
        assert!(fuzzy_matches("tab_bar_cache", "bar"));
        assert!(fuzzy_matches("for-feat-edit", "featedit"));
        assert!(fuzzy_matches("HTTPServer", "hs"));
        assert!(!fuzzy_matches("feature/login", "z"));
        assert!(!fuzzy_matches("Fix graph", "graph fix z"));

        // Scattered mid-word hex strings must never trigger false-positive matches.
        assert!(!fuzzy_matches("update head before render", "deadbee"));
        assert!(!fuzzy_matches(
            "Merge branch 'release-v1-preview'",
            "a3f9b2c"
        ));
        assert!(!fuzzy_matches(
            "Merge branch 'release-v2-fix-graph-cache-dev'",
            "a1b2c3d"
        ));
        assert!(!fuzzy_matches("tab_bar_cache", "abc"));

        for (text, query) in [
            ("tab_bar_cache", "tbc"),
            ("tab_bar_cache", "abc"),
            ("for-feat-edit", "featedit"),
            ("update head before render", "deadbee"),
            ("Merge branch 'release-v1-preview'", "a3f9b2c"),
            ("v1.0.0", "v100"),
            ("HTTPServer", "hs"),
        ] {
            let parsed = ParsedFuzzyQuery::new(query).unwrap();
            let direct = fuzzy_matches(text, query);
            assert_eq!(parsed.matches(text), direct);
            assert_eq!(fuzzy_match_ranges(text, query).is_some(), direct);
        }
    }

    #[test]
    fn substring_query_and_ranges_match_contiguously_only() {
        let fgs = ParsedSubstringQuery::new("fgs").unwrap();
        assert!(!fgs.matches("Fix graph scrolling"));
        assert!(substring_match_ranges("Fix graph scrolling", "fgs").is_none());

        let multi = ParsedSubstringQuery::new("fix scroll").unwrap();
        assert!(multi.matches("Fix graph scrolling"));
        assert!(!multi.matches("Fix graph"));

        let cjk = ParsedSubstringQuery::new("图谱 滚动").unwrap();
        assert!(cjk.matches("feat: 修复图谱滚动条"));
        assert!(!cjk.matches("feat: 修复滚动条"));
        let expected = 12..24;
        assert_eq!(
            substring_match_ranges("feat: 修复图谱滚动条", "图谱 滚动"),
            Some(vec![expected])
        );
    }

    #[test]
    fn fuzzy_match_ranges_prefers_contiguous_and_word_boundaries() {
        assert_eq!(
            fuzzy_match_ranges("fix: hotfix", "fix"),
            Some(vec![0..3, 8..11])
        );

        let text = "sprint1-dev-featWorkspaceSettings";
        let ranges = fuzzy_match_ranges(text, "featsettings").expect("matches featsettings");
        let matched: String = ranges.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(matched, "featSettings");
        assert!(ranges.iter().all(|r| {
            text.is_char_boundary(r.start) && text.is_char_boundary(r.end) && r.start < r.end
        }));

        let spaced =
            fuzzy_match_ranges(text, "dev settings").expect("matches space-separated tokens");
        let slices: Vec<&str> = spaced.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(slices, vec!["dev", "Settings"]);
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

    #[test]
    fn compiled_search_query_supports_case_whole_word_regex_and_errors() {
        let cs = CompiledSearchQuery::compile(
            "Fix",
            SearchOptions {
                case_sensitive: true,
                whole_word: false,
                regex: false,
            },
        )
        .unwrap()
        .unwrap();
        assert!(cs.matches("Fix bug"));
        assert!(!cs.matches("fix bug"));
        assert_eq!(cs.find_ranges("Fix and fix and Fix"), vec![0..3, 16..19]);

        let ww = CompiledSearchQuery::compile(
            "fix",
            SearchOptions {
                case_sensitive: false,
                whole_word: true,
                regex: false,
            },
        )
        .unwrap()
        .unwrap();
        assert!(ww.matches("Fix: hotfix"));
        assert!(!ww.matches("prefix suffix"));
        assert_eq!(ww.find_ranges("Fix: hotfix"), vec![0..3]);

        let re = CompiledSearchQuery::compile(
            r"feat|fix",
            SearchOptions {
                case_sensitive: true,
                whole_word: false,
                regex: true,
            },
        )
        .unwrap()
        .unwrap();
        assert!(re.matches("feat: new"));
        assert!(!re.matches("FEAT: new"));
        assert_eq!(re.find_ranges("feat and fix"), vec![0..4, 9..12]);

        let re_ww = CompiledSearchQuery::compile(
            r"v\d+",
            SearchOptions {
                case_sensitive: false,
                whole_word: true,
                regex: true,
            },
        )
        .unwrap()
        .unwrap();
        assert!(re_ww.matches("release v2 ready"));
        assert!(!re_ww.matches("release dev2 ready"));

        let invalid = CompiledSearchQuery::compile(
            "[unclosed",
            SearchOptions {
                case_sensitive: false,
                whole_word: false,
                regex: true,
            },
        );
        assert!(invalid.is_err());

        let expected_range = 0..3;
        assert_eq!(
            search_match_ranges(
                "Fix hotfix",
                "fix",
                SearchOptions {
                    case_sensitive: false,
                    whole_word: true,
                    regex: false,
                },
            ),
            Some(vec![expected_range])
        );
        assert_eq!(
            search_match_ranges(
                "Fix hotfix",
                "[bad",
                SearchOptions {
                    case_sensitive: false,
                    whole_word: false,
                    regex: true,
                },
            ),
            None
        );
    }
}
