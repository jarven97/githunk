use std::collections::HashSet;
use std::ops::Range;

use crate::model::{
    FilteredCommandPalette, FilteredEntry, FilteredGroup, PALETTE_MRU_LIMIT, PaletteCatalog,
    PaletteEntry, PaletteEntryScope, PaletteEntrySearchIndex, PaletteQueryMode,
    RECENTLY_USED_DISPLAY_LIMIT,
};

pub use githunk_util::search::{find_case_insensitive_substring, merge_ranges};

impl<A: Clone + 'static> PaletteCatalog<A> {
    pub fn filter(&self, raw_query: &str) -> FilteredCommandPalette<A> {
        self.filter_with_dynamic(raw_query, &[])
    }

    pub fn filter_with_dynamic(
        &self,
        raw_query: &str,
        dynamic_entries: &[PaletteEntry<A>],
    ) -> FilteredCommandPalette<A> {
        let (mode, term) = parse_query(raw_query);
        let tokens: Vec<String> = term
            .split_whitespace()
            .map(|token| token.to_lowercase())
            .filter(|token| !token.is_empty())
            .collect();

        if tokens.is_empty() && dynamic_entries.is_empty() {
            return self.build_unfiltered(mode);
        }

        let mut enabled_matches: Vec<(i32, usize, FilteredEntry<A>)> = Vec::new();
        let mut disabled_matches: Vec<(i32, usize, FilteredEntry<A>)> = Vec::new();
        let mut order = 0usize;

        for entry in dynamic_entries {
            order += 1;
            let mut item_entry = entry.clone();
            if item_entry.priority_bonus == 0 {
                item_entry.priority_bonus = 10_000;
            }
            let score = item_entry.priority_bonus;
            let disabled = item_entry.disabled;
            let item = FilteredEntry {
                entry: item_entry,
                label_highlights: Vec::new(),
            };
            if disabled {
                disabled_matches.push((score, order, item));
            } else {
                enabled_matches.push((score, order, item));
            }
        }

        for group in &self.groups {
            for entry in &group.items {
                if !mode_allows(mode, entry.scope) {
                    continue;
                }
                order += 1;
                if let Some((mut score, highlights)) = score_entry(entry, &tokens) {
                    if let Some(&rank) = self.mru_ranks.get(&entry.mru_key) {
                        score += (PALETTE_MRU_LIMIT.saturating_sub(rank) as i32) * 3;
                    }
                    score += entry.priority_bonus;
                    let disabled = entry.disabled;
                    let item = FilteredEntry {
                        entry: entry.clone(),
                        label_highlights: highlights,
                    };
                    if disabled {
                        disabled_matches.push((score, order, item));
                    } else {
                        enabled_matches.push((score, order, item));
                    }
                }
            }
        }

        for source in &self.lazy_sources {
            if !mode_allows(mode, source.scope()) {
                continue;
            }
            for (score, entry, highlights) in source.match_query(&tokens, &self.mru_ranks) {
                order += 1;
                let disabled = entry.disabled;
                let item = FilteredEntry {
                    entry,
                    label_highlights: highlights,
                };
                if disabled {
                    disabled_matches.push((score, order, item));
                } else {
                    enabled_matches.push((score, order, item));
                }
            }
        }

        enabled_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        disabled_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        let mut groups = Vec::new();
        if !enabled_matches.is_empty() {
            groups.push(FilteredGroup {
                key: "results".into(),
                label: None,
                items: enabled_matches
                    .into_iter()
                    .map(|(_, _, item)| item)
                    .collect(),
            });
        }
        if !disabled_matches.is_empty() {
            groups.push(FilteredGroup {
                key: "unavailable".into(),
                label: Some(
                    rust_i18n::t!("palette.group.unavailable")
                        .to_string()
                        .into(),
                ),
                items: disabled_matches
                    .into_iter()
                    .map(|(_, _, item)| item)
                    .collect(),
            });
        }

        FilteredCommandPalette::from_groups(mode, groups)
    }

    fn build_unfiltered(&self, mode: PaletteQueryMode) -> FilteredCommandPalette<A> {
        let mut groups = Vec::new();
        let mut recent_keys_used = HashSet::new();

        if !self.mru_ranks.is_empty() {
            let mut recent_candidates: Vec<(usize, PaletteEntry<A>)> = Vec::new();
            for group in &self.groups {
                for entry in &group.items {
                    if entry.disabled || !mode_allows(mode, entry.scope) {
                        continue;
                    }
                    if let Some(&rank) = self.mru_ranks.get(&entry.mru_key) {
                        recent_candidates.push((rank, entry.clone()));
                    }
                }
            }
            for source in &self.lazy_sources {
                if mode_allows(mode, source.scope()) {
                    recent_candidates.extend(source.mru_entries(&self.mru_ranks));
                }
            }
            recent_candidates.sort_by_key(|(rank, _)| *rank);
            let recent_items: Vec<FilteredEntry<A>> = recent_candidates
                .into_iter()
                .filter(|(_, entry)| recent_keys_used.insert(entry.mru_key.clone()))
                .take(RECENTLY_USED_DISPLAY_LIMIT)
                .map(|(_, entry)| FilteredEntry {
                    entry,
                    label_highlights: Vec::new(),
                })
                .collect();
            if !recent_items.is_empty() {
                groups.push(FilteredGroup {
                    key: "recent".into(),
                    label: Some(rust_i18n::t!("palette.group.recent").to_string().into()),
                    items: recent_items,
                });
            }
        }

        let mut disabled_items = Vec::new();
        for group in &self.groups {
            let mut enabled_items = Vec::new();
            for entry in &group.items {
                if !mode_allows(mode, entry.scope) {
                    continue;
                }
                if entry.disabled {
                    disabled_items.push(FilteredEntry {
                        entry: entry.clone(),
                        label_highlights: Vec::new(),
                    });
                } else if !recent_keys_used.contains(&entry.mru_key) {
                    enabled_items.push(FilteredEntry {
                        entry: entry.clone(),
                        label_highlights: Vec::new(),
                    });
                }
            }
            if !enabled_items.is_empty() {
                groups.push(FilteredGroup {
                    key: group.id.clone(),
                    label: Some(group.label.clone()),
                    items: enabled_items,
                });
            }
        }

        for source in &self.lazy_sources {
            if !mode_allows(mode, source.scope()) {
                continue;
            }
            if let Some((label, enabled, disabled)) = source.unfiltered_group(&recent_keys_used) {
                for entry in disabled {
                    disabled_items.push(FilteredEntry {
                        entry,
                        label_highlights: Vec::new(),
                    });
                }
                if !enabled.is_empty() {
                    groups.push(FilteredGroup {
                        key: source.group_id(),
                        label: Some(label),
                        items: enabled
                            .into_iter()
                            .map(|entry| FilteredEntry {
                                entry,
                                label_highlights: Vec::new(),
                            })
                            .collect(),
                    });
                }
            }
        }

        if !disabled_items.is_empty() {
            groups.push(FilteredGroup {
                key: "unavailable".into(),
                label: Some(
                    rust_i18n::t!("palette.group.unavailable")
                        .to_string()
                        .into(),
                ),
                items: disabled_items,
            });
        }

        FilteredCommandPalette::from_groups(mode, groups)
    }
}

