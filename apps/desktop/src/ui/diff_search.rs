use std::collections::HashSet;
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
use gpui_kit::{AnyElement, Entity, Window, div, px, relative};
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

/// Independent search state for a single diff pane (`Original` = Left,
/// `Modified` = Right / Unified).
#[derive(Clone, Debug, Default)]
pub(crate) struct SingleSideSearchState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) options: DiffSearchOptions,
    pub(crate) matches: Vec<DiffSearchMatch>,
    pub(crate) active_index: Option<usize>,
    pub(crate) regex_error: Option<String>,
}

impl SingleSideSearchState {
    pub(crate) fn clear_results(&mut self) {
        self.matches.clear();
        self.active_index = None;
        self.regex_error = None;
    }

    pub(crate) fn active_match_position(&self) -> Option<DiffLinePosition> {
        self.active_index
            .and_then(|ix| self.matches.get(ix))
            .map(|m| m.position.clone())
    }

    pub(crate) fn step(&mut self, forward: bool) -> Option<DiffLinePosition> {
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

#[derive(Clone, Copy, Debug, PartialEq)]
struct DiffHighlightsCacheKey {
    revision: u64,
    left_open: bool,
    left_active: Option<usize>,
    right_open: bool,
    right_active: Option<usize>,
    multi_cursor: Option<usize>,
    primary: gpui_kit::Hsla,
    warning: gpui_kit::Hsla,
}

struct CachedDiffHighlights {
    key: DiffHighlightsCacheKey,
    spans: Vec<DiffSpanHighlight>,
    decorations: Vec<DiffDecoration>,
}

pub(crate) struct DiffSearchState {
    pub(crate) left: SingleSideSearchState,
    pub(crate) right: SingleSideSearchState,
    /// Last interacted pane in Split mode (`Original` = Left, `Modified` = Right).
    pub(crate) active_side: DiffSide,
    pub(crate) last_mode: DiffMode,
    /// Selection match & `Cmd/Ctrl+D` state (scoped to `selection_side` in Split mode).
    pub(crate) selection_term: String,
    pub(crate) selection_side: Option<DiffSide>,
    pub(crate) selection_matches: Vec<DiffSearchMatch>,
    pub(crate) multi_selected: Vec<usize>,
    multi_selected_set: HashSet<usize>,
    pub(crate) multi_cursor: Option<usize>,
    /// Last pointer text position in the diff (gives exact side, line & byte offset).
    pub(crate) last_pointer_pos: Option<(DiffLinePosition, usize)>,
    /// Approximate line currently anchored in the user's viewport to avoid
    /// unnecessary scroll jumps when `Cmd/Ctrl+D` hits a nearby visible line.
    pub(crate) viewport_anchor_line: Option<usize>,
    pub(crate) file_fingerprint: u64,
    pub(crate) side_lines: SideLinesCache,
    highlights_revision: u64,
    cached_highlights: Option<CachedDiffHighlights>,
}

impl Default for DiffSearchState {
    fn default() -> Self {
        Self {
            left: SingleSideSearchState::default(),
            right: SingleSideSearchState::default(),
            active_side: DiffSide::Modified,
            last_mode: DiffMode::Unified,
            selection_term: String::new(),
            selection_side: None,
            selection_matches: Vec::new(),
            multi_selected: Vec::new(),
            multi_selected_set: HashSet::new(),
            multi_cursor: None,
            last_pointer_pos: None,
            viewport_anchor_line: None,
            file_fingerprint: 0,
            side_lines: SideLinesCache::default(),
            highlights_revision: 0,
            cached_highlights: None,
        }
    }
}

impl DiffSearchState {
    pub(crate) fn side_state(&self, side: DiffSide) -> &SingleSideSearchState {
        match side {
            DiffSide::Original => &self.left,
            DiffSide::Modified => &self.right,
        }
    }

    pub(crate) fn side_state_mut(&mut self, side: DiffSide) -> &mut SingleSideSearchState {
        match side {
            DiffSide::Original => &mut self.left,
            DiffSide::Modified => &mut self.right,
        }
    }

    pub(crate) fn is_any_open(&self) -> bool {
        self.left.open || self.right.open
    }

    pub(crate) fn clear_results(&mut self) {
        self.left.clear_results();
        self.right.clear_results();
        self.selection_matches.clear();
        self.multi_selected.clear();
        self.multi_selected_set.clear();
        self.side_lines = SideLinesCache::default();
        self.cached_highlights = None;
    }

    /// Returns `(has_left, has_right)` indicating which panes actually contain
    /// lines in the current diff. Newly added files have `(false, true)` and
    /// deleted files have `(true, false)`.
    pub(crate) fn available_sides(&self) -> (bool, bool) {
        let has_left = !self.side_lines.original.is_empty();
        let has_right = !self.side_lines.modified.is_empty();
        if !has_left && !has_right {
            (false, true)
        } else {
            (has_left, has_right)
        }
    }

    /// Resolves which pane's search bar should be activated.
    /// - In Unified mode, always uses `Modified` (the single search bar).
    /// - In Split mode, if one side is empty (added or deleted file), clamps to
    ///   the non-empty side so an empty pane never gets an orphaned search bar.
    pub(crate) fn resolve_target_side(&self, requested: DiffSide, mode: DiffMode) -> DiffSide {
        if mode != DiffMode::Split {
            return DiffSide::Modified;
        }
        let (has_left, has_right) = self.available_sides();
        match (has_left, has_right) {
            (true, false) => DiffSide::Original,
            (false, true) => DiffSide::Modified,
            _ => requested,
        }
    }

    pub(crate) fn record_pointer_position(&mut self, pos: DiffLinePosition, offset: usize) {
        self.viewport_anchor_line = Some(pos.line());
        self.active_side = pos.side();
        self.last_pointer_pos = Some((pos, offset));
    }

    pub(crate) fn record_clicked_position(&mut self, pos: DiffLinePosition, mode: DiffMode) {
        self.viewport_anchor_line = Some(pos.line());
        let side = pos.side();
        self.last_pointer_pos = Some((pos, 0));
        if mode == DiffMode::Split {
            self.active_side = self.resolve_target_side(side, mode);
        }
    }

    pub(crate) fn record_viewport_top_line(&mut self, top_line: usize) {
        self.viewport_anchor_line = Some(top_line.saturating_add(VISIBLE_LINE_WINDOW_MARGIN));
    }

    fn bump_highlights_revision(&mut self) {
        self.highlights_revision = self.highlights_revision.wrapping_add(1);
    }

    fn clear_multi_selected_storage(&mut self) {
        self.multi_selected.clear();
        self.multi_selected_set.clear();
    }

    fn push_multi_selected(&mut self, ix: usize) {
        if self.multi_selected_set.insert(ix) {
            self.multi_selected.push(ix);
        }
    }

    fn clamp_open_sides_for_mode(&mut self, mode: DiffMode) {
        if mode != DiffMode::Split {
            self.left.open = false;
            self.left.clear_results();
            self.bump_highlights_revision();
            return;
        }
        let (has_left, has_right) = self.available_sides();
        if !has_left {
            self.left.open = false;
            self.left.clear_results();
        }
        if !has_right {
            self.right.open = false;
            self.right.clear_results();
        }
        self.active_side = self.resolve_target_side(self.active_side, mode);
        self.bump_highlights_revision();
    }

    pub(crate) fn needs_sync(
        &self,
        fingerprint: u64,
        mode: DiffMode,
        selected: &str,
        selected_side_hint: Option<DiffSide>,
    ) -> bool {
        if self.file_fingerprint != fingerprint || self.last_mode != mode {
            return true;
        }
        match normalize_selection_term(selected) {
            Some(term) => {
                let target_side = if mode == DiffMode::Split {
                    let preferred = selected_side_hint
                        .or_else(|| self.last_pointer_pos.as_ref().map(|(p, _)| p.side()))
                        .or(self.selection_side)
                        .unwrap_or(self.active_side);
                    Some(self.resolve_target_side(preferred, mode))
                } else {
                    None
                };
                self.selection_term != term || self.selection_side != target_side
            }
            None => self.multi_selected.is_empty() && !self.selection_term.is_empty(),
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
            self.clear_multi_selected_storage();
            self.multi_cursor = None;
            self.last_pointer_pos = None;
            self.viewport_anchor_line = None;
            self.clamp_open_sides_for_mode(mode);
            self.recompute_open_sides(mode, files);
            self.bump_highlights_revision();
        } else if mode_changed {
            self.last_mode = mode;
            self.clamp_open_sides_for_mode(mode);
            self.recompute_open_sides(mode, files);
            if !self.selection_term.is_empty() {
                let side_filter = (mode == DiffMode::Split).then(|| {
                    let preferred = self.selection_side.unwrap_or(self.active_side);
                    self.resolve_target_side(preferred, mode)
                });
                self.selection_matches = find_selection_matches(
                    files,
                    &self.side_lines,
                    &self.selection_term,
                    side_filter,
                );
                self.clear_multi_selected_storage();
                self.multi_cursor = None;
            }
            self.bump_highlights_revision();
        }
    }

    /// Syncs `side_lines` directly from a structured [`crate::ui::ThreeWayConflictModel`]
    /// so Current (`DiffSide::Original`) and Incoming (`DiffSide::Modified`) panes
    /// support independent search, word-occurrence highlighting, and `Cmd/Ctrl+D`.
    pub(crate) fn sync_for_conflict_model(
        &mut self,
        path: &str,
        model: &crate::ui::ThreeWayConflictModel,
    ) {
        let fp = model.id ^ 0xC0DF_1C70_5EA2_C401;
        let mode = DiffMode::Split;
        if self.file_fingerprint == fp && self.last_mode == mode {
            return;
        }
        self.file_fingerprint = fp;
        self.last_mode = mode;

        let shared_path: gpui_kit::SharedString = path.to_owned().into();
        let mut original = Vec::new();
        let mut modified = Vec::new();
        for seg in &model.segments {
            match seg {
                crate::ui::ConflictSegment::Common {
                    lines,
                    current_start_line,
                    incoming_start_line,
                } => {
                    for (offset, line) in lines.iter().enumerate() {
                        original.push((
                            DiffLinePosition::new(
                                shared_path.clone(),
                                DiffSide::Original,
                                current_start_line + offset,
                            ),
                            line.clone(),
                        ));
                        modified.push((
                            DiffLinePosition::new(
                                shared_path.clone(),
                                DiffSide::Modified,
                                incoming_start_line + offset,
                            ),
                            line.clone(),
                        ));
                    }
                }
                crate::ui::ConflictSegment::Conflict(hunk) => {
                    for (offset, line) in hunk.current_lines.iter().enumerate() {
                        original.push((
                            DiffLinePosition::new(
                                shared_path.clone(),
                                DiffSide::Original,
                                hunk.current_start_line + offset,
                            ),
                            line.clone(),
                        ));
                    }
                    for (offset, line) in hunk.incoming_lines.iter().enumerate() {
                        modified.push((
                            DiffLinePosition::new(
                                shared_path.clone(),
                                DiffSide::Modified,
                                hunk.incoming_start_line + offset,
                            ),
                            line.clone(),
                        ));
                    }
                }
            }
        }
        self.side_lines = SideLinesCache { original, modified };
        self.selection_term.clear();
        self.selection_side = None;
        self.selection_matches.clear();
        self.clear_multi_selected_storage();
        self.multi_cursor = None;
        self.last_pointer_pos = None;
        self.viewport_anchor_line = None;
        self.clamp_open_sides_for_mode(mode);
        self.recompute_open_sides(mode, &[]);
        self.bump_highlights_revision();
    }

    pub(crate) fn select_word_in_conflict(
        &mut self,
        path: &str,
        side: DiffSide,
        line: usize,
        byte_offset: usize,
        word: &str,
    ) -> bool {
        let pos = DiffLinePosition::new(path.to_owned(), side, line);
        self.record_pointer_position(pos, byte_offset);
        self.sync_selection_text(word, Some(side), DiffMode::Split, &[])
    }

    fn recompute_open_sides(&mut self, mode: DiffMode, files: &[DiffFile]) {
        if self.left.open {
            self.recompute_search_side(DiffSide::Original, mode, files);
        } else {
            self.left.clear_results();
        }
        if self.right.open {
            self.recompute_search_side(DiffSide::Modified, mode, files);
        } else {
            self.right.clear_results();
        }
    }

    pub(crate) fn recompute_search_side(
        &mut self,
        side: DiffSide,
        mode: DiffMode,
        files: &[DiffFile],
    ) {
        let (query, options) = {
            let state = self.side_state(side);
            (state.query.clone(), state.options)
        };
        if query.is_empty() {
            self.side_state_mut(side).clear_results();
            self.bump_highlights_revision();
            return;
        }
        let side_filter = (mode == DiffMode::Split).then_some(side);
        let (matches, regex_error) =
            find_matches(files, &self.side_lines, &query, options, side_filter);
        let state = self.side_state_mut(side);
        state.matches = matches;
        state.regex_error = regex_error;
        state.active_index = if state.matches.is_empty() {
            None
        } else {
            Some(
                state
                    .active_index
                    .unwrap_or(0)
                    .min(state.matches.len().saturating_sub(1)),
            )
        };
        self.bump_highlights_revision();
    }

    pub(crate) fn step_search_side(
        &mut self,
        side: DiffSide,
        forward: bool,
    ) -> Option<DiffLinePosition> {
        self.side_state_mut(side).step(forward)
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
                    let preferred = selected_side_hint
                        .or_else(|| self.last_pointer_pos.as_ref().map(|(p, _)| p.side()))
                        .or(self.selection_side)
                        .unwrap_or(self.active_side);
                    Some(self.resolve_target_side(preferred, mode))
                } else {
                    None
                };
                if self.selection_term == term && self.selection_side == target_side {
                    return false;
                }
                self.selection_term = term.to_owned();
                self.selection_side = target_side;
                self.selection_matches = find_selection_matches(
                    files,
                    &self.side_lines,
                    &self.selection_term,
                    target_side,
                );
                self.clear_multi_selected_storage();
                self.multi_cursor = None;
                self.bump_highlights_revision();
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
                self.bump_highlights_revision();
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
            let preferred = selected_side_hint
                .or_else(|| self.last_pointer_pos.as_ref().map(|(p, _)| p.side()))
                .or(self.selection_side)
                .unwrap_or(self.active_side);
            Some(self.resolve_target_side(preferred, mode))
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
            self.clear_multi_selected_storage();
            self.multi_cursor = None;
        }

        if self.selection_term.is_empty() {
            let fallback_query = target_side
                .map(|s| self.side_state(s).query.clone())
                .unwrap_or_else(|| self.right.query.clone());
            if !fallback_query.is_empty() {
                self.selection_term = fallback_query;
                self.selection_side = target_side;
                self.selection_matches = find_selection_matches(
                    files,
                    &self.side_lines,
                    &self.selection_term,
                    target_side,
                );
                self.clear_multi_selected_storage();
                self.multi_cursor = None;
            }
        }

        let len = self.selection_matches.len();
        if len == 0 {
            return (false, None);
        }

        let next_ix = match self.multi_cursor {
            Some(cursor) => (cursor + 1) % len,
            None => {
                if let Some(anchor_ix) = self.find_anchor_occurrence_index() {
                    self.push_multi_selected(anchor_ix);
                    self.viewport_anchor_line =
                        Some(self.selection_matches[anchor_ix].position.line());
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

        self.push_multi_selected(next_ix);
        self.multi_cursor = Some(next_ix);
        self.bump_highlights_revision();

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
        self.clear_multi_selected_storage();
        self.multi_cursor = None;
        self.bump_highlights_revision();
        true
    }

    pub(crate) fn has_multi_selection(&self) -> bool {
        !self.multi_selected.is_empty()
    }

    pub(crate) fn build_highlights(
        &mut self,
        colors: ThemeColor,
    ) -> (Vec<DiffSpanHighlight>, Vec<DiffDecoration>) {
        let has_selection_hl = !self.selection_matches.is_empty()
            && (self.selection_matches.len() > 1 || !self.multi_selected.is_empty());
        let has_left_hl = self.left.open && !self.left.matches.is_empty();
        let has_right_hl = self.right.open && !self.right.matches.is_empty();
        if !has_selection_hl && !has_left_hl && !has_right_hl {
            self.cached_highlights = None;
            return (Vec::new(), Vec::new());
        }

        let key = DiffHighlightsCacheKey {
            revision: self.highlights_revision,
            left_open: self.left.open,
            left_active: self.left.active_index,
            right_open: self.right.open,
            right_active: self.right.active_index,
            multi_cursor: self.multi_cursor,
            primary: colors.primary,
            warning: colors.warning,
        };
        if let Some(cached) = self.cached_highlights.as_ref()
            && cached.key == key
        {
            return (cached.spans.clone(), cached.decorations.clone());
        }

        let mut spans = Vec::with_capacity(
            usize::from(has_selection_hl) * self.selection_matches.len()
                + usize::from(has_left_hl) * self.left.matches.len()
                + usize::from(has_right_hl) * self.right.matches.len(),
        );
        let mut decorations = Vec::new();

        // 1. Selection match highlights (scoped to the selected side in Split mode).
        if has_selection_hl {
            let passive_bg = colors.primary.opacity(0.22);
            let multi_bg = colors.primary.opacity(0.46);
            let cursor_bg = colors.primary.opacity(0.62);
            for (ix, m) in self.selection_matches.iter().enumerate() {
                let is_cursor = self.multi_cursor == Some(ix);
                let is_multi = self.multi_selected_set.contains(&ix);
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

        // 2. Search match highlights — both Left and Right panes can be highlighted simultaneously!
        let push_search_highlights =
            |side_state: &SingleSideSearchState,
             spans: &mut Vec<DiffSpanHighlight>,
             decorations: &mut Vec<DiffDecoration>| {
                if !side_state.open || side_state.matches.is_empty() {
                    return;
                }
                let match_bg = colors.warning.opacity(0.32);
                let active_bg = colors.warning.opacity(0.72);
                for (ix, m) in side_state.matches.iter().enumerate() {
                    let is_active = side_state.active_index == Some(ix);
                    let bg = if is_active { active_bg } else { match_bg };
                    let mut hl = DiffSpanHighlight::new(m.position.clone(), m.span.clone())
                        .with_background(bg);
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
            };

        push_search_highlights(&self.left, &mut spans, &mut decorations);
        push_search_highlights(&self.right, &mut spans, &mut decorations);

        self.cached_highlights = Some(CachedDiffHighlights {
            key,
            spans: spans.clone(),
            decorations: decorations.clone(),
        });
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

pub(crate) fn files_fingerprint_fast(files: &[DiffFile], patch: Option<&str>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    files.len().hash(&mut hasher);
    (files.as_ptr() as usize).hash(&mut hasher);
    if let Some(patch) = patch {
        patch.len().hash(&mut hasher);
        (patch.as_ptr() as usize).hash(&mut hasher);
    }
    for file in files {
        file.path().hash(&mut hasher);
        file.additions().hash(&mut hasher);
        file.deletions().hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
pub(crate) fn files_fingerprint(files: &[DiffFile]) -> u64 {
    files_fingerprint_fast(files, None)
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
                ch.to_lowercase().map(move |lc| (byte_start, byte_end, lc))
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

pub(crate) struct DiffSearchPaneProps {
    pub(crate) open: bool,
    pub(crate) input: Entity<InputState>,
    pub(crate) options: DiffSearchOptions,
    pub(crate) match_count: usize,
    pub(crate) active_index: Option<usize>,
    pub(crate) regex_error: Option<String>,
}

pub(crate) struct DiffSearchOverlayProps {
    pub(crate) split_mode: bool,
    pub(crate) has_left: bool,
    pub(crate) has_right: bool,
    pub(crate) left: DiffSearchPaneProps,
    pub(crate) right: DiffSearchPaneProps,
}

pub(crate) type DiffSearchSideClickCallback = Rc<dyn Fn(DiffSide, &mut Window, &mut gpui_kit::App)>;
pub(crate) type DiffSearchSideStepCallback =
    Rc<dyn Fn(DiffSide, bool, &mut Window, &mut gpui_kit::App)>;

pub(crate) struct DiffSearchBarCallbacks {
    pub(crate) on_toggle_case_sensitive: DiffSearchSideClickCallback,
    pub(crate) on_toggle_whole_word: DiffSearchSideClickCallback,
    pub(crate) on_toggle_regex: DiffSearchSideClickCallback,
    pub(crate) on_step: DiffSearchSideStepCallback,
    pub(crate) on_close: DiffSearchSideClickCallback,
}

fn render_single_search_bar(
    side: DiffSide,
    split_mode: bool,
    pane: DiffSearchPaneProps,
    callbacks: &DiffSearchBarCallbacks,
    colors: ThemeColor,
) -> AnyElement {
    let suffix = match side {
        DiffSide::Original => "left",
        DiffSide::Modified => "right",
    };
    let counter_label = if let Some(err) = &pane.regex_error {
        err.clone()
    } else if pane.match_count == 0 {
        crate::t!("diff.search_no_results").to_string()
    } else {
        let current = pane.active_index.map_or(1, |ix| ix + 1);
        format!("{current} / {}", pane.match_count)
    };
    let has_error = pane.regex_error.is_some();
    let has_matches = pane.match_count > 0;
    let on_step_prev = callbacks.on_step.clone();
    let on_step_next = callbacks.on_step.clone();
    let on_toggle_case = callbacks.on_toggle_case_sensitive.clone();
    let on_toggle_word = callbacks.on_toggle_whole_word.clone();
    let on_toggle_regex = callbacks.on_toggle_regex.clone();
    let on_close = callbacks.on_close.clone();

    let bar = div()
        .debug_selector(move || {
            if split_mode {
                format!("diff-search-bar-{suffix}")
            } else {
                "diff-search-bar".to_string()
            }
        })
        .key_context("DiffSearch")
        .absolute()
        .top_2()
        .when(split_mode && side == DiffSide::Original, |el| {
            el.right(relative(0.5)).mr_3()
        })
        .when(!split_mode || side == DiffSide::Modified, |el| el.right_4())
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
        .child(
            div()
                .w(px(200.0))
                .flex_shrink_0()
                .child(Input::new(&pane.input).small().w_full().cleanable(true)),
        )
        .child(
            Button::new(format!("diff-search-case-{suffix}"))
                .label("Aa")
                .small()
                .when(pane.options.case_sensitive, |b| b.secondary())
                .when(!pane.options.case_sensitive, |b| b.ghost())
                .toggled(pane.options.case_sensitive)
                .tooltip(crate::t!("diff.search_match_case").to_string())
                .debug_selector(move || format!("diff-search-case-{suffix}"))
                .on_click(move |_, window, cx| on_toggle_case(side, window, cx)),
        )
        .child(
            Button::new(format!("diff-search-word-{suffix}"))
                .label("ab")
                .small()
                .when(pane.options.whole_word, |b| b.secondary())
                .when(!pane.options.whole_word, |b| b.ghost())
                .toggled(pane.options.whole_word)
                .tooltip(crate::t!("diff.search_whole_word").to_string())
                .debug_selector(move || format!("diff-search-word-{suffix}"))
                .on_click(move |_, window, cx| on_toggle_word(side, window, cx)),
        )
        .child(
            Button::new(format!("diff-search-regex-{suffix}"))
                .label(".*")
                .small()
                .when(pane.options.regex, |b| b.secondary())
                .when(!pane.options.regex, |b| b.ghost())
                .toggled(pane.options.regex)
                .tooltip(crate::t!("diff.search_regex").to_string())
                .debug_selector(move || format!("diff-search-regex-{suffix}"))
                .on_click(move |_, window, cx| on_toggle_regex(side, window, cx)),
        )
        .child(
            div()
                .debug_selector(move || format!("diff-search-count-{suffix}"))
                .w(px(64.0))
                .flex_shrink_0()
                .px_1()
                .text_right()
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
            Button::new(format!("diff-search-prev-{suffix}"))
                .icon(Icon::new(AssetIconName::ArrowUp).size_3p5())
                .small()
                .ghost()
                .disabled(!has_matches)
                .tooltip(crate::t!("diff.search_previous").to_string())
                .debug_selector(move || format!("diff-search-prev-{suffix}"))
                .on_click(move |_, window, cx| on_step_prev(side, false, window, cx)),
        )
        .child(
            Button::new(format!("diff-search-next-{suffix}"))
                .icon(Icon::new(AssetIconName::ArrowDown).size_3p5())
                .small()
                .ghost()
                .disabled(!has_matches)
                .tooltip(crate::t!("diff.search_next").to_string())
                .debug_selector(move || format!("diff-search-next-{suffix}"))
                .on_click(move |_, window, cx| on_step_next(side, true, window, cx)),
        )
        .child(
            Button::new(format!("diff-search-close-{suffix}"))
                .icon(Icon::new(AssetIconName::X).size_3p5())
                .small()
                .ghost()
                .tooltip(crate::t!("diff.search_close").to_string())
                .debug_selector(move || format!("diff-search-close-{suffix}"))
                .on_click(move |_, window, cx| on_close(side, window, cx)),
        );

    bar.into_any_element()
}

pub(crate) fn render_diff_search_overlays(
    props: DiffSearchOverlayProps,
    callbacks: DiffSearchBarCallbacks,
    colors: ThemeColor,
) -> Vec<AnyElement> {
    let mut overlays = Vec::new();
    let show_left = props.split_mode && props.has_left && props.left.open;
    let show_right = (!props.split_mode || props.has_right) && props.right.open;

    if show_left {
        overlays.push(render_single_search_bar(
            DiffSide::Original,
            props.split_mode,
            props.left,
            &callbacks,
            colors,
        ));
    }
    if show_right {
        overlays.push(render_single_search_bar(
            DiffSide::Modified,
            props.split_mode,
            props.right,
            &callbacks,
            colors,
        ));
    }

    overlays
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

    const ADDED_FILE_PATCH: &str = concat!(
        "diff --git a/src/new.rs b/src/new.rs\n",
        "new file mode 100644\n",
        "--- /dev/null\n",
        "+++ b/src/new.rs\n",
        "@@ -0,0 +1,2 @@\n",
        "+fn created() {}\n",
        "+fn helper() {}\n",
    );

    const DELETED_FILE_PATCH: &str = concat!(
        "diff --git a/src/old.rs b/src/old.rs\n",
        "deleted file mode 100644\n",
        "--- a/src/old.rs\n",
        "+++ /dev/null\n",
        "@@ -1,2 +0,0 @@\n",
        "-fn removed() {}\n",
        "-fn legacy() {}\n",
    );

    fn sample_files() -> (Vec<DiffFile>, SideLinesCache) {
        let files = DiffFile::parse(SAMPLE_PATCH).expect("valid patch");
        let cache = SideLinesCache::from_patch(SAMPLE_PATCH, &files);
        (files, cache)
    }

    #[test]
    fn search_supports_case_whole_word_regex_and_split_side_isolation() {
        let (files, cache) = sample_files();

        let (all_ci, err) = find_matches(&files, &cache, "foo", DiffSearchOptions::default(), None);
        assert!(err.is_none());
        assert_eq!(all_ci.len(), 7);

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
    fn split_mode_supports_simultaneous_left_and_right_searches() {
        let (files, _) = sample_files();
        let mut state = DiffSearchState::default();
        let fp = files_fingerprint(&files);
        state.sync_for_files(fp, DiffMode::Split, Some(SAMPLE_PATCH), &files);

        state.left.open = true;
        state.left.query = "old_value".to_owned();
        state.recompute_search_side(DiffSide::Original, DiffMode::Split, &files);

        state.right.open = true;
        state.right.query = "new_value".to_owned();
        state.recompute_search_side(DiffSide::Modified, DiffMode::Split, &files);

        assert!(state.left.open && state.right.open);
        assert_eq!(state.left.matches.len(), 1);
        assert_eq!(state.left.matches[0].position.side(), DiffSide::Original);
        assert_eq!(state.right.matches.len(), 1);
        assert_eq!(state.right.matches[0].position.side(), DiffSide::Modified);

        let (spans, _) = state.build_highlights(ThemeColor::default());
        assert_eq!(spans.len(), 2);
        assert!(
            spans
                .iter()
                .any(|s| s.position().side() == DiffSide::Original)
        );
        assert!(
            spans
                .iter()
                .any(|s| s.position().side() == DiffSide::Modified)
        );
    }

    #[test]
    fn added_and_deleted_files_only_allow_non_empty_side_search() {
        let added_files = DiffFile::parse(ADDED_FILE_PATCH).expect("valid added patch");
        let mut state = DiffSearchState::default();
        state.left.open = true;
        state.sync_for_files(
            files_fingerprint(&added_files),
            DiffMode::Split,
            Some(ADDED_FILE_PATCH),
            &added_files,
        );
        assert_eq!(state.available_sides(), (false, true));
        assert!(
            !state.left.open,
            "empty left side should auto-close on added file"
        );
        assert_eq!(
            state.resolve_target_side(DiffSide::Original, DiffMode::Split),
            DiffSide::Modified
        );

        let deleted_files = DiffFile::parse(DELETED_FILE_PATCH).expect("valid deleted patch");
        state.right.open = true;
        state.sync_for_files(
            files_fingerprint(&deleted_files),
            DiffMode::Split,
            Some(DELETED_FILE_PATCH),
            &deleted_files,
        );
        assert_eq!(state.available_sides(), (true, false));
        assert!(
            !state.right.open,
            "empty right side should auto-close on deleted file"
        );
        assert_eq!(
            state.resolve_target_side(DiffSide::Modified, DiffMode::Split),
            DiffSide::Original
        );
    }

    #[test]
    fn cmd_d_starts_from_selected_occurrence_stays_on_same_side_and_avoids_unnecessary_scroll() {
        let (files, _) = sample_files();
        let mut state = DiffSearchState::default();
        let fp = files_fingerprint(&files);
        state.sync_for_files(fp, DiffMode::Split, Some(SAMPLE_PATCH), &files);

        let pos_line3 = DiffLinePosition::new("src/lib.rs", DiffSide::Original, 3);
        state.record_pointer_position(pos_line3, 14);
        assert!(state.sync_selection_text(
            "foo",
            Some(DiffSide::Original),
            DiffMode::Split,
            &files
        ));
        assert_eq!(state.selection_side, Some(DiffSide::Original));
        assert_eq!(state.selection_matches.len(), 4);
        assert!(
            state
                .selection_matches
                .iter()
                .all(|m| m.position.side() == DiffSide::Original)
        );

        let (changed, scroll_pos) =
            state.select_next_occurrence("foo", Some(DiffSide::Original), DiffMode::Split, &files);
        assert!(changed);
        assert!(
            scroll_pos.is_none(),
            "nearby occurrence should not force scroll to top"
        );
        assert_eq!(state.multi_selected, vec![2, 3]);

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
        let (matches, err) = find_matches(
            &files,
            &cache,
            "中文测试",
            DiffSearchOptions::default(),
            None,
        );
        assert!(err.is_none());
        assert_eq!(matches.len(), 1);
        let line = files[0]
            .source_lines()
            .find(|(pos, _)| *pos == matches[0].position)
            .map(|(_, text)| text.as_str())
            .unwrap();
        assert_eq!(&line[matches[0].span.clone()], "中文测试");
    }

    #[test]
    fn cmd_d_survives_render_sync_with_consistent_fast_fingerprint() {
        let (files, _) = sample_files();
        let fp = files_fingerprint_fast(&files, Some(SAMPLE_PATCH));
        let mut search = DiffSearchState::default();
        search.sync_for_files(fp, DiffMode::Split, Some(SAMPLE_PATCH), &files);

        let (changed, _) =
            search.select_next_occurrence("foo", Some(DiffSide::Modified), DiffMode::Split, &files);
        assert!(changed);
        assert!(!search.multi_selected.is_empty());

        // Subsequent render frame using the exact same `files_fingerprint_fast` must not
        // treat the diff as changed or clear Cmd/Ctrl+D multi-selection state.
        let render_fp = files_fingerprint_fast(&files, Some(SAMPLE_PATCH));
        assert_eq!(fp, render_fp);
        assert!(!search.needs_sync(render_fp, DiffMode::Split, "foo", Some(DiffSide::Modified)));
        search.sync_for_files(render_fp, DiffMode::Split, Some(SAMPLE_PATCH), &files);
        assert_eq!(search.selection_term, "foo");
        assert!(!search.multi_selected.is_empty());
    }
}
