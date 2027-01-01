mod parser;
pub mod projection;
pub mod search;
pub mod selection;
pub mod style_merge;
mod two_texts;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::types::{DiffInlineUnit, DiffLinePosition, DiffSide, LineKind, truncate_display_line};

#[cfg(test)]
use parser::MAX_INLINE_DIFF_LINE_BYTES;
#[cfg(test)]
use parser::compute_inline_pair_diff;
use parser::compute_inline_pair_diff_with_limit;
pub use parser::{parse_hunk_header, parse_unified_patch};
pub(crate) use projection::{CachedFileProjection, project_document_incremental};
pub use projection::{
    DisplayRow, DisplayRowKind, ProjectedDiff, ProjectionOptions, SplitCell, project_document,
};
pub use search::{
    DiffSearchMatch, DiffSearchOptions, has_word_boundaries, is_word_char, search_document,
    search_line, search_lines,
};
pub use selection::{DiffSelection, DiffTextAnchor, extract_selected_text, word_range};
pub use style_merge::{StyleLayer, merge_line_intervals};
pub use two_texts::{
    build_editable_diff_file, build_unified_patch_from_texts, copy_hunk_between_texts,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffFileStatus {
    Added,
    #[default]
    Modified,
    Deleted,
    Renamed,
    Copied,
    Unchanged,
    Conflicted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExpandDirection {
    Up(usize),
    Down(usize),
    All,
}

/// A single source line belonging to a diff hunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffSourceLine {
    pub kind: LineKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: Arc<str>,
    pub word_highlights: SmallVec<[Range<usize>; 4]>,
}

/// A contiguous hunk in a unified diff document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub header: String,
    pub lines: Vec<DiffSourceLine>,
}

/// Extra context lines revealed inside a gap between consecutive hunks
/// (or above the first hunk / below the last hunk).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExpandedGap {
    pub from_top: Vec<DiffSourceLine>,
    pub from_bottom: Vec<DiffSourceLine>,
    pub fully_expanded: bool,
}

/// Expansion progress for an unchanged context run folded inside a single hunk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InHunkFoldState {
    pub from_top: usize,
    pub from_bottom: usize,
    pub fully_expanded: bool,
}

/// Normalized representation of one changed file inside a [`DiffDocument`].
#[derive(Clone, Debug)]
pub struct DiffDocumentFile {
    pub path: String,
    pub old_path: Option<String>,
    pub status: DiffFileStatus,
    pub added: u32,
    pub removed: u32,
    pub is_binary: bool,
    pub is_large: bool,
    pub size_bytes: u64,
    pub hunks: Vec<DiffHunk>,
    pub viewed: bool,
    pub collapsed: bool,
    pub full_old_lines: Option<Arc<Vec<Arc<str>>>>,
    pub full_new_lines: Option<Arc<Vec<Arc<str>>>>,
    pub expanded_gaps: HashMap<usize, ExpandedGap>,
    pub expanded_hunk_folds: HashMap<(usize, usize), InHunkFoldState>,
    pub language: Option<String>,
    pub(crate) inline_highlights_key: Option<(Option<DiffInlineUnit>, usize)>,
}

impl DiffDocumentFile {
    /// Returns `true` when both files carry identical diff content, ignoring
    /// viewer-only UI state (`viewed`, `collapsed`, expanded context folds, and
    /// inline highlight caches).
    pub fn has_same_diff_content(&self, other: &Self) -> bool {
        self.path == other.path
            && self.old_path == other.old_path
            && self.status == other.status
            && self.added == other.added
            && self.removed == other.removed
            && self.is_binary == other.is_binary
            && self.is_large == other.is_large
            && self.size_bytes == other.size_bytes
            && self.hunks.len() == other.hunks.len()
            && self.hunks.iter().zip(&other.hunks).all(|(a, b)| {
                a.old_start == b.old_start
                    && a.old_count == b.old_count
                    && a.new_start == b.new_start
                    && a.new_count == b.new_count
                    && a.header == b.header
                    && a.lines.len() == b.lines.len()
                    && a.lines.iter().zip(&b.lines).all(|(la, lb)| {
                        la.kind == lb.kind
                            && la.old_line == lb.old_line
                            && la.new_line == lb.new_line
                            && la.text == lb.text
                    })
            })
    }

    pub fn parse(patch: &str) -> Result<Vec<Self>, String> {
        Ok(parse_unified_patch(patch))
    }

