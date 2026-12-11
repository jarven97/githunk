use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{
    DiffDecoration, DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
    DiffSpanHighlight,
};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable, Icon, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, ClickEvent, Entity, Window, div, px};
use regex::RegexBuilder;

/// Rough half-window of visible lines used to avoid scrolling when the target
/// match is already near the user's current view (matching VS Code's Cmd/Ctrl+D
/// behavior instead of pinning the active line to the top edge).
const VISIBLE_LINE_WINDOW_MARGIN: usize = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiffSearchOptions {
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
    pub(crate) regex: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiffSearchMatch {
    pub(crate) position: DiffLinePosition,
    pub(crate) span: Range<usize>,
}

/// Cached per-side source lines extracted from the full patch so Split mode
/// can search and highlight Left (`Original`) and Right (`Modified`) completely
/// independently without cross-contaminating unchanged context lines.
#[derive(Clone, Debug, Default)]
pub(crate) struct SideLinesCache {
    pub(crate) original: Vec<(DiffLinePosition, String)>,
    pub(crate) modified: Vec<(DiffLinePosition, String)>,
}

impl SideLinesCache {
    pub(crate) fn from_patch(patch: &str, files: &[DiffFile]) -> Self {
        let mut cache = Self::default();
        if patch.is_empty() || files.is_empty() {
            return cache;
        }

        let mut file_sections: Vec<&str> = Vec::new();
        let mut current_start: Option<usize> = None;
        let mut offset = 0usize;
        for line in patch.split_inclusive('\n') {
            if line.starts_with("diff --git ") {
                if let Some(start) = current_start {
                    file_sections.push(&patch[start..offset]);
                }
                current_start = Some(offset);
            }
            offset += line.len();
        }
        if let Some(start) = current_start {
            file_sections.push(&patch[start..]);
        } else {
            file_sections.push(patch);
        }

        for (file_ix, section) in file_sections.into_iter().enumerate() {
            let Some(file) = files.get(file_ix) else {
                break;
            };
            let path = file.path().clone();
            let mut old_line = 0usize;
            let mut new_line = 0usize;
            let mut in_hunk = false;

            for raw_line in section.lines() {
                let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
                if let Some((o_start, n_start)) = parse_hunk_header_starts(line) {
                    old_line = o_start;
                    new_line = n_start;
                    in_hunk = true;
                    continue;
                }
                if !in_hunk {
                    continue;
                }
                if let Some(content) = line.strip_prefix(' ') {
                    if old_line > 0 {
                        cache.original.push((
                            DiffLinePosition::new(path.clone(), DiffSide::Original, old_line),
                            content.to_owned(),
                        ));
                        old_line += 1;
                    }
                    if new_line > 0 {
                        cache.modified.push((
                            DiffLinePosition::new(path.clone(), DiffSide::Modified, new_line),
                            content.to_owned(),
                        ));
                        new_line += 1;
                    }
                } else if let Some(content) = line.strip_prefix('-') {
                    if old_line > 0 {
                        cache.original.push((
                            DiffLinePosition::new(path.clone(), DiffSide::Original, old_line),
                            content.to_owned(),
                        ));
                        old_line += 1;
                    }
                } else if let Some(content) = line.strip_prefix('+') {
                    if new_line > 0 {
                        cache.modified.push((
                            DiffLinePosition::new(path.clone(), DiffSide::Modified, new_line),
                            content.to_owned(),
                        ));
                        new_line += 1;
                    }
                } else if line.starts_with('\\') {
                    // "\ No newline at end of file" — ignore.
                }
            }
        }

        cache
    }

    fn lines_for_side(&self, side: DiffSide) -> &[(DiffLinePosition, String)] {
        match side {
            DiffSide::Original => &self.original,
            DiffSide::Modified => &self.modified,
        }
    }
}

fn parse_hunk_header_starts(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let end = rest.find(" @@")?;
    let header = &rest[..end];
    let (old_part, new_part) = header.split_once(" +")?;
    let old_start = old_part.split(',').next()?.parse::<usize>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<usize>().ok()?;
    Some((old_start, new_start))
}

#[derive(Default)]
pub(crate) struct DiffSearchState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) options: DiffSearchOptions,
    /// Active side for Split mode search & navigation (`Original` = Left, `Modified` = Right).
    pub(crate) search_side: Option<DiffSide>,
    pub(crate) last_mode: DiffMode,
    pub(crate) matches: Vec<DiffSearchMatch>,
    pub(crate) active_index: Option<usize>,
    pub(crate) regex_error: Option<String>,
    /// Selection match & `Cmd/Ctrl+D` state (scoped to `selection_side` in Split mode).
    pub(crate) selection_term: String,
    pub(crate) selection_side: Option<DiffSide>,
    pub(crate) selection_matches: Vec<DiffSearchMatch>,
    pub(crate) multi_selected: Vec<usize>,
    pub(crate) multi_cursor: Option<usize>,
    /// Last pointer text position in the diff (gives exact side, line & byte offset).
    pub(crate) last_pointer_pos: Option<(DiffLinePosition, usize)>,
    /// Approximate line currently anchored in the user's viewport to avoid
    /// unnecessary scroll jumps when `Cmd/Ctrl+D` hits a nearby visible line.
    pub(crate) viewport_anchor_line: Option<usize>,
    pub(crate) file_fingerprint: u64,
    pub(crate) side_lines: SideLinesCache,
}