pub fn parse_query(raw: &str) -> (PaletteQueryMode, &str) {
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix('>') {
        (PaletteQueryMode::CommandsOnly, rest.trim())
    } else {
        (PaletteQueryMode::FilesOnly, trimmed.trim())
    }
}

fn mode_allows(mode: PaletteQueryMode, scope: PaletteEntryScope) -> bool {
    match mode {
        PaletteQueryMode::CommandsOnly => scope == PaletteEntryScope::Command,
        PaletteQueryMode::FilesOnly => scope == PaletteEntryScope::File,
    }
}

pub fn score_entry<A>(
    entry: &PaletteEntry<A>,
    tokens: &[String],
) -> Option<(i32, Vec<Range<usize>>)> {
    let label_str = entry.label.as_ref();
    let fallback_search;
    let search = match entry.search.as_deref() {
        Some(search) => search,
        None => {
            fallback_search = PaletteEntrySearchIndex::new(
                entry.category.as_ref(),
                label_str,
                entry.detail.as_deref(),
                &[],
            );
            &fallback_search
        }
    };

    let mut total_score = 0i32;
    let mut highlights = Vec::new();

    for token in tokens {
        let mut best_token_score = 0i32;
        let mut token_highlights: Vec<Range<usize>> = Vec::new();

        if search.label_lower == *token {
            best_token_score = 220;
            token_highlights.push(0..label_str.len());
        } else if let Some(range) = find_case_insensitive_substring(label_str, token) {
            let is_prefix = range.start == 0;
            let is_word_boundary = is_prefix
                || label_str[..range.start]
                    .chars()
                    .next_back()
                    .is_some_and(is_word_separator);
            best_token_score = if is_prefix {
                160
            } else if is_word_boundary {
                125
            } else {
                95
            };
            token_highlights = vec![range];
        } else if let Some((fuzzy_score, ranges)) = fuzzy_match_with_ranges(label_str, token) {
            best_token_score = fuzzy_score;
            token_highlights = ranges;
        }

        if search.category_lower == *token {
            best_token_score = best_token_score.max(92);
        } else if search.category_lower.starts_with(token.as_str()) {
            best_token_score = best_token_score.max(78);
        } else if search.full_lower.contains(token.as_str()) {
            best_token_score = best_token_score.max(88);
        }

        for kw in &search.keyword_lowers {
            let kw_score = if kw == token {
                85
            } else if kw.starts_with(token.as_str()) {
                70
            } else if kw.contains(token.as_str()) {
                55
            } else if let Some(fuzzy_score) = fuzzy_match_score(kw, token) {
                (fuzzy_score - 15).max(15)
            } else {
                0
            };
            best_token_score = best_token_score.max(kw_score);
        }

        if let Some(detail) = &search.detail_lower {
            if detail.contains(token.as_str()) {
                best_token_score = best_token_score.max(48);
            } else if let Some(fuzzy_score) = fuzzy_match_score(detail, token) {
                best_token_score = best_token_score.max((fuzzy_score - 20).max(12));
            }
        }

        if best_token_score == 0 {
            return None;
        }
        total_score += best_token_score;
        highlights.extend(token_highlights);
    }

    Some((total_score, merge_ranges(highlights)))
}