    pub fn unchanged(path: impl Into<String>, text: &str) -> Self {
        Self::from_source(path, text)
    }

    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = Some(language.into());
        self
    }

    pub fn from_source(path: impl Into<String>, text: &str) -> Self {
        let status = if crate::conflict::ThreeWayConflictModel::has_conflict_markers(text) {
            DiffFileStatus::Conflicted
        } else {
            DiffFileStatus::Unchanged
        };
        let lines: Vec<DiffSourceLine> = text
            .lines()
            .enumerate()
            .map(|(ix, raw)| {
                let clean = raw.trim_end_matches('\r');
                DiffSourceLine {
                    kind: LineKind::Context,
                    old_line: Some(ix + 1),
                    new_line: Some(ix + 1),
                    text: Arc::from(truncate_display_line(clean).as_ref()),
                    word_highlights: SmallVec::new(),
                }
            })
            .collect();
        let line_count = lines.len();
        let hunks = if lines.is_empty() {
            Vec::new()
        } else {
            vec![DiffHunk {
                old_start: 1,
                old_count: line_count,
                new_start: 1,
                new_count: line_count,
                header: format!("@@ -1,{line_count} +1,{line_count} @@"),
                lines,
            }]
        };
        let full_lines: Arc<Vec<Arc<str>>> = Arc::new(
            text.lines()
                .map(|raw| Arc::from(truncate_display_line(raw.trim_end_matches('\r')).as_ref()))
                .collect(),
        );
        Self {
            path: path.into(),
            old_path: None,
            status,
            added: 0,
            removed: 0,
            is_binary: false,
            is_large: false,
            size_bytes: text.len() as u64,
            hunks,
            viewed: false,
            collapsed: false,
            full_old_lines: Some(Arc::clone(&full_lines)),
            full_new_lines: Some(full_lines),
            expanded_gaps: HashMap::new(),
            expanded_hunk_folds: HashMap::new(),
            language: None,
            inline_highlights_key: None,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn status(&self) -> DiffFileStatus {
        self.status
    }

    pub fn additions(&self) -> usize {
        self.added as usize
    }

    pub fn deletions(&self) -> usize {
        self.removed as usize
    }

    pub fn has_changes(&self) -> bool {
        self.added > 0 || self.removed > 0
    }

    pub fn is_binary(&self) -> bool {
        self.is_binary
    }

    /// Returns the largest 1-based line number present on either side of this file.
    pub fn max_line_number(&self) -> usize {
        let mut max_line = 1usize;
        if let Some(lines) = self.full_old_lines.as_deref() {
            max_line = max_line.max(lines.len());
        }
        if let Some(lines) = self.full_new_lines.as_deref() {
            max_line = max_line.max(lines.len());
        }
        for hunk in &self.hunks {
            max_line = max_line.max(hunk.old_start + hunk.old_count.saturating_sub(1));
            max_line = max_line.max(hunk.new_start + hunk.new_count.saturating_sub(1));
            for line in &hunk.lines {
                if let Some(o) = line.old_line {
                    max_line = max_line.max(o);
                }
                if let Some(n) = line.new_line {
                    max_line = max_line.max(n);
                }
            }
        }
        for gap in self.expanded_gaps.values() {
            for line in gap.from_top.iter().chain(gap.from_bottom.iter()) {
                if let Some(o) = line.old_line {
                    max_line = max_line.max(o);
                }
                if let Some(n) = line.new_line {
                    max_line = max_line.max(n);
                }
            }
        }
        max_line
    }

    /// Hard cap on synthetic full-file line arrays populated from patch hunks to
    /// prevent OOM panics on malformed/extreme `@@` line numbers.
    const MAX_FULL_LINES_CAPACITY: usize = 2_000_000;

    /// Populates `full_old_lines` / `full_new_lines` directly from this file's
    /// hunks (using cheap `Arc<str>` clones) without re-parsing a full patch.
    /// Call only when the hunks were parsed from a full-context patch.
    pub fn populate_full_lines_from_hunks(&mut self) {
        if self.full_new_lines.is_some() || self.hunks.is_empty() {
            return;
        }
        let mut old_cap = 0usize;
        let mut new_cap = 0usize;
        for hunk in &self.hunks {
            old_cap = old_cap.max(hunk.old_start.saturating_add(hunk.old_count));
            new_cap = new_cap.max(hunk.new_start.saturating_add(hunk.new_count));
        }
        let mut old_lines: Vec<Arc<str>> =
            Vec::with_capacity(old_cap.min(Self::MAX_FULL_LINES_CAPACITY));
        let mut new_lines: Vec<Arc<str>> =
            Vec::with_capacity(new_cap.min(Self::MAX_FULL_LINES_CAPACITY));
        for hunk in &self.hunks {
            for line in &hunk.lines {
                if let Some(o) = line.old_line
                    && o > 0
                    && o <= Self::MAX_FULL_LINES_CAPACITY
                {
                    if old_lines.len() < o {
                        old_lines.resize_with(o, || Arc::from(""));
                    }
                    old_lines[o - 1] = Arc::clone(&line.text);
                }
                if let Some(n) = line.new_line
                    && n > 0
                    && n <= Self::MAX_FULL_LINES_CAPACITY
                {
                    if new_lines.len() < n {
                        new_lines.resize_with(n, || Arc::from(""));
                    }
                    new_lines[n - 1] = Arc::clone(&line.text);
                }
            }
        }
        if !old_lines.is_empty() {
            self.full_old_lines = Some(Arc::new(old_lines));
        }
        if !new_lines.is_empty() {
            self.full_new_lines = Some(Arc::new(new_lines));
        }
    }

    /// Populates `full_old_lines` / `full_new_lines` from an already-parsed
    /// full-context `DiffFile`, avoiding repeated patch re-parsing in loops.
    pub fn populate_full_lines_from_parsed(&mut self, matched: &Self) {
        let mut old_lines: Vec<Arc<str>> = Vec::new();
        let mut new_lines: Vec<Arc<str>> = Vec::new();
        for hunk in &matched.hunks {
            for line in &hunk.lines {
                if let Some(o) = line.old_line
                    && o > 0
                    && o <= Self::MAX_FULL_LINES_CAPACITY
                {
                    if old_lines.len() < o {
                        old_lines.resize_with(o, || Arc::from(""));
                    }
                    old_lines[o - 1] = Arc::clone(&line.text);
                }
                if let Some(n) = line.new_line
                    && n > 0
                    && n <= Self::MAX_FULL_LINES_CAPACITY
                {
                    if new_lines.len() < n {
                        new_lines.resize_with(n, || Arc::from(""));
                    }
                    new_lines[n - 1] = Arc::clone(&line.text);
                }
            }
        }
        if !old_lines.is_empty() {
            self.full_old_lines = Some(Arc::new(old_lines));
        }
        if !new_lines.is_empty() {
            self.full_new_lines = Some(Arc::new(new_lines));
        }
    }

    /// Populates `full_old_lines` / `full_new_lines` from a full-context patch
    /// (`FileDiff::full_patch`) so collapsed context gaps expand synchronously.
    pub fn populate_full_lines_from_patch(&mut self, full_patch: &str) {
        if full_patch.is_empty() {
            return;
        }
        let parsed = parse_unified_patch(full_patch);
        let Some(matched) = parsed.iter().find(|f| f.path == self.path).or_else(|| {
            (parsed.len() == 1 && (parsed[0].path.is_empty() || self.path.is_empty()))
                .then_some(&parsed[0])
        }) else {
            return;
        };
        self.populate_full_lines_from_parsed(matched);
    }

    /// Recomputes intra-line `word_highlights` on adjacent Removed/Added runs.
    pub fn recompute_inline_highlights(&mut self, unit: Option<DiffInlineUnit>) {
        self.recompute_inline_highlights_with_limit(unit, parser::MAX_INLINE_DIFF_LINE_BYTES);
    }

    /// Recomputes intra-line `word_highlights` using a custom byte-length limit.
    pub fn recompute_inline_highlights_with_limit(
        &mut self,
        unit: Option<DiffInlineUnit>,
        max_line_bytes: usize,
    ) {
        let key = (unit, max_line_bytes);
        if self.inline_highlights_key == Some(key) {
            return;
        }
        self.inline_highlights_key = Some(key);
        for hunk in &mut self.hunks {
            for line in &mut hunk.lines {
                line.word_highlights.clear();
            }
        }
        let Some(unit) = unit else {
            return;
        };
        if self.is_binary || self.is_large {
            return;
        }
        for hunk in &mut self.hunks {
            let lines = &mut hunk.lines;
            let mut ix = 0usize;
            while ix < lines.len() {
                let rem_start = ix;
                while ix < lines.len() && lines[ix].kind == LineKind::Removed {
                    ix += 1;
                }
                let rem_end = ix;
                let add_start = ix;
                while ix < lines.len() && lines[ix].kind == LineKind::Added {
                    ix += 1;
                }
                let add_end = ix;
                if rem_start == rem_end || add_start == add_end {
                    if rem_start == ix {
                        ix += 1;
                    }
                    continue;
                }
                let pairs = (rem_end - rem_start).min(add_end - add_start);
                for offset in 0..pairs {
                    let (old_hi, new_hi) = compute_inline_pair_diff_with_limit(
                        lines[rem_start + offset].text.as_ref(),
                        lines[add_start + offset].text.as_ref(),
                        unit,
                        max_line_bytes,
                    );
                    lines[rem_start + offset].word_highlights = old_hi;
                    lines[add_start + offset].word_highlights = new_hi;
                }
            }
        }
    }
    pub fn with_full_lines(
        mut self,
        old_lines: Option<Arc<Vec<Arc<str>>>>,
        new_lines: Option<Arc<Vec<Arc<str>>>>,
    ) -> Self {
        self.full_old_lines = old_lines;
        self.full_new_lines = new_lines;
        self
    }

    pub fn has_line(&self, pos: &DiffLinePosition) -> bool {
        if self.path != pos.path() {
            return false;
        }
        self.line_text(pos.side(), pos.line()).is_some()
    }

    pub fn line_text(&self, side: DiffSide, line: usize) -> Option<&str> {
        fn find_in(lines: &[DiffSourceLine], side: DiffSide, line: usize) -> Option<&str> {
            lines.iter().find_map(|item| {
                let matched = match side {
                    DiffSide::Original => item.old_line == Some(line),
                    DiffSide::Modified => item.new_line == Some(line),
                };
                matched.then_some(item.text.as_ref())
            })
        }
        for hunk in &self.hunks {
            if let Some(text) = find_in(&hunk.lines, side, line) {
                return Some(text);
            }
        }
        for gap in self.expanded_gaps.values() {
            if let Some(text) = find_in(&gap.from_top, side, line) {
                return Some(text);
            }
            if let Some(text) = find_in(&gap.from_bottom, side, line) {
                return Some(text);
            }
        }
        let full = match side {
            DiffSide::Original => self.full_old_lines.as_deref(),
            DiffSide::Modified => self.full_new_lines.as_deref(),
        };
        if let Some(lines) = full
            && let Some(idx) = line.checked_sub(1)
            && let Some(text) = lines.get(idx)
        {
            return Some(text.as_ref());
        }
        None
    }

    /// Returns ordered `(1-based line_no, text)` source lines for one side.
    ///
    /// Prefers `full_old_lines` / `full_new_lines` when present so syntax
    /// highlighting parses a complete, valid file independently for each side;
    /// otherwise collects hunk and expanded-gap lines belonging to `side`.
    pub fn side_source_lines(&self, side: DiffSide) -> Vec<(usize, &str)> {
        let full = match side {
            DiffSide::Original => self.full_old_lines.as_deref(),
            DiffSide::Modified => self.full_new_lines.as_deref(),
        };
        if let Some(lines) = full
            && !lines.is_empty()
        {
            return lines
                .iter()
                .enumerate()
                .map(|(ix, line)| (ix + 1, line.as_ref()))
                .collect();
        }
        let mut out: Vec<(usize, &str)> = Vec::new();
        fn push_line<'a>(
            out: &mut Vec<(usize, &'a str)>,
            side: DiffSide,
            line: &'a DiffSourceLine,
        ) {
            let (line_no, include) = match side {
                DiffSide::Original => (line.old_line, line.kind != LineKind::Added),
                DiffSide::Modified => (line.new_line, line.kind != LineKind::Removed),
            };
            if include && let Some(no) = line_no {
                out.push((no, line.text.as_ref()));
            }
        }
        for hunk in &self.hunks {
            for line in &hunk.lines {
                push_line(&mut out, side, line);
            }
        }
        for gap in self.expanded_gaps.values() {
            for line in &gap.from_top {
                push_line(&mut out, side, line);
            }
            for line in &gap.from_bottom {
                push_line(&mut out, side, line);
            }
        }
        out.sort_unstable_by_key(|(no, _)| *no);
        out.dedup_by_key(|(no, _)| *no);
        out
    }

    pub fn source_lines(&self) -> Vec<(DiffLinePosition, &str)> {
        let mut out = Vec::new();
        for hunk in &self.hunks {
            for line in &hunk.lines {
                match line.kind {
                    LineKind::Context => {
                        if let Some(n) = line.new_line {
                            out.push((
                                DiffLinePosition::new(self.path.clone(), DiffSide::Modified, n),
                                line.text.as_ref(),
                            ));
                        }
                    }
                    LineKind::Added => {
                        if let Some(n) = line.new_line {
                            out.push((
                                DiffLinePosition::new(self.path.clone(), DiffSide::Modified, n),
                                line.text.as_ref(),
                            ));
                        }
                    }
                    LineKind::Removed => {
                        if let Some(o) = line.old_line {
                            out.push((
                                DiffLinePosition::new(self.path.clone(), DiffSide::Original, o),
                                line.text.as_ref(),
                            ));
                        }
                    }
                }
            }
        }
        out
    }

    /// Computes the `(old_start, new_start, line_count)` of a collapsed context gap.
    /// Gap index `gap_ix` sits between `hunk[gap_ix - 1]` and `hunk[gap_ix]`,
    /// or before `hunk[0]` when `gap_ix == 0`, or after the last hunk when
    /// `gap_ix == hunks.len()`.
    pub fn gap_bounds(&self, gap_ix: usize) -> Option<(usize, usize, usize)> {
        if self.hunks.is_empty() {
            return None;
        }
        if gap_ix == 0 {
            let first = &self.hunks[0];
            let hidden = first
                .old_start
                .saturating_sub(1)
                .min(first.new_start.saturating_sub(1));
            return (hidden > 0).then_some((1, 1, hidden));
        }
        if gap_ix < self.hunks.len() {
            let prev = &self.hunks[gap_ix - 1];
            let curr = &self.hunks[gap_ix];
            let prev_old_end = prev.old_start + prev.old_count;
            let prev_new_end = prev.new_start + prev.new_count;
            let hidden_old = curr.old_start.saturating_sub(prev_old_end);
            let hidden_new = curr.new_start.saturating_sub(prev_new_end);
            let hidden = hidden_old.max(hidden_new);
            return (hidden > 0).then_some((prev_old_end, prev_new_end, hidden));
        }
        if gap_ix == self.hunks.len() {
            let last = self.hunks.last()?;
            let total_new = self.full_new_lines.as_ref().map(|v| v.len())?;
            let after_new = last.new_start + last.new_count;
            let after_old = last.old_start + last.old_count;
            let hidden = total_new.saturating_add(1).saturating_sub(after_new);
            return (hidden > 0).then_some((after_old, after_new, hidden));
        }
        None
    }

    pub fn inject_expanded_gap(&mut self, gap_ix: usize, lines: Vec<DiffSourceLine>) -> bool {
        if lines.is_empty() {
            return false;
        }
        let gap = self.expanded_gaps.entry(gap_ix).or_default();
        gap.from_top = lines;
        gap.from_bottom.clear();
        gap.fully_expanded = true;
        true
    }

    pub fn expand_context_gap(&mut self, gap_ix: usize, direction: ExpandDirection) -> bool {
        let Some((old_start, new_start, total_hidden)) = self.gap_bounds(gap_ix) else {
            return false;
        };
        let Some(new_lines) = self.full_new_lines.clone() else {
            return false;
        };
        let gap = self.expanded_gaps.entry(gap_ix).or_default();
        if gap.fully_expanded {
            return false;
        }
        let already_top = gap.from_top.len();
        let already_bottom = gap.from_bottom.len();
        let remaining = total_hidden.saturating_sub(already_top + already_bottom);
        if remaining == 0 {
            gap.fully_expanded = true;
            return false;
        }

        let make_line = |offset: usize| -> Option<DiffSourceLine> {
            let new_no = new_start + offset;
            let old_no = old_start + offset;
            let text = new_lines.get(new_no.checked_sub(1)?)?.clone();
            Some(DiffSourceLine {
                kind: LineKind::Context,
                old_line: Some(old_no),
                new_line: Some(new_no),
                text,
                word_highlights: SmallVec::new(),
            })
        };

        match direction {
            ExpandDirection::All => {
                for offset in already_top..(total_hidden - already_bottom) {
                    if let Some(line) = make_line(offset) {
                        gap.from_top.push(line);
                    }
                }
                gap.fully_expanded = true;
            }
            ExpandDirection::Down(count) => {
                let take = count.min(remaining);
                for offset in already_top..(already_top + take) {
                    if let Some(line) = make_line(offset) {
                        gap.from_top.push(line);
                    }
                }
                if gap.from_top.len() + gap.from_bottom.len() >= total_hidden {
                    gap.fully_expanded = true;
                }
            }
            ExpandDirection::Up(count) => {
                let take = count.min(remaining);
                let end = total_hidden - already_bottom;
                let start = end - take;
                let mut prepended = Vec::with_capacity(take);
                for offset in start..end {
                    if let Some(line) = make_line(offset) {
                        prepended.push(line);
                    }
                }
                prepended.append(&mut gap.from_bottom);
                gap.from_bottom = prepended;
                if gap.from_top.len() + gap.from_bottom.len() >= total_hidden {
                    gap.fully_expanded = true;
                }
            }
        }
        true
    }

    /// Expands an unchanged context run folded inside a single hunk.
    pub fn expand_in_hunk_fold(
        &mut self,
        hunk_ix: usize,
        fold_start: usize,
        total_foldable: usize,
        direction: ExpandDirection,
    ) -> bool {
        if total_foldable == 0 {
            return false;
        }
        let fold = self
            .expanded_hunk_folds
            .entry((hunk_ix, fold_start))
            .or_default();
        if fold.fully_expanded {
            return false;
        }
        let remaining = total_foldable.saturating_sub(fold.from_top + fold.from_bottom);
        if remaining == 0 {
            fold.fully_expanded = true;
            return false;
        }
        match direction {
            ExpandDirection::All => {
                fold.fully_expanded = true;
            }
            ExpandDirection::Down(count) => {
                let take = count.min(remaining);
                fold.from_top = (fold.from_top + take).min(total_foldable - fold.from_bottom);
                if fold.from_top + fold.from_bottom >= total_foldable {
                    fold.fully_expanded = true;
                }
            }
            ExpandDirection::Up(count) => {
                let take = count.min(remaining);
                fold.from_bottom = (fold.from_bottom + take).min(total_foldable - fold.from_top);
                if fold.from_top + fold.from_bottom >= total_foldable {
                    fold.fully_expanded = true;
                }
            }
        }
        true
    }

    pub fn expand_all_context(&mut self) {
        if self.full_new_lines.is_some() {
            let gap_count = self.hunks.len().saturating_add(1);
            for gap_ix in 0..gap_count {
                self.expand_context_gap(gap_ix, ExpandDirection::All);
            }
        }
        self.expanded_hunk_folds.clear();
    }

    pub fn collapse_all_context(&mut self) {
        self.expanded_gaps.clear();
        self.expanded_hunk_folds.clear();
    }

    /// Expands whichever in-hunk fold or between-hunk gap currently hides `pos`.
    pub fn expand_for_line(
        &mut self,
        pos: &DiffLinePosition,
        context_lines: Option<usize>,
        min_collapsed_lines: usize,
    ) -> bool {
        if self.path != pos.path() {
            return false;
        }
        let target_side = pos.side();
        let target_line = pos.line();
        if let Some(ctx) = context_lines {
            let mut to_expand = Vec::new();
            for (hunk_ix, hunk) in self.hunks.iter().enumerate() {
                let mut ix = 0usize;
                while ix < hunk.lines.len() {
                    if hunk.lines[ix].kind != LineKind::Context {
                        ix += 1;
                        continue;
                    }
                    let run_start = ix;
                    while ix < hunk.lines.len() && hunk.lines[ix].kind == LineKind::Context {
                        ix += 1;
                    }
                    let run_end = ix;
                    let keep_top = if run_start > 0 { ctx } else { 0 };
                    let keep_bottom = if run_end < hunk.lines.len() { ctx } else { 0 };
                    let fold_start = run_start + keep_top;
                    let fold_end = run_end.saturating_sub(keep_bottom);
                    let total_foldable = fold_end.saturating_sub(fold_start);
                    if total_foldable < min_collapsed_lines || fold_end <= fold_start {
                        continue;
                    }
                    let contains_target =
                        hunk.lines[fold_start..fold_end]
                            .iter()
                            .any(|l| match target_side {
                                DiffSide::Original => l.old_line == Some(target_line),
                                DiffSide::Modified => l.new_line == Some(target_line),
                            });
                    if contains_target {
                        to_expand.push((hunk_ix, fold_start, total_foldable));
                    }
                }
            }
            if !to_expand.is_empty() {
                let mut changed = false;
                for (hunk_ix, fold_start, total) in to_expand {
                    changed |=
                        self.expand_in_hunk_fold(hunk_ix, fold_start, total, ExpandDirection::All);
                }
                return changed;
            }
        }
        let gap_count = self.hunks.len().saturating_add(1);
        for gap_ix in 0..gap_count {
            let Some((old_start, new_start, hidden)) = self.gap_bounds(gap_ix) else {
                continue;
            };
            let matches = match target_side {
                DiffSide::Original => target_line >= old_start && target_line < old_start + hidden,
                DiffSide::Modified => target_line >= new_start && target_line < new_start + hidden,
            };
            if matches {
                return self.expand_context_gap(gap_ix, ExpandDirection::All);
            }
        }
        false
    }
}

/// Multi-file diff document backing GitHunk's native diff viewer.
#[derive(Clone, Debug, Default)]
pub struct DiffDocument {
    files: Vec<DiffDocumentFile>,
}

impl From<Vec<DiffDocumentFile>> for DiffDocument {
    fn from(files: Vec<DiffDocumentFile>) -> Self {
        Self::new(files)
    }
}

impl DiffDocument {
    pub fn new(files: Vec<DiffDocumentFile>) -> Self {
        Self { files }
    }

    pub fn empty() -> Self {
        Self { files: Vec::new() }
    }

    pub fn from_patch(patch: &str) -> Self {
        Self {
            files: parse_unified_patch(patch),
        }
    }

    pub fn files(&self) -> &[DiffDocumentFile] {
        &self.files
    }

    pub fn files_mut(&mut self) -> &mut [DiffDocumentFile] {
        &mut self.files
    }

    pub fn extend_files(&mut self, files: impl IntoIterator<Item = DiffDocumentFile>) {
        self.files.extend(files);
    }

    pub fn sort_files_by_order(&mut self, order: &[String]) {
        if self.files.len() <= 1 || order.is_empty() {
            return;
        }
        let rank: HashMap<&str, usize> = order
            .iter()
            .enumerate()
            .map(|(ix, path)| (path.as_str(), ix))
            .collect();
        self.files
            .sort_by_key(|f| rank.get(f.path.as_str()).copied().unwrap_or(usize::MAX));
    }

    pub fn file(&self, path: &str) -> Option<&DiffDocumentFile> {
        self.files.iter().find(|f| f.path == path)
    }

    pub fn set_file_viewed(&mut self, path: &str, viewed: bool) -> bool {
        let Some(file) = self.files.iter_mut().find(|f| f.path == path) else {
            return false;
        };
        if file.viewed == viewed && file.collapsed == viewed {
            return false;
        }
        file.viewed = viewed;
        file.collapsed = viewed;
        true
    }

    pub fn toggle_file_collapsed(&mut self, path: &str) -> bool {
        let Some(file) = self.files.iter_mut().find(|f| f.path == path) else {
            return false;
        };
        file.collapsed = !file.collapsed;
        true
    }

    pub fn has_line(&self, pos: &DiffLinePosition) -> bool {
        self.file(pos.path()).is_some_and(|f| f.has_line(pos))
    }

    pub fn expand_context_gap(
        &mut self,
        file_ix: usize,
        gap_ix: usize,
        direction: ExpandDirection,
    ) -> bool {
        self.files
            .get_mut(file_ix)
            .is_some_and(|f| f.expand_context_gap(gap_ix, direction))
    }

    pub fn inject_expanded_gap(
        &mut self,
        file_ix: usize,
        gap_ix: usize,
        lines: Vec<DiffSourceLine>,
    ) -> bool {
        self.files
            .get_mut(file_ix)
            .is_some_and(|f| f.inject_expanded_gap(gap_ix, lines))
    }

    pub fn expand_in_hunk_fold(
        &mut self,
        file_ix: usize,
        hunk_ix: usize,
        fold_start: usize,
        total_foldable: usize,
        direction: ExpandDirection,
    ) -> bool {
        self.files
            .get_mut(file_ix)
            .is_some_and(|f| f.expand_in_hunk_fold(hunk_ix, fold_start, total_foldable, direction))
    }
}

#[cfg(test)]
mod tests;