impl DiffSearchState {
    pub(crate) fn effective_search_side(&self) -> DiffSide {
        self.search_side.unwrap_or(DiffSide::Modified)
    }

    pub(crate) fn record_pointer_position(&mut self, pos: DiffLinePosition, offset: usize) {
        self.viewport_anchor_line = Some(pos.line());
        self.last_pointer_pos = Some((pos, offset));
    }

    pub(crate) fn record_clicked_position(&mut self, pos: DiffLinePosition, mode: DiffMode) {
        self.viewport_anchor_line = Some(pos.line());
        let side = pos.side();
        self.last_pointer_pos = Some((pos, 0));
        if mode == DiffMode::Split {
            self.search_side = Some(side);
        }
    }

    pub(crate) fn sync_for_files(
        &mut self,
        fingerprint: u64,
        mode: DiffMode,
        patch: Option<&str>,
        files: &[DiffFile],
    ) {
        let files_changed = self.file_fingerprint != fingerprint;
        let mode_changed = self.last_mode != mode;

        if files_changed {
            self.file_fingerprint = fingerprint;
            self.last_mode = mode;
            self.side_lines = patch
                .map(|p| SideLinesCache::from_patch(p, files))
                .unwrap_or_default();
            self.selection_term.clear();
            self.selection_side = None;
            self.selection_matches.clear();
            self.multi_selected.clear();
            self.multi_cursor = None;
            self.last_pointer_pos = None;
            self.viewport_anchor_line = None;
            if self.open && !self.query.is_empty() {
                self.recompute_search(mode, files);
            } else {
                self.matches.clear();
                self.active_index = None;
                self.regex_error = None;
            }
        } else if mode_changed {
            self.last_mode = mode;
            if self.open && !self.query.is_empty() {
                self.recompute_search(mode, files);
            }
            if !self.selection_term.is_empty() {
                let side_filter = (mode == DiffMode::Split).then(|| {
                    self.selection_side
                        .unwrap_or_else(|| self.effective_search_side())
                });
                self.selection_matches = find_selection_matches(
                    files,
                    &self.side_lines,
                    &self.selection_term,
                    side_filter,
                );
                self.multi_selected.clear();
                self.multi_cursor = None;
            }
        }
    }

    pub(crate) fn recompute_search(&mut self, mode: DiffMode, files: &[DiffFile]) {
        if self.query.is_empty() {
            self.matches.clear();
            self.active_index = None;
            self.regex_error = None;
            return;
        }
        let side_filter = (mode == DiffMode::Split).then(|| self.effective_search_side());
        let (matches, regex_error) =
            find_matches(files, &self.side_lines, &self.query, self.options, side_filter);
        self.matches = matches;
        self.regex_error = regex_error;
        self.active_index = if self.matches.is_empty() {
            None
        } else {
            Some(
                self.active_index
                    .unwrap_or(0)
                    .min(self.matches.len().saturating_sub(1)),
            )
        };
    }

    pub(crate) fn active_match_position(&self) -> Option<DiffLinePosition> {
        self.active_index
            .and_then(|ix| self.matches.get(ix))
            .map(|m| m.position.clone())
    }

    pub(crate) fn step_search(&mut self, forward: bool) -> Option<DiffLinePosition> {
        if self.matches.is_empty() {
            self.active_index = None;
            return None;
        }
        let len = self.matches.len();
        let next = match self.active_index {
            Some(ix) if forward => (ix + 1) % len,
            Some(ix) => (ix + len - 1) % len,
            None if forward => 0,
            None => len - 1,
        };
        self.active_index = Some(next);
        Some(self.matches[next].position.clone())
    }

