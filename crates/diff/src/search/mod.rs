mod editor_overlay;
pub use editor_overlay::*;
mod overlay;
pub use overlay::*;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::Arc;

use crate::{DiffDecoration, DiffSpanHighlight};
use crate::{DiffDocumentFile as DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide};
pub use crate::{DiffSearchMatch, DiffSearchOptions};
use gpui_kit::component::ThemeColor;

/// Rough half-window of visible lines used to avoid scrolling when the target
/// match is already near the user's current view (matching VS Code's Cmd/Ctrl+D
/// behavior instead of pinning the active line to the top edge).
const VISIBLE_LINE_WINDOW_MARGIN: usize = 12;

/// Independent search state for a single diff pane (`Original` = Left,
/// `Modified` = Right / Unified).
#[derive(Clone, Debug, Default)]
pub struct SingleSideSearchState {
    pub open: bool,
    pub query: String,
    pub options: DiffSearchOptions,
    pub matches: Vec<DiffSearchMatch>,
    pub active_index: Option<usize>,
    pub regex_error: Option<String>,
}

impl SingleSideSearchState {
    pub fn clear_results(&mut self) {
        self.matches.clear();
        self.active_index = None;
        self.regex_error = None;
    }

    pub fn active_match_position(&self) -> Option<DiffLinePosition> {
        self.active_index
            .and_then(|ix| self.matches.get(ix))
            .map(|m| m.position.clone())
    }