pub fn highlights_for_label(label: &str, tokens: &[String]) -> Vec<Range<usize>> {
    let mut highlights = Vec::new();
    for token in tokens {
        if let Some(range) = find_case_insensitive_substring(label, token) {
            highlights.push(range);
        } else if let Some((_, ranges)) = fuzzy_match_with_ranges(label, token) {
            highlights.extend(ranges);
        }
    }
    merge_ranges(highlights)
}

pub fn is_word_separator(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '/' | '-' | '_' | ':' | '.' | '(' | ')' | '：')
}

pub fn fuzzy_match_score(haystack: &str, needle_lower: &str) -> Option<i32> {
    fuzzy_match_with_ranges(haystack, needle_lower).map(|(score, _)| score)
}

pub fn fuzzy_match_with_ranges(
    haystack: &str,
    needle_lower: &str,
) -> Option<(i32, Vec<Range<usize>>)> {
    if needle_lower.chars().count() < 2 {
        return None;
    }
    let (raw_score, ranges) =
        githunk_util::search::fuzzy_match_score_and_ranges(haystack, needle_lower)?;
    let normalized_score = (20 + raw_score / 4).clamp(18, 75);
    Some((normalized_score, ranges))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(
        label: &str,
        category: &str,
        detail: Option<&str>,
        keywords: &[&str],
    ) -> PaletteEntry<()> {
        let mut entry = PaletteEntry::new(
            "id",
            PaletteEntryScope::Command,
            category.to_owned(),
            label.to_owned(),
            gpui_kit::assets::IconName::Search,
            (),
        );
        entry.detail = detail.map(|s| s.to_owned().into());
        entry.search = Some(std::sync::Arc::new(PaletteEntrySearchIndex::new(
            category, label, detail, keywords,
        )));
        entry
    }

    #[test]
    fn parse_query_distinguishes_commands_and_files() {
        assert_eq!(
            parse_query(">commit"),
            (PaletteQueryMode::CommandsOnly, "commit")
        );
        assert_eq!(
            parse_query("  >  stash push "),
            (PaletteQueryMode::CommandsOnly, "stash push")
        );
        assert_eq!(
            parse_query("src/main.rs"),
            (PaletteQueryMode::FilesOnly, "src/main.rs")
        );
        assert_eq!(parse_query(""), (PaletteQueryMode::FilesOnly, ""));
    }

    #[test]
    fn score_entry_ranks_exact_over_prefix_over_boundary_over_substring() {
        let exact = make_entry("Push", "Git", None, &[]);
        let prefix = make_entry("Push Force", "Git", None, &[]);
        let boundary = make_entry("Git: Push", "Git", None, &[]);
        let substring = make_entry("RePush", "Git", None, &[]);

        let tokens = vec!["push".to_owned()];
        let s_exact = score_entry(&exact, &tokens).unwrap().0;
        let s_prefix = score_entry(&prefix, &tokens).unwrap().0;
        let s_boundary = score_entry(&boundary, &tokens).unwrap().0;
        let s_sub = score_entry(&substring, &tokens).unwrap().0;

        assert!(s_exact > s_prefix);
        assert!(s_prefix > s_boundary);
        assert!(s_boundary > s_sub);
        assert!(score_entry(&exact, &["nonexistent".to_owned()]).is_none());
    }

    #[test]
    fn fuzzy_match_rejects_single_char_and_merges_highlights() {
        assert!(fuzzy_match_with_ranges("Switch Branch", "s").is_none());
        let ranges = highlights_for_label("Git: Commit Changes", &["com".into(), "chg".into()]);
        assert!(!ranges.is_empty());
        assert!(is_word_separator('/'));
        assert!(is_word_separator(':'));
        assert!(!is_word_separator('a'));
    }
}