    pub(crate) fn sync_selection_text(
        &mut self,
        selected: &str,
        selected_side_hint: Option<DiffSide>,
        mode: DiffMode,
        files: &[DiffFile],
    ) -> bool {
        let normalized = normalize_selection_term(selected);
        match normalized {
            Some(term) => {
                let target_side = if mode == DiffMode::Split {
                    selected_side_hint
                        .or_else(|| self.last_pointer_pos.as_ref().map(|(p, _)| p.side()))
                        .or(self.selection_side)
                        .or(self.search_side)
                        .or(Some(DiffSide::Modified))
                } else {
                    None
                };
                if self.selection_term == term && self.selection_side == target_side {
                    return false;
                }
                self.selection_term = term.to_owned();
                self.selection_side = target_side;
                self.selection_matches =
                    find_selection_matches(files, &self.side_lines, &self.selection_term, target_side);
                self.multi_selected.clear();
                self.multi_cursor = None;
                true
            }
            None => {
                if !self.multi_selected.is_empty() {
                    return false;
                }
                if self.selection_term.is_empty() {
                    return false;
                }
                self.selection_term.clear();
                self.selection_side = None;
                self.selection_matches.clear();
                true
            }
        }
    }

    /// VS Code-style `Cmd/Ctrl+D`:
    /// - Anchors on the occurrence the user actually selected (using the pointer
    ///   line/offset) so the first press adds the *next* occurrence instead of
    ///   jumping back to line 1.
    /// - Returns `Some(pos)` ONLY when the newly selected occurrence is far
    ///   enough from the current viewport anchor that scrolling is needed, so
    ///   already-visible lines stay in place instead of snapping to the top.
    pub(crate) fn select_next_occurrence(
        &mut self,
        selected_now: &str,
        selected_side_hint: Option<DiffSide>,
        mode: DiffMode,
        files: &[DiffFile],
    ) -> (bool, Option<DiffLinePosition>) {
        let target_side = if mode == DiffMode::Split {
            selected_side_hint
                .or_else(|| self.last_pointer_pos.as_ref().map(|(p, _)| p.side()))
                .or(self.selection_side)
                .or(self.search_side)
                .or(Some(DiffSide::Modified))
        } else {
            None
        };

        if let Some(term) = normalize_selection_term(selected_now)
            && (term != self.selection_term || self.selection_side != target_side)
        {
            self.selection_term = term.to_owned();
            self.selection_side = target_side;
            self.selection_matches =
                find_selection_matches(files, &self.side_lines, &self.selection_term, target_side);
            self.multi_selected.clear();
            self.multi_cursor = None;
        }

        if self.selection_term.is_empty() && !self.query.is_empty() {
            self.selection_term = self.query.clone();
            self.selection_side = target_side;
            self.selection_matches =
                find_selection_matches(files, &self.side_lines, &self.selection_term, target_side);
            self.multi_selected.clear();
            self.multi_cursor = None;
        }

        let len = self.selection_matches.len();
        if len == 0 {
            return (false, None);
        }

        let next_ix = match self.multi_cursor {
            Some(cursor) => (cursor + 1) % len,
            None => {
                // First Cmd/Ctrl+D press: locate the occurrence the user already
                // selected and include it, then advance to the next occurrence!
                if let Some(anchor_ix) = self.find_anchor_occurrence_index() {
                    self.multi_selected.push(anchor_ix);
                    self.viewport_anchor_line = Some(self.selection_matches[anchor_ix].position.line());
                    if len > 1 {
                        (anchor_ix + 1) % len
                    } else {
                        anchor_ix
                    }
                } else {
                    0
                }
            }
        };

        if !self.multi_selected.contains(&next_ix) {
            self.multi_selected.push(next_ix);
        }
        self.multi_cursor = Some(next_ix);

        let target_pos = self.selection_matches[next_ix].position.clone();
        let should_scroll = self.should_scroll_to_line(target_pos.line());
        if should_scroll {
            self.viewport_anchor_line = Some(target_pos.line());
            (true, Some(target_pos))
        } else {
            (true, None)
        }
    }

    fn find_anchor_occurrence_index(&self) -> Option<usize> {
        let (pos, offset) = self.last_pointer_pos.as_ref()?;
        // 1. Exact line + span containing or nearest to pointer offset.
        let mut best: Option<(usize, usize)> = None;
        for (ix, m) in self.selection_matches.iter().enumerate() {
            if m.position.path() == pos.path()
                && m.position.line() == pos.line()
                && (self.selection_side.is_none() || m.position.side() == pos.side())
            {
                let dist = if *offset >= m.span.start && *offset <= m.span.end {
                    0
                } else if *offset < m.span.start {
                    m.span.start - *offset
                } else {
                    *offset - m.span.end
                };
                if best.is_none_or(|(_, best_dist)| dist < best_dist) {
                    best = Some((ix, dist));
                }
            }
        }
        best.map(|(ix, _)| ix)
    }

