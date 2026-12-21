use super::*;
use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::SharedString;
use gpui_kit::assets::IconName as AssetIconName;

impl CommandPaletteCatalog {
    pub fn filter(&self, raw_query: &str) -> FilteredCommandPalette {
        self.filter_with_dynamic(raw_query, &[])
    }

    pub fn filter_with_dynamic(
        &self,
        raw_query: &str,
        dynamic_commands: &[PluginCommandItem],
    ) -> FilteredCommandPalette {
        let (mode, term) = parse_query(raw_query);
        let tokens: Vec<String> = term
            .split_whitespace()
            .map(|token| token.to_lowercase())
            .filter(|token| !token.is_empty())
            .collect();

        if tokens.is_empty() && dynamic_commands.is_empty() {
            return self.build_unfiltered(mode);
        }

        let mut enabled_matches: Vec<(i32, usize, FilteredEntry)> = Vec::new();
        let mut disabled_matches: Vec<(i32, usize, FilteredEntry)> = Vec::new();
        let mut order = 0usize;

        for cmd in dynamic_commands {
            order += 1;
            let action = CommandPaletteAction::PluginCommand(cmd.id.clone());
            let entry = PaletteEntry {
                mru_key: action.mru_key(),
                kind: PaletteEntryKind::Command,
                category: cmd.category.clone().into(),
                label: cmd.label.clone().into(),
                detail: cmd.detail.clone().map(Into::into),
                shortcut: None,
                icon: cmd.icon,
                icon_path: cmd.icon_path.clone().map(Into::into),
                search: None,
                checked: false,
                disabled: cmd.disabled,
                async_keep_open: cmd.async_keep_open,
                priority_bonus: 10_000,
                action,
            };
            let item = FilteredEntry {
                entry,
                label_highlights: Vec::new(),
            };
            if cmd.disabled {
                disabled_matches.push((10_000, order, item));
            } else {
                enabled_matches.push((10_000, order, item));
            }
        }

        for group in &self.groups {
            for entry in &group.items {
                if !mode_allows(mode, entry.kind) {
                    continue;
                }
                order += 1;
                if let Some((mut score, highlights)) = score_entry(entry, &tokens) {
                    if let Some(&rank) = self.mru_ranks.get(&entry.mru_key) {
                        score += (COMMAND_PALETTE_MRU_LIMIT.saturating_sub(rank) as i32) * 3;
                    }
                    score += entry.priority_bonus;
                    let item = FilteredEntry {
                        entry: entry.clone(),
                        label_highlights: highlights,
                    };
                    if entry.disabled {
                        disabled_matches.push((score, order, item));
                    } else {
                        enabled_matches.push((score, order, item));
                    }
                }
            }
        }

        if mode_allows(mode, PaletteEntryKind::Branch)
            && let Some(branch_catalog) = &self.branches
        {
            let mut branch_enabled: Vec<(i32, usize, &str)> = Vec::new();
            let mut branch_disabled: Vec<(i32, usize, &str)> = Vec::new();
            for branch in &branch_catalog.branches {
                order += 1;
                if let Some(mut score) = branch_catalog.score_branch(branch, &tokens) {
                    if let Some(&rank) = self.branch_mru_ranks.get(branch.as_str()) {
                        score += (COMMAND_PALETTE_MRU_LIMIT.saturating_sub(rank) as i32) * 3;
                    }
                    let is_disabled =
                        branch_catalog.repo_busy || branch == &branch_catalog.current_branch;
                    if is_disabled {
                        branch_disabled.push((score, order, branch.as_str()));
                    } else {
                        branch_enabled.push((score, order, branch.as_str()));
                    }
                }
            }
            branch_enabled.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            for (score, ord, branch) in branch_enabled {
                let entry = branch_catalog.make_entry(branch);
                let highlights =
                    LazyBranchCatalog::highlights_for_label(entry.label.as_ref(), &tokens);
                enabled_matches.push((
                    score,
                    ord,
                    FilteredEntry {
                        entry,
                        label_highlights: highlights,
                    },
                ));
            }
            branch_disabled.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            for (score, ord, branch) in branch_disabled {
                let entry = branch_catalog.make_entry(branch);
                let highlights =
                    LazyBranchCatalog::highlights_for_label(entry.label.as_ref(), &tokens);
                disabled_matches.push((
                    score,
                    ord,
                    FilteredEntry {
                        entry,
                        label_highlights: highlights,
                    },
                ));
            }
            if LazyBranchCatalog::has_solo_intent(&tokens) {
                let mut solo_matches: Vec<(i32, usize, &str)> = Vec::new();
                for branch in &branch_catalog.branches {
                    order += 1;
                    if let Some(score) = branch_catalog.score_solo_branch(branch, &tokens) {
                        solo_matches.push((score, order, branch.as_str()));
                    }
                }
                solo_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                for (score, ord, branch) in solo_matches {
                    let entry = branch_catalog.make_solo_entry(branch);
                    let highlights =
                        LazyBranchCatalog::highlights_for_label(entry.label.as_ref(), &tokens);
                    let item = FilteredEntry {
                        entry,
                        label_highlights: highlights,
                    };
                    if branch_catalog.repo_busy {
                        disabled_matches.push((score, ord, item));
                    } else {
                        enabled_matches.push((score, ord, item));
                    }
                }
            }
        }

        if mode_allows(mode, PaletteEntryKind::WorkspaceFile)
            && let Some(file_catalog) = &self.files
        {
            let mut file_matches: Vec<(i32, usize, &IndexedWorkspaceFile)> = Vec::new();
            for file in &file_catalog.indexed {
                order += 1;
                if let Some(mut score) = file_catalog.score_file(file, &tokens) {
                    if !self.file_mru_ranks.is_empty()
                        && let Some(&rank) = self.file_mru_ranks.get(file.rel.as_str())
                    {
                        score += (COMMAND_PALETTE_MRU_LIMIT.saturating_sub(rank) as i32) * 3;
                    }
                    file_matches.push((score, order, file));
                }
            }
            file_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            for (score, ord, file) in file_matches {
                let entry = file_catalog.make_entry(file);
                let highlights =
                    LazyBranchCatalog::highlights_for_label(entry.label.as_ref(), &tokens);
                enabled_matches.push((
                    score,
                    ord,
                    FilteredEntry {
                        entry,
                        label_highlights: highlights,
                    },
                ));
            }
        }

        enabled_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        disabled_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        let mut groups = Vec::new();
        if !enabled_matches.is_empty() {
            groups.push(FilteredGroup {
                label: None,
                items: enabled_matches
                    .into_iter()
                    .map(|(_, _, item)| item)
                    .collect(),
            });
        }
        if !disabled_matches.is_empty() {
            groups.push(FilteredGroup {
                label: Some(
                    crate::t!("command_palette.group.unavailable")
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

    fn build_unfiltered(&self, mode: PaletteQueryMode) -> FilteredCommandPalette {
        let mut groups = Vec::new();
        let mut recent_keys_used = HashSet::new();

        if !self.mru_ranks.is_empty() {
            let mut recent_candidates: Vec<(usize, PaletteEntry)> = Vec::new();
            for group in &self.groups {
                for entry in &group.items {
                    if entry.disabled || !mode_allows(mode, entry.kind) {
                        continue;
                    }
                    if let Some(&rank) = self.mru_ranks.get(&entry.mru_key) {
                        recent_candidates.push((rank, entry.clone()));
                    }
                }
            }
            if mode_allows(mode, PaletteEntryKind::Branch)
                && let Some(branch_catalog) = &self.branches
                && !branch_catalog.repo_busy
            {
                for (key, &rank) in &self.mru_ranks {
                    if let Some(branch_name) = key.strip_prefix("branch:")
                        && branch_name != branch_catalog.current_branch
                        && branch_catalog.branches.iter().any(|b| b == branch_name)
                    {
                        recent_candidates.push((rank, branch_catalog.make_entry(branch_name)));
                    }
                }
            }
            if mode_allows(mode, PaletteEntryKind::WorkspaceFile)
                && let Some(file_catalog) = &self.files
            {
                for (rel_path, &rank) in &self.file_mru_ranks {
                    if let Some(file) = file_catalog.indexed.iter().find(|f| f.rel == *rel_path) {
                        recent_candidates.push((rank, file_catalog.make_entry(file)));
                    }
                }
            }
            recent_candidates.sort_by_key(|(rank, _)| *rank);
            let recent_items: Vec<FilteredEntry> = recent_candidates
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
                    label: Some(crate::t!("command_palette.group.recent").to_string().into()),
                    items: recent_items,
                });
            }
        }

        let mut disabled_items = Vec::new();
        for group in &self.groups {
            let mut enabled_items = Vec::new();
            for entry in &group.items {
                if !mode_allows(mode, entry.kind) {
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
                    label: Some(group.label.clone()),
                    items: enabled_items,
                });
            }
        }

        if mode_allows(mode, PaletteEntryKind::Branch)
            && let Some(branch_catalog) = &self.branches
        {
            let mut enabled_items = Vec::new();
            for branch in &branch_catalog.branches {
                let is_current = branch == &branch_catalog.current_branch;
                let is_disabled = branch_catalog.repo_busy || is_current;
                if is_disabled {
                    disabled_items.push(FilteredEntry {
                        entry: branch_catalog.make_entry(branch),
                        label_highlights: Vec::new(),
                    });
                } else {
                    let mru_key = format!("branch:{branch}");
                    if !recent_keys_used.contains(&mru_key) {
                        enabled_items.push(FilteredEntry {
                            entry: branch_catalog.make_entry(branch),
                            label_highlights: Vec::new(),
                        });
                    }
                }
            }
            if !enabled_items.is_empty() {
                groups.push(FilteredGroup {
                    label: Some(branch_catalog.group_label.clone()),
                    items: enabled_items,
                });
            }
        }

        if mode_allows(mode, PaletteEntryKind::WorkspaceFile)
            && let Some(file_catalog) = &self.files
        {
            let mut file_items = Vec::new();
            for file in &file_catalog.indexed {
                if !self.file_mru_ranks.contains_key(file.rel.as_str())
                    || !recent_keys_used.contains(&format!("file:{}", file.rel))
                {
                    file_items.push(FilteredEntry {
                        entry: file_catalog.make_entry(file),
                        label_highlights: Vec::new(),
                    });
                }
            }
            if !file_items.is_empty() {
                groups.push(FilteredGroup {
                    label: Some(file_catalog.group_label.clone()),
                    items: file_items,
                });
            }
        }

        if !disabled_items.is_empty() {
            groups.push(FilteredGroup {
                label: Some(
                    crate::t!("command_palette.group.unavailable")
                        .to_string()
                        .into(),
                ),
                items: disabled_items,
            });
        }

        FilteredCommandPalette::from_groups(mode, groups)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn entry(
    kind: PaletteEntryKind,
    category: SharedString,
    label: String,
    detail: Option<String>,
    shortcut: Option<SharedString>,
    icon: AssetIconName,
    kws: &[&str],
    checked: bool,
    disabled: bool,
    action: CommandPaletteAction,
) -> PaletteEntry {
    let search = Arc::new(PaletteEntrySearchIndex::new(
        category.as_ref(),
        label.as_str(),
        detail.as_deref(),
        kws,
    ));
    PaletteEntry {
        mru_key: action.mru_key(),
        kind,
        category,
        label: label.into(),
        detail: detail.map(Into::into),
        shortcut,
        icon,
        icon_path: None,
        search: Some(search),
        checked,
        disabled,
        async_keep_open: false,
        priority_bonus: 0,
        action,
    }
}

pub(super) fn shorten_path_for_display(path: &std::path::Path) -> String {
    let full = path.display().to_string();
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home).display().to_string();
        if let Some(stripped) = full.strip_prefix(&home) {
            return format!("~{stripped}");
        }
    }
    full
}

fn parse_query(raw: &str) -> (PaletteQueryMode, &str) {
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix('>') {
        (PaletteQueryMode::CommandsOnly, rest.trim())
    } else {
        (PaletteQueryMode::FilesOnly, trimmed.trim())
    }
}

fn mode_allows(mode: PaletteQueryMode, kind: PaletteEntryKind) -> bool {
    match mode {
        PaletteQueryMode::CommandsOnly => kind != PaletteEntryKind::WorkspaceFile,
        PaletteQueryMode::FilesOnly => kind == PaletteEntryKind::WorkspaceFile,
    }
}

fn score_entry(entry: &PaletteEntry, tokens: &[String]) -> Option<(i32, Vec<Range<usize>>)> {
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

pub(super) fn is_word_separator(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '/' | '-' | '_' | ':' | '.' | '(' | ')' | '：')
}

pub(super) fn find_case_insensitive_substring(
    haystack: &str,
    needle_lower: &str,
) -> Option<Range<usize>> {
    if needle_lower.is_empty() {
        return None;
    }
    if haystack.is_ascii() {
        if !needle_lower.is_ascii() {
            return None;
        }
        let hay = haystack.as_bytes();
        let needle = needle_lower.as_bytes();
        if needle.len() > hay.len() {
            return None;
        }
        return hay
            .windows(needle.len())
            .position(|window| window.eq_ignore_ascii_case(needle))
            .map(|start| start..start + needle.len());
    }
    let needle_chars: Vec<char> = needle_lower.chars().collect();
    let hay_chars: Vec<(usize, char)> = haystack
        .char_indices()
        .map(|(idx, ch)| (idx, ch.to_lowercase().next().unwrap_or(ch)))
        .collect();
    if needle_chars.len() > hay_chars.len() {
        return None;
    }
    for start in 0..=(hay_chars.len() - needle_chars.len()) {
        if hay_chars[start..start + needle_chars.len()]
            .iter()
            .zip(&needle_chars)
            .all(|((_, h), n)| h == n)
        {
            let byte_start = hay_chars[start].0;
            let last_idx = start + needle_chars.len() - 1;
            let byte_end = hay_chars[last_idx].0
                + haystack[hay_chars[last_idx].0..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8);
            return Some(byte_start..byte_end);
        }
    }
    None
}

pub(super) fn fuzzy_match_score(haystack: &str, needle_lower: &str) -> Option<i32> {
    fuzzy_match_with_ranges(haystack, needle_lower).map(|(score, _)| score)
}

pub(super) fn fuzzy_match_with_ranges(
    haystack: &str,
    needle_lower: &str,
) -> Option<(i32, Vec<Range<usize>>)> {
    if needle_lower.chars().count() < 2 {
        return None;
    }
    let (raw_score, ranges) = githunk_core::fuzzy_match_score_and_ranges(haystack, needle_lower)?;
    let normalized_score = (20 + raw_score / 4).clamp(18, 75);
    Some((normalized_score, ranges))
}

pub(super) fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    if ranges.len() <= 1 {
        return ranges;
    }
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
            continue;
        }
        merged.push(range);
    }
    merged
}