    pub fn step(&mut self, forward: bool) -> Option<DiffLinePosition> {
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
pub struct SideLinesCache {
    pub original: Vec<(DiffLinePosition, String)>,
    pub modified: Vec<(DiffLinePosition, String)>,
}

impl SideLinesCache {
    pub fn from_files(files: &[DiffFile]) -> Self {
        let mut cache = Self::default();
        for file in files {
            for hunk in &file.hunks {
                for line in &hunk.lines {
                    match line.kind {
                        crate::LineKind::Context => {
                            if let Some(old_line) = line.old_line {
                                cache.original.push((
                                    DiffLinePosition::new(
                                        file.path.as_str(),
                                        DiffSide::Original,
                                        old_line,
                                    ),
                                    line.text.to_string(),
                                ));
                            }
                            if let Some(new_line) = line.new_line {
                                cache.modified.push((
                                    DiffLinePosition::new(
                                        file.path.as_str(),
                                        DiffSide::Modified,
                                        new_line,
                                    ),
                                    line.text.to_string(),
                                ));
                            }
                        }
                        crate::LineKind::Removed => {
                            if let Some(old_line) = line.old_line {
                                cache.original.push((
                                    DiffLinePosition::new(
                                        file.path.as_str(),
                                        DiffSide::Original,
                                        old_line,
                                    ),
                                    line.text.to_string(),
                                ));
                            }
                        }
                        crate::LineKind::Added => {
                            if let Some(new_line) = line.new_line {
                                cache.modified.push((
                                    DiffLinePosition::new(
                                        file.path.as_str(),
                                        DiffSide::Modified,
                                        new_line,
                                    ),
                                    line.text.to_string(),
                                ));
                            }
                        }
                    }
                }
            }
        }
        cache
    }

    pub fn from_patch(patch: &str, files: &[DiffFile]) -> Self {
        if !files.is_empty() {
            return Self::from_files(files);
        }
        let mut cache = Self::default();
        if patch.is_empty() {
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

        for section in file_sections {
            let path = extract_patch_section_path(section);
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
                            DiffLinePosition::new(path.as_str(), DiffSide::Original, old_line),
                            content.to_owned(),
                        ));
                        old_line += 1;
                    }
                    if new_line > 0 {
                        cache.modified.push((
                            DiffLinePosition::new(path.as_str(), DiffSide::Modified, new_line),
                            content.to_owned(),
                        ));
                        new_line += 1;
                    }
                } else if let Some(content) = line.strip_prefix('-') {
                    if old_line > 0 {
                        cache.original.push((
                            DiffLinePosition::new(path.as_str(), DiffSide::Original, old_line),
                            content.to_owned(),
                        ));
                        old_line += 1;
                    }
                } else if let Some(content) = line.strip_prefix('+') {
                    if new_line > 0 {
                        cache.modified.push((
                            DiffLinePosition::new(path.as_str(), DiffSide::Modified, new_line),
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

fn extract_patch_section_path(section: &str) -> String {
    let mut from_git_header: Option<String> = None;
    let mut from_old_header: Option<String> = None;
    for raw_line in section.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.starts_with("@@ ") {
            break;
        }
        if let Some(rest) = line.strip_prefix("+++ ") {
            let trimmed = rest.trim().trim_matches('"');
            if trimmed != "/dev/null" {
                return trimmed
                    .strip_prefix("b/")
                    .unwrap_or(trimmed)
                    .to_owned();
            }
        } else if let Some(rest) = line.strip_prefix("--- ") {
            let trimmed = rest.trim().trim_matches('"');
            if trimmed != "/dev/null" {
                from_old_header = Some(
                    trimmed
                        .strip_prefix("a/")
                        .unwrap_or(trimmed)
                        .to_owned(),
                );
            }
        } else if let Some(rest) = line.strip_prefix("diff --git ")
            && let Some((_, b_part)) = rest.rsplit_once(" b/")
        {
            from_git_header = Some(b_part.trim().trim_matches('"').to_owned());
        }
    }
    from_old_header.or(from_git_header).unwrap_or_default()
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
    spans: Arc<Vec<DiffSpanHighlight>>,
    decorations: Arc<Vec<DiffDecoration>>,
}

pub struct DiffSearchState {
    pub left: SingleSideSearchState,
    pub right: SingleSideSearchState,
    /// Last interacted pane in Split mode (`Original` = Left, `Modified` = Right).
    pub active_side: DiffSide,
    pub last_mode: DiffMode,
    /// Selection match & `Cmd/Ctrl+D` state (scoped to `selection_side` in Split mode).
    pub selection_term: String,
    pub selection_side: Option<DiffSide>,
    pub selection_matches: Vec<DiffSearchMatch>,
    pub multi_selected: Vec<usize>,
    multi_selected_set: HashSet<usize>,
    pub multi_cursor: Option<usize>,
    /// Last pointer text position in the diff (gives exact side, line & byte offset).
    pub last_pointer_pos: Option<(DiffLinePosition, usize)>,
    /// Approximate line currently anchored in the user's viewport to avoid
    /// unnecessary scroll jumps when `Cmd/Ctrl+D` hits a nearby visible line.
    pub viewport_anchor_line: Option<usize>,
    pub file_fingerprint: u64,
    pub side_lines: SideLinesCache,
    side_lines_loaded: bool,
    cached_has_left: bool,
    cached_has_right: bool,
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
            side_lines_loaded: false,
            cached_has_left: false,
            cached_has_right: true,
            highlights_revision: 0,
            cached_highlights: None,
        }
    }
}

impl DiffSearchState {
    pub fn side_state(&self, side: DiffSide) -> &SingleSideSearchState {
        match side {
            DiffSide::Original => &self.left,
            DiffSide::Modified => &self.right,
        }
    }

    pub fn side_state_mut(&mut self, side: DiffSide) -> &mut SingleSideSearchState {
        match side {
            DiffSide::Original => &mut self.left,
            DiffSide::Modified => &mut self.right,
        }
    }

    pub fn is_any_open(&self) -> bool {
        self.left.open || self.right.open
    }

    pub fn clear_results(&mut self) {
        self.left.clear_results();
        self.right.clear_results();
        self.selection_matches.clear();
        self.multi_selected.clear();
        self.multi_selected_set.clear();
        self.side_lines = SideLinesCache::default();
        self.side_lines_loaded = false;
        self.cached_has_left = false;
        self.cached_has_right = true;
        self.cached_highlights = None;
    }

    fn compute_available_sides_from_files(files: &[DiffFile]) -> (bool, bool) {
        let mut has_left = false;
        let mut has_right = false;
        for file in files {
            for hunk in &file.hunks {
                for line in &hunk.lines {
                    match line.kind {
                        crate::LineKind::Context => {
                            if line.old_line.is_some() {
                                has_left = true;
                            }
                            if line.new_line.is_some() {
                                has_right = true;
                            }
                        }
                        crate::LineKind::Removed => {
                            if line.old_line.is_some() {
                                has_left = true;
                            }
                        }
                        crate::LineKind::Added => {
                            if line.new_line.is_some() {
                                has_right = true;
                            }
                        }
                    }
                    if has_left && has_right {
                        return (true, true);
                    }
                }
            }
        }
        if !has_left && !has_right {
            (false, true)
        } else {
            (has_left, has_right)
        }
    }

    fn ensure_side_lines(&mut self, patch: Option<&str>, files: &[DiffFile]) {
        if self.side_lines_loaded {
            return;
        }
        self.side_lines = if !files.is_empty() {
            SideLinesCache::from_files(files)
        } else {
            patch
                .map(|p| SideLinesCache::from_patch(p, files))
                .unwrap_or_default()
        };
        let has_left = !self.side_lines.original.is_empty();
        let has_right = !self.side_lines.modified.is_empty();
        if !has_left && !has_right {
            self.cached_has_left = false;
            self.cached_has_right = true;
        } else {
            self.cached_has_left = has_left;
            self.cached_has_right = has_right;
        }
        self.side_lines_loaded = true;
    }

    /// Returns `(has_left, has_right)` indicating which panes actually contain
    /// lines in the current diff. Newly added files have `(false, true)` and
    /// deleted files have `(true, false)`.
    pub fn available_sides(&self) -> (bool, bool) {
        if self.side_lines_loaded
            || !self.side_lines.original.is_empty()
            || !self.side_lines.modified.is_empty()
        {
            let has_left = !self.side_lines.original.is_empty();
            let has_right = !self.side_lines.modified.is_empty();
            if !has_left && !has_right {
                (false, true)
            } else {
                (has_left, has_right)
            }
        } else if !self.cached_has_left && !self.cached_has_right {
            (false, true)
        } else {
            (self.cached_has_left, self.cached_has_right)
        }
    }

    /// Resolves which pane's search bar should be activated.
    /// - In Unified mode, always uses `Modified` (the single search bar).
    /// - In Split mode, if one side is empty (added or deleted file), clamps to
    ///   the non-empty side so an empty pane never gets an orphaned search bar.
    pub fn resolve_target_side(&self, requested: DiffSide, mode: DiffMode) -> DiffSide {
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

    pub fn record_pointer_position(&mut self, pos: DiffLinePosition, offset: usize) {
        self.viewport_anchor_line = Some(pos.line());
        self.active_side = pos.side();
        self.last_pointer_pos = Some((pos, offset));
    }

    pub fn record_clicked_position(&mut self, pos: DiffLinePosition, mode: DiffMode) {
        self.viewport_anchor_line = Some(pos.line());
        let side = pos.side();
        self.last_pointer_pos = Some((pos, 0));
        if mode == DiffMode::Split {
            self.active_side = self.resolve_target_side(side, mode);
        }
    }

    pub fn record_viewport_top_line(&mut self, top_line: usize) {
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

    pub fn needs_sync(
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

    pub fn sync_for_files(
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
            if self.is_any_open() {
                self.side_lines = if !files.is_empty() {
                    SideLinesCache::from_files(files)
                } else {
                    patch
                        .map(|p| SideLinesCache::from_patch(p, files))
                        .unwrap_or_default()
                };
                let has_left = !self.side_lines.original.is_empty();
                let has_right = !self.side_lines.modified.is_empty();
                if !has_left && !has_right {
                    self.cached_has_left = false;
                    self.cached_has_right = true;
                } else {
                    self.cached_has_left = has_left;
                    self.cached_has_right = has_right;
                }
                self.side_lines_loaded = true;
            } else {
                self.side_lines = SideLinesCache::default();
                self.side_lines_loaded = false;
                if !files.is_empty() {
                    let (has_left, has_right) = Self::compute_available_sides_from_files(files);
                    self.cached_has_left = has_left;
                    self.cached_has_right = has_right;
                } else if let Some(p) = patch {
                    self.side_lines = SideLinesCache::from_patch(p, files);
                    let has_left = !self.side_lines.original.is_empty();
                    let has_right = !self.side_lines.modified.is_empty();
                    if !has_left && !has_right {
                        self.cached_has_left = false;
                        self.cached_has_right = true;
                    } else {
                        self.cached_has_left = has_left;
                        self.cached_has_right = has_right;
                    }
                    self.side_lines_loaded = true;
                } else {
                    self.cached_has_left = false;
                    self.cached_has_right = true;
                }
            }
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

    /// Syncs `side_lines` directly from a structured [`crate::conflict::ThreeWayConflictModel`]
    /// so Current (`DiffSide::Original`) and Incoming (`DiffSide::Modified`) panes
    /// support independent search, word-occurrence highlighting, and `Cmd/Ctrl+D`.
    pub fn sync_for_conflict_model(
        &mut self,
        path: &str,
        model: &crate::conflict::ThreeWayConflictModel,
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
                crate::conflict::ConflictSegment::Common {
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
                crate::conflict::ConflictSegment::Conflict(hunk) => {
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
        let has_left = !original.is_empty();
        let has_right = !modified.is_empty();
        self.side_lines = SideLinesCache { original, modified };
        self.side_lines_loaded = true;
        if !has_left && !has_right {
            self.cached_has_left = false;
            self.cached_has_right = true;
        } else {
            self.cached_has_left = has_left;
            self.cached_has_right = has_right;
        }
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

    pub fn select_word_in_conflict(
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

    pub fn recompute_search_side(&mut self, side: DiffSide, mode: DiffMode, files: &[DiffFile]) {
        if !files.is_empty() {
            self.ensure_side_lines(None, files);
        }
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

    pub fn step_search_side(&mut self, side: DiffSide, forward: bool) -> Option<DiffLinePosition> {
        self.side_state_mut(side).step(forward)
    }

    pub fn sync_selection_text(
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
                if !files.is_empty() {
                    self.ensure_side_lines(None, files);
                }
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
    pub fn select_next_occurrence(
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
            if !files.is_empty() {
                self.ensure_side_lines(None, files);
            }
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
                if !files.is_empty() {
                    self.ensure_side_lines(None, files);
                }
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

    pub fn should_scroll_to_line(&self, target_line: usize) -> bool {
        match self.viewport_anchor_line {
            Some(anchor) => target_line.abs_diff(anchor) > VISIBLE_LINE_WINDOW_MARGIN,
            None => false,
        }
    }

    pub fn clear_multi_selection(&mut self) -> bool {
        if self.multi_selected.is_empty() && self.multi_cursor.is_none() {
            return false;
        }
        self.clear_multi_selected_storage();
        self.multi_cursor = None;
        self.bump_highlights_revision();
        true
    }

    pub fn has_multi_selection(&self) -> bool {
        !self.multi_selected.is_empty()
    }

    pub fn build_highlights(
        &mut self,
        colors: ThemeColor,
    ) -> (Vec<DiffSpanHighlight>, Vec<DiffDecoration>) {
        let (spans, decorations) = self.build_highlights_shared(colors);
        (spans.as_ref().clone(), decorations.as_ref().clone())
    }

    pub fn build_highlights_shared(
        &mut self,
        colors: ThemeColor,
    ) -> (Arc<Vec<DiffSpanHighlight>>, Arc<Vec<DiffDecoration>>) {
        let has_selection_hl = !self.selection_matches.is_empty()
            && (self.selection_matches.len() > 1 || !self.multi_selected.is_empty());
        let has_left_hl = self.left.open && !self.left.matches.is_empty();
        let has_right_hl = self.right.open && !self.right.matches.is_empty();
        if !has_selection_hl && !has_left_hl && !has_right_hl {
            self.cached_highlights = None;
            return (Arc::new(Vec::new()), Arc::new(Vec::new()));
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
            return (Arc::clone(&cached.spans), Arc::clone(&cached.decorations));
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
                            m.position.path(),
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
                                m.position.path(),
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

        let spans = Arc::new(spans);
        let decorations = Arc::new(decorations);
        self.cached_highlights = Some(CachedDiffHighlights {
            key,
            spans: Arc::clone(&spans),
            decorations: Arc::clone(&decorations),
        });
        (spans, decorations)
    }
}