    pub(crate) fn should_scroll_to_line(&self, target_line: usize) -> bool {
        match self.viewport_anchor_line {
            Some(anchor) => target_line.abs_diff(anchor) > VISIBLE_LINE_WINDOW_MARGIN,
            None => false,
        }
    }

    pub(crate) fn clear_multi_selection(&mut self) -> bool {
        if self.multi_selected.is_empty() && self.multi_cursor.is_none() {
            return false;
        }
        self.multi_selected.clear();
        self.multi_cursor = None;
        true
    }

    pub(crate) fn has_multi_selection(&self) -> bool {
        !self.multi_selected.is_empty()
    }

    pub(crate) fn build_highlights(
        &self,
        colors: ThemeColor,
    ) -> (Vec<DiffSpanHighlight>, Vec<DiffDecoration>) {
        let mut spans = Vec::new();
        let mut decorations = Vec::new();

        // 1. Selection match highlights (scoped to the selected side in Split mode).
        if !self.selection_matches.is_empty()
            && (self.selection_matches.len() > 1 || !self.multi_selected.is_empty())
        {
            let passive_bg = colors.primary.opacity(0.22);
            let multi_bg = colors.primary.opacity(0.46);
            let cursor_bg = colors.primary.opacity(0.62);
            for (ix, m) in self.selection_matches.iter().enumerate() {
                let is_cursor = self.multi_cursor == Some(ix);
                let is_multi = self.multi_selected.contains(&ix);
                let bg = if is_cursor {
                    cursor_bg
                } else if is_multi {
                    multi_bg
                } else {
                    passive_bg
                };
                let mut hl =
                    DiffSpanHighlight::new(m.position.clone(), m.span.clone()).with_background(bg);
                if is_multi {
                    hl = hl.with_underline();
                }
                spans.push(hl);
                if is_cursor {
                    decorations.push(
                        DiffDecoration::new(DiffLineRange::new(
                            m.position.path().clone(),
                            m.position.side(),
                            m.position.line(),
                            m.position.line(),
                        ))
                        .with_background(colors.primary.opacity(0.08)),
                    );
                }
            }
        }

        // 2. Search match highlights (scoped to the active search side in Split mode).
        if self.open && !self.matches.is_empty() {
            let match_bg = colors.warning.opacity(0.32);
            let active_bg = colors.warning.opacity(0.72);
            for (ix, m) in self.matches.iter().enumerate() {
                let is_active = self.active_index == Some(ix);
                let bg = if is_active { active_bg } else { match_bg };
                let mut hl =
                    DiffSpanHighlight::new(m.position.clone(), m.span.clone()).with_background(bg);
                if is_active {
                    hl = hl.with_underline();
                }
                spans.push(hl);
                if is_active {
                    decorations.push(
                        DiffDecoration::new(DiffLineRange::new(
                            m.position.path().clone(),
                            m.position.side(),
                            m.position.line(),
                            m.position.line(),
                        ))
                        .with_background(colors.warning.opacity(0.10)),
                    );
                }
            }
        }

        (spans, decorations)
    }
}

pub(crate) fn normalize_selection_term(selected: &str) -> Option<&str> {
    if selected.is_empty()
        || selected.len() > 200
        || selected.contains('\n')
        || selected.contains('\r')
        || selected.trim().is_empty()
    {
        return None;
    }
    Some(selected)
}

pub(crate) fn files_fingerprint(files: &[DiffFile]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    files.len().hash(&mut hasher);
    for file in files {
        file.path().hash(&mut hasher);
        file.additions().hash(&mut hasher);
        file.deletions().hash(&mut hasher);
        file.source_lines().count().hash(&mut hasher);
    }
    hasher.finish()
}

pub(crate) fn find_selection_matches(
    files: &[DiffFile],
    side_lines: &SideLinesCache,
    term: &str,
    side_filter: Option<DiffSide>,
) -> Vec<DiffSearchMatch> {
    let options = DiffSearchOptions {
        case_sensitive: true,
        whole_word: false,
        regex: false,
    };
    find_matches(files, side_lines, term, options, side_filter).0
}

