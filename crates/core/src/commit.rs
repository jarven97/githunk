use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::compact::{CommitRefs, CompactAuthor, CompactBody, CompactSubject, CompactTimestamp};
use crate::oid::oid_hex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitInfo {
    pub oid: [u8; 20],
    pub parents: SmallVec<[[u8; 20]; 1]>,
    pub author: CompactAuthor,
    pub authored_at: CompactTimestamp,
    pub subject: CompactSubject,
    pub body: CompactBody,
    pub refs: CommitRefs,
}

impl CommitInfo {
    pub fn short_oid(&self) -> String {
        oid_hex(&self.oid)[..7].to_owned()
    }

    #[inline]
    pub fn author_name(&self) -> &str {
        self.author.name()
    }

    #[inline]
    pub fn author_email(&self) -> &str {
        self.author.email()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistoryLoadTimings {
    pub queue_ms: u64,
    pub walk_ms: u64,
}

#[derive(Clone, Debug, Default)]
pub struct CommitHistory {
    pub head: Option<[u8; 20]>,
    pub commits: Vec<CommitInfo>,
    /// True when the query was capped at a page limit and reached that limit
    /// before post-processing (such as filtering stash helper commits).
    pub truncated: bool,
    pub timings: HistoryLoadTimings,
}

impl CommitHistory {
    pub fn is_complete(&self) -> bool {
        !self.truncated
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CommitPair {
    pub base: [u8; 20],
    pub target: [u8; 20],
}

impl CommitPair {
    pub fn new(base: [u8; 20], target: [u8; 20]) -> Self {
        Self { base, target }
    }

    pub fn reversed(self) -> Self {
        Self::new(self.target, self.base)
    }
}

/// Default number of commits loaded for the first paint. Keeping this small
/// avoids walking the entire object graph before the history view is usable.
pub const HISTORY_FIRST_PAGE_SIZE: usize = 200;

/// Default maximum commit window loaded automatically after the first paint.
/// Repositories with fewer commits complete in one pass; larger repositories
/// expand progressively on demand (scroll, search, filter, or ref jump).
pub const HISTORY_INITIAL_WINDOW: usize = 2_500;

/// Returns the next expanded commit window size after `current`, or `None` to
/// load the complete unbounded repository history.
pub const fn next_history_window(current: usize) -> Option<usize> {
    if current < 10_000 {
        Some(10_000)
    } else if current < 30_000 {
        Some(30_000)
    } else {
        None
    }
}

pub fn matching_commit_indexes(history: &CommitHistory, query: &str) -> Vec<usize> {
    matching_commit_indexes_with_options(history, query, crate::SearchOptions::default())
        .unwrap_or_default()
}

pub fn matching_commit_indexes_with_options(
    history: &CommitHistory,
    query: &str,
    options: crate::SearchOptions,
) -> Result<Vec<usize>, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let mut since: Option<&str> = None;
    let mut until: Option<&str> = None;
    let mut author_terms: Vec<&str> = Vec::new();
    let mut ref_terms: Vec<&str> = Vec::new();
    let mut merges_filter: Option<bool> = None;
    let mut free_tokens: Vec<&str> = Vec::new();

    for token in trimmed.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        if lower == "no-merges" || lower == "-merge" || lower == "is:no-merge" {
            merges_filter = Some(false);
        } else if lower == "merges" || lower == "is:merge" {
            merges_filter = Some(true);
        } else if let Some(rest) = token
            .strip_prefix("since:")
            .or_else(|| token.strip_prefix("after:"))
            .filter(|v| !v.is_empty())
        {
            since = Some(rest);
        } else if let Some(rest) = token
            .strip_prefix("until:")
            .or_else(|| token.strip_prefix("before:"))
            .filter(|v| !v.is_empty())
        {
            until = Some(rest);
        } else if let Some(rest) = token.strip_prefix("author:").filter(|v| !v.is_empty()) {
            author_terms.push(rest);
        } else if let Some(rest) = token
            .strip_prefix("ref:")
            .or_else(|| token.strip_prefix("branch:"))
            .filter(|v| !v.is_empty())
        {
            ref_terms.push(rest);
        } else {
            free_tokens.push(token);
        }
    }

    let free_query = free_tokens.join(" ");
    let parsed_free = crate::fuzzy::CompiledSearchQuery::compile(&free_query, options)?;
    let mut parsed_authors = Vec::with_capacity(author_terms.len());
    for term in &author_terms {
        if let Some(compiled) = crate::fuzzy::CompiledSearchQuery::compile(term, options)? {
            parsed_authors.push(compiled);
        }
    }
    let mut parsed_refs = Vec::with_capacity(ref_terms.len());
    for term in &ref_terms {
        if let Some(compiled) = crate::fuzzy::CompiledSearchQuery::compile(term, options)? {
            parsed_refs.push(compiled);
        }
    }
    let hex_query = free_query.to_ascii_lowercase();
    let hex_bytes = (!options.regex
        && !hex_query.is_empty()
        && hex_query.len() <= 40
        && hex_query.bytes().all(|b| b.is_ascii_hexdigit()))
    .then_some(hex_query.as_bytes());

    let matches = history
        .commits
        .iter()
        .enumerate()
        .filter_map(|(index, commit)| {
            if let Some(want_merges) = merges_filter {
                let is_merge = commit.parents.len() > 1;
                if is_merge != want_merges {
                    return None;
                }
            }
            if let Some(since_date) = since {
                let commit_date = commit
                    .authored_at
                    .get(..since_date.len())
                    .unwrap_or(commit.authored_at.as_str());
                if commit_date < since_date {
                    return None;
                }
            }
            if let Some(until_date) = until {
                let commit_date = commit
                    .authored_at
                    .get(..until_date.len())
                    .unwrap_or(commit.authored_at.as_str());
                if commit_date > until_date {
                    return None;
                }
            }
            for term in &parsed_authors {
                if !term.matches(commit.author_name()) && !term.matches(commit.author_email()) {
                    return None;
                }
            }
            for term in &parsed_refs {
                if !commit.refs.iter().any(|reference| term.matches(reference)) {
                    return None;
                }
            }
            let Some(free) = &parsed_free else {
                return Some(index);
            };
            let mut fields: smallvec::SmallVec<[&str; 8]> = smallvec::smallvec![
                commit.subject.as_str(),
                commit.author_name(),
                commit.author_email(),
            ];
            for reference in commit.refs.iter() {
                fields.push(reference.as_str());
            }
            let matches_text = free.matches_any_field(&fields);
            let matches_oid = hex_bytes.is_some_and(|hex| oid_contains(&commit.oid, hex));
            (matches_text || matches_oid).then_some(index)
        })
        .collect();
    Ok(matches)
}

fn oid_contains(oid: &[u8; 20], query: &[u8]) -> bool {
    if query.is_empty() || !query.iter().all(u8::is_ascii_hexdigit) {
        return false;
    }
    oid.iter()
        .flat_map(|byte| {
            [
                char::from(hex_digit(byte >> 4)),
                char::from(hex_digit(byte & 0xf)),
            ]
        })
        .zip(query.iter())
        .take_while(|(hex, query)| *hex as u8 == **query)
        .count()
        == query.len()
}

fn hex_digit(value: u8) -> u8 {
    if value < 10 {
        b'0' + value
    } else {
        b'a' + value - 10
    }
}