pub(crate) fn find_matches(
    files: &[DiffFile],
    side_lines: &SideLinesCache,
    query: &str,
    options: DiffSearchOptions,
    side_filter: Option<DiffSide>,
) -> (Vec<DiffSearchMatch>, Option<String>) {
    if query.is_empty() {
        return (Vec::new(), None);
    }

    let compiled_regex = if options.regex {
        let pattern = if options.whole_word {
            format!(r"\b(?:{query})\b")
        } else {
            query.to_owned()
        };
        match RegexBuilder::new(&pattern)
            .case_insensitive(!options.case_sensitive)
            .build()
        {
            Ok(re) => Some(re),
            Err(err) => return (Vec::new(), Some(err.to_string())),
        }
    } else {
        None
    };

    let mut results = Vec::new();
    if let Some(side) = side_filter
        && (!side_lines.original.is_empty() || !side_lines.modified.is_empty())
    {
        for (pos, line_text) in side_lines.lines_for_side(side) {
            for span in find_line_matches(line_text, query, options, compiled_regex.as_ref()) {
                results.push(DiffSearchMatch {
                    position: pos.clone(),
                    span,
                });
            }
        }
        return (results, None);
    }

    for file in files {
        for (pos, line_text) in file.source_lines() {
            if let Some(side) = side_filter
                && pos.side() != side
            {
                continue;
            }
            for span in
                find_line_matches(line_text.as_str(), query, options, compiled_regex.as_ref())
            {
                results.push(DiffSearchMatch {
                    position: pos.clone(),
                    span,
                });
            }
        }
    }

    (results, None)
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

fn find_line_matches(
    line: &str,
    query: &str,
    options: DiffSearchOptions,
    compiled_regex: Option<&regex::Regex>,
) -> Vec<Range<usize>> {
    if query.is_empty() || line.is_empty() {
        return Vec::new();
    }
    if let Some(re) = compiled_regex {
        return re
            .find_iter(line)
            .filter(|m| m.start() < m.end())
            .map(|m| m.start()..m.end())
            .collect();
    }

    let mut spans = Vec::new();
    if options.case_sensitive {
        let mut offset = 0;
        while let Some(pos) = line[offset..].find(query) {
            let start = offset + pos;
            let end = start + query.len();
            if !options.whole_word || has_word_boundaries(line, start, end) {
                spans.push(start..end);
            }
            offset = end;
        }
    } else if query.is_ascii() && line.is_ascii() {
        let query_lower = query.to_ascii_lowercase();
        let line_lower = line.to_ascii_lowercase();
        let mut offset = 0;
        while let Some(pos) = line_lower[offset..].find(&query_lower) {
            let start = offset + pos;
            let end = start + query_lower.len();
            if !options.whole_word || has_word_boundaries(line, start, end) {
                spans.push(start..end);
            }
            offset = end;
        }
    } else {
        let query_chars: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
        if query_chars.is_empty() {
            return spans;
        }
        let char_offsets: Vec<(usize, char)> = line.char_indices().collect();
        let lowered_chars: Vec<(usize, usize, char)> = char_offsets
            .iter()
            .enumerate()
            .flat_map(|(ix, &(byte_start, ch))| {
                let byte_end = char_offsets
                    .get(ix + 1)
                    .map_or(line.len(), |&(next, _)| next);
                ch.to_lowercase()
                    .map(move |lc| (byte_start, byte_end, lc))
            })
            .collect();
        let qlen = query_chars.len();
        let mut i = 0;
        while i + qlen <= lowered_chars.len() {
            if lowered_chars[i..i + qlen]
                .iter()
                .zip(&query_chars)
                .all(|(&(_, _, lc), &qc)| lc == qc)
            {
                let start = lowered_chars[i].0;
                let end = lowered_chars[i + qlen - 1].1;
                if line.is_char_boundary(start)
                    && line.is_char_boundary(end)
                    && (!options.whole_word || has_word_boundaries(line, start, end))
                {
                    spans.push(start..end);
                }
                i += qlen;
            } else {
                i += 1;
            }
        }
    }
    spans
}

pub(crate) struct DiffSearchBarProps {
    pub(crate) open: bool,
    pub(crate) split_mode: bool,
    pub(crate) search_side: DiffSide,
    pub(crate) input: Entity<InputState>,
    pub(crate) options: DiffSearchOptions,
    pub(crate) match_count: usize,
    pub(crate) active_index: Option<usize>,
    pub(crate) regex_error: Option<String>,
    pub(crate) selection_match_count: usize,
    pub(crate) multi_selected_count: usize,
}

pub(crate) type DiffSearchClickCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut gpui_kit::App)>;
pub(crate) type DiffSearchStepCallback = Rc<dyn Fn(bool, &mut Window, &mut gpui_kit::App)>;
pub(crate) type DiffSearchSideCallback = Rc<dyn Fn(DiffSide, &mut Window, &mut gpui_kit::App)>;

pub(crate) struct DiffSearchBarCallbacks {
    pub(crate) on_set_side: DiffSearchSideCallback,
    pub(crate) on_toggle_case_sensitive: DiffSearchClickCallback,
    pub(crate) on_toggle_whole_word: DiffSearchClickCallback,
    pub(crate) on_toggle_regex: DiffSearchClickCallback,
    pub(crate) on_step: DiffSearchStepCallback,
    pub(crate) on_close: DiffSearchClickCallback,
    pub(crate) on_select_next_occurrence: DiffSearchClickCallback,
    pub(crate) on_clear_multi_selection: DiffSearchClickCallback,
}

pub(crate) fn render_diff_search_overlay(
    props: DiffSearchBarProps,
    callbacks: DiffSearchBarCallbacks,
    colors: ThemeColor,
) -> Option<AnyElement> {
    if props.open {
        let counter_label = if let Some(err) = &props.regex_error {
            err.clone()
        } else if props.match_count == 0 {
            crate::t!("diff.search_no_results").to_string()
        } else {
            let current = props.active_index.map_or(1, |ix| ix + 1);
            format!("{current} / {}", props.match_count)
        };
        let has_error = props.regex_error.is_some();
        let has_matches = props.match_count > 0;
        let on_set_side_left = callbacks.on_set_side.clone();
        let on_set_side_right = callbacks.on_set_side.clone();
        let on_step_prev = callbacks.on_step.clone();
        let on_step_next = callbacks.on_step.clone();
        let on_toggle_case = callbacks.on_toggle_case_sensitive.clone();
        let on_toggle_word = callbacks.on_toggle_whole_word.clone();
        let on_toggle_regex = callbacks.on_toggle_regex.clone();
        let on_close = callbacks.on_close.clone();

        return Some(
            div()
                .debug_selector(|| "diff-search-bar".into())
                .key_context("DiffSearch")
                .absolute()
                .top_2()
                .right_4()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(colors.sidebar)
                .border_1()
                .border_color(if has_error {
                    colors.danger
                } else {
                    colors.border
                })
                .shadow_md()
                .when(props.split_mode, |bar| {
                    let is_before = props.search_side == DiffSide::Original;
                    bar.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .pr_1()
                            .border_r_1()
                            .border_color(colors.border)
                            .child(
                                Button::new("diff-search-side-before")
                                    .label(crate::t!("diff.search_side_before").to_string())
                                    .small()
                                    .when(is_before, |b| b.secondary())
                                    .when(!is_before, |b| b.ghost())
                                    .toggled(is_before)
                                    .debug_selector(|| "diff-search-side-before".into())
                                    .on_click(move |_, window, cx| {
                                        on_set_side_left(DiffSide::Original, window, cx);
                                    }),
                            )
                            .child(
                                Button::new("diff-search-side-after")
                                    .label(crate::t!("diff.search_side_after").to_string())
                                    .small()
                                    .when(!is_before, |b| b.secondary())
                                    .when(is_before, |b| b.ghost())
                                    .toggled(!is_before)
                                    .debug_selector(|| "diff-search-side-after".into())
                                    .on_click(move |_, window, cx| {
                                        on_set_side_right(DiffSide::Modified, window, cx);
                                    }),
                            ),
                    )
                })
                .child(
                    div()
                        .w(px(220.0))
                        .child(Input::new(&props.input).small().cleanable(true)),
                )
                .child(
                    Button::new("diff-search-case")
                        .label("Aa")
                        .small()
                        .when(props.options.case_sensitive, |b| b.secondary())
                        .when(!props.options.case_sensitive, |b| b.ghost())
                        .toggled(props.options.case_sensitive)
                        .tooltip(crate::t!("diff.search_match_case").to_string())
                        .debug_selector(|| "diff-search-case".into())
                        .on_click(move |event, window, cx| on_toggle_case(event, window, cx)),
                )
                .child(
                    Button::new("diff-search-word")
                        .label("ab")
                        .small()
                        .when(props.options.whole_word, |b| b.secondary())
                        .when(!props.options.whole_word, |b| b.ghost())
                        .toggled(props.options.whole_word)
                        .tooltip(crate::t!("diff.search_whole_word").to_string())
                        .debug_selector(|| "diff-search-word".into())
                        .on_click(move |event, window, cx| on_toggle_word(event, window, cx)),
                )
                .child(
                    Button::new("diff-search-regex")
                        .label(".*")
                        .small()
                        .when(props.options.regex, |b| b.secondary())
                        .when(!props.options.regex, |b| b.ghost())
                        .toggled(props.options.regex)
                        .tooltip(crate::t!("diff.search_regex").to_string())
                        .debug_selector(|| "diff-search-regex".into())
                        .on_click(move |event, window, cx| on_toggle_regex(event, window, cx)),
                )
                .child(
                    div()
                        .debug_selector(|| "diff-search-count".into())
                        .min_w(px(56.0))
                        .max_w(px(140.0))
                        .px_1p5()
                        .truncate()
                        .text_sm()
                        .text_color(if has_error {
                            colors.danger
                        } else {
                            colors.muted_foreground
                        })
                        .child(counter_label),
                )
                .child(
                    Button::new("diff-search-prev")
                        .icon(Icon::new(AssetIconName::ArrowUp).size_3p5())
                        .small()
                        .ghost()
                        .disabled(!has_matches)
                        .tooltip(crate::t!("diff.search_previous").to_string())
                        .debug_selector(|| "diff-search-prev".into())
                        .on_click(move |_, window, cx| on_step_prev(false, window, cx)),
                )
                .child(
                    Button::new("diff-search-next")
                        .icon(Icon::new(AssetIconName::ArrowDown).size_3p5())
                        .small()
                        .ghost()
                        .disabled(!has_matches)
                        .tooltip(crate::t!("diff.search_next").to_string())
                        .debug_selector(|| "diff-search-next".into())
                        .on_click(move |_, window, cx| on_step_next(true, window, cx)),
                )
                .child(
                    Button::new("diff-search-close")
                        .icon(Icon::new(AssetIconName::X).size_3p5())
                        .small()
                        .ghost()
                        .tooltip(crate::t!("diff.search_close").to_string())
                        .debug_selector(|| "diff-search-close".into())
                        .on_click(move |event, window, cx| on_close(event, window, cx)),
                )
                .into_any_element(),
        );
    }

    if props.multi_selected_count > 0 || props.selection_match_count > 1 {
        let label = if props.multi_selected_count > 0 {
            crate::t!(
                "diff.selection_multi_count",
                selected = props.multi_selected_count,
                total = props.selection_match_count
            )
            .to_string()
        } else {
            crate::t!(
                "diff.selection_match_count",
                total = props.selection_match_count
            )
            .to_string()
        };
        let on_next = callbacks.on_select_next_occurrence.clone();
        let on_clear = callbacks.on_clear_multi_selection.clone();
        return Some(
            div()
                .debug_selector(|| "diff-selection-match-badge".into())
                .absolute()
                .top_2()
                .right_4()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(colors.sidebar)
                .border_1()
                .border_color(colors.border)
                .shadow_sm()
                .child(
                    div()
                        .text_sm()
                        .text_color(colors.muted_foreground)
                        .child(label),
                )
                .child(
                    Button::new("diff-selection-next-match")
                        .icon(Icon::new(AssetIconName::ArrowDown).size_3p5())
                        .small()
                        .ghost()
                        .tooltip(crate::t!("diff.select_next_match").to_string())
                        .on_click(move |event, window, cx| on_next(event, window, cx)),
                )
                .when(props.multi_selected_count > 0, |row| {
                    row.child(
                        Button::new("diff-selection-clear-multi")
                            .icon(Icon::new(AssetIconName::X).size_3p5())
                            .small()
                            .ghost()
                            .tooltip(crate::t!("diff.clear_selection_matches").to_string())
                            .on_click(move |event, window, cx| on_clear(event, window, cx)),
                    )
                })
                .into_any_element(),
        );
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_PATCH: &str = concat!(
        "diff --git a/src/lib.rs b/src/lib.rs\n",
        "--- a/src/lib.rs\n",
        "+++ b/src/lib.rs\n",
        "@@ -1,4 +1,4 @@\n",
        " fn foo() { let foo_bar = 1; }\n",
        "-let Foo = old_value;\n",
        "+let Foo = new_value;\n",
        " // 中文测试 foo 与 FOO\n",
        " return foo;\n",
    );

    fn sample_files() -> (Vec<DiffFile>, SideLinesCache) {
        let files = DiffFile::parse(SAMPLE_PATCH).expect("valid patch");
        let cache = SideLinesCache::from_patch(SAMPLE_PATCH, &files);
        (files, cache)
    }

    #[test]
    fn search_supports_case_whole_word_regex_and_split_side_isolation() {
        let (files, cache) = sample_files();

        // Unified (no side filter): foo, foo_bar, Foo (orig), Foo (mod), foo, FOO, foo = 7
        let (all_ci, err) =
            find_matches(&files, &cache, "foo", DiffSearchOptions::default(), None);
        assert!(err.is_none());
        assert_eq!(all_ci.len(), 7);

        // Split Left (Original only): foo, foo_bar, Foo (orig), foo, FOO, foo = 6 (all Original)
        let (left_only, _) = find_matches(
            &files,
            &cache,
            "foo",
            DiffSearchOptions::default(),
            Some(DiffSide::Original),
        );
        assert_eq!(left_only.len(), 6);
        assert!(
            left_only
                .iter()
                .all(|m| m.position.side() == DiffSide::Original)
        );

        // Split Left finds `old_value`, Split Right does NOT
        let (left_old, _) = find_matches(
            &files,
            &cache,
            "old_value",
            DiffSearchOptions::default(),
            Some(DiffSide::Original),
        );
        let (right_old, _) = find_matches(
            &files,
            &cache,
            "old_value",
            DiffSearchOptions::default(),
            Some(DiffSide::Modified),
        );
        assert_eq!(left_old.len(), 1);
        assert!(right_old.is_empty());

        // Case-sensitive literal (unified): foo, foo_bar, foo, foo = 4
        let (all_cs, _) = find_matches(
            &files,
            &cache,
            "foo",
            DiffSearchOptions {
                case_sensitive: true,
                whole_word: false,
                regex: false,
            },
            None,
        );
        assert_eq!(all_cs.len(), 4);

        // Whole word (case-insensitive, unified): excludes foo_bar -> 6
        let (whole, _) = find_matches(
            &files,
            &cache,
            "foo",
            DiffSearchOptions {
                case_sensitive: false,
                whole_word: true,
                regex: false,
            },
            None,
        );
        assert_eq!(whole.len(), 6);

        // Regex match: `(old|new)_value` -> 2
        let (re_matches, err) = find_matches(
            &files,
            &cache,
            "(old|new)_value",
            DiffSearchOptions {
                case_sensitive: false,
                whole_word: false,
                regex: true,
            },
            None,
        );
        assert!(err.is_none());
        assert_eq!(re_matches.len(), 2);

        // Invalid regex reports error without panicking
        let (bad, err) = find_matches(
            &files,
            &cache,
            "[unclosed",
            DiffSearchOptions {
                case_sensitive: false,
                whole_word: false,
                regex: true,
            },
            None,
        );
        assert!(bad.is_empty());
        assert!(err.is_some());
    }

    #[test]
    fn cmd_d_starts_from_selected_occurrence_stays_on_same_side_and_avoids_unnecessary_scroll() {
        let (files, _) = sample_files();
        let mut state = DiffSearchState::default();
        let fp = files_fingerprint(&files);
        state.sync_for_files(fp, DiffMode::Split, Some(SAMPLE_PATCH), &files);

        // User selects `foo` on line 3 in the Left (Original) pane.
        let pos_line3 = DiffLinePosition::new("src/lib.rs", DiffSide::Original, 3);
        state.record_pointer_position(pos_line3, 14);
        assert!(state.sync_selection_text("foo", Some(DiffSide::Original), DiffMode::Split, &files));
        assert_eq!(state.selection_side, Some(DiffSide::Original));
        assert_eq!(state.selection_matches.len(), 4);
        assert!(
            state
                .selection_matches
                .iter()
                .all(|m| m.position.side() == DiffSide::Original)
        );

        // First Cmd/Ctrl+D anchors on index 2 (line 3) and adds next index 3 (line 4),
        // without scrolling because line 4 is right next to line 3!
        let (changed, scroll_pos) =
            state.select_next_occurrence("foo", Some(DiffSide::Original), DiffMode::Split, &files);
        assert!(changed);
        assert!(scroll_pos.is_none(), "nearby occurrence should not force scroll to top");
        assert_eq!(state.multi_selected, vec![2, 3]);

        // Next Cmd/Ctrl+D wraps to index 0 (line 1), still within visible window.
        let (changed, scroll_pos) =
            state.select_next_occurrence("foo", Some(DiffSide::Original), DiffMode::Split, &files);
        assert!(changed);
        assert!(scroll_pos.is_none());
        assert_eq!(state.multi_selected, vec![2, 3, 0]);

        assert!(state.clear_multi_selection());
        assert!(state.multi_selected.is_empty());
    }

    #[test]
    fn unicode_case_insensitive_search_preserves_valid_byte_ranges() {
        let (files, cache) = sample_files();
        let (matches, err) =
            find_matches(&files, &cache, "中文测试", DiffSearchOptions::default(), None);
        assert!(err.is_none());
        assert_eq!(matches.len(), 1);
        let line = files[0]
            .source_lines()
            .find(|(pos, _)| *pos == matches[0].position)
            .map(|(_, text)| text.as_str())
            .unwrap();
        assert_eq!(&line[matches[0].span.clone()], "中文测试");
    }
}
