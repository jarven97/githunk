pub mod conflicts;
mod parser;
pub mod projection;
pub mod selection;
pub mod style_merge;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::diff::FileDiff;
use crate::diff_engine::truncate_display_line;
use crate::diff_row::{DiffRow, LineKind};
use crate::diff_types::{DiffInlineUnit, DiffLinePosition, DiffSide};

pub use conflicts::{
    DiffConflictBlock, DiffConflictResolution, parse_conflict_blocks, resolve_conflict_text,
};
use parser::{all_lines_added, all_lines_removed, compute_inline_pair_diff};
pub use parser::{parse_hunk_header, parse_unified_patch};
pub use projection::{
    DisplayRow, DisplayRowKind, ProjectedDiff, ProjectionOptions, SplitCell, project_document,
};
pub use selection::{DiffSelection, DiffTextAnchor, extract_selected_text};
pub use style_merge::{StyleLayer, merge_line_intervals};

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
    pub conflicts: Vec<DiffConflictBlock>,
    pub raw_conflict_text: Option<Arc<String>>,
    pub language: Option<String>,
}

impl DiffDocumentFile {
    pub fn parse(patch: &str) -> Result<Vec<Self>, String> {
        Ok(parse_unified_patch(patch))
    }

    pub fn unchanged(path: impl Into<String>, text: &str) -> Self {
        Self::from_source(path, text)
    }

    pub fn parse_conflicts(path: impl Into<String>, text: &str) -> Result<Self, String> {
        let conflicts = parse_conflict_blocks(text);
        if conflicts.is_empty() {
            return Err("no conflict markers found".to_owned());
        }
        Ok(Self::from_source(path, text))
    }

    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = Some(language.into());
        self
    }

    pub fn from_source(path: impl Into<String>, text: &str) -> Self {
        let conflicts = parse_conflict_blocks(text);
        let status = if conflicts.is_empty() {
            DiffFileStatus::Unchanged
        } else {
            DiffFileStatus::Conflicted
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
            conflicts,
            raw_conflict_text: Some(Arc::new(text.to_owned())),
            language: None,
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

    pub fn conflicts(&self) -> &[DiffConflictBlock] {
        &self.conflicts
    }

    pub fn has_changes(&self) -> bool {
        self.added > 0 || self.removed > 0
    }

    pub fn is_binary(&self) -> bool {
        self.is_binary
    }

    /// Populates `full_old_lines` / `full_new_lines` from a full-context patch
    /// (`FileDiff::full_patch`) so collapsed context gaps expand synchronously.
    pub fn populate_full_lines_from_patch(&mut self, full_patch: &str) {
        if full_patch.is_empty() {
            return;
        }
        let parsed = parse_unified_patch(full_patch);
        let Some(matched) = parsed
            .iter()
            .find(|f| f.path == self.path)
            .or_else(|| parsed.first())
        else {
            return;
        };
        let mut old_lines: Vec<Arc<str>> = Vec::new();
        let mut new_lines: Vec<Arc<str>> = Vec::new();
        for hunk in &matched.hunks {
            for line in &hunk.lines {
                if let Some(o) = line.old_line {
                    if old_lines.len() < o {
                        old_lines.resize_with(o, || Arc::from(""));
                    }
                    old_lines[o - 1] = Arc::clone(&line.text);
                }
                if let Some(n) = line.new_line {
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

    /// Recomputes intra-line `word_highlights` on adjacent Removed/Added runs.
    pub fn recompute_inline_highlights(&mut self, unit: Option<DiffInlineUnit>) {
        for hunk in &mut self.hunks {
            let lines = &mut hunk.lines;
            for line in lines.iter_mut() {
                line.word_highlights.clear();
            }
            let Some(unit) = unit else {
                continue;
            };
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
                    let old_text = lines[rem_start + offset].text.clone();
                    let new_text = lines[add_start + offset].text.clone();
                    let (old_hi, new_hi) = compute_inline_pair_diff(&old_text, &new_text, unit);
                    lines[rem_start + offset].word_highlights = old_hi;
                    lines[add_start + offset].word_highlights = new_hi;
                }
            }
        }
    }
    pub fn from_file_diff(diff: &FileDiff) -> Self {
        let path = diff.path.to_string_lossy().into_owned();
        let old_path = diff
            .old_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned());
        let mut hunks: Vec<DiffHunk> = Vec::new();
        let mut is_binary = false;
        let mut is_large = false;
        let mut size_bytes = 0u64;

        for row in diff.rows.iter() {
            match row {
                DiffRow::HunkHeader { header_text, .. } => {
                    let (old_start, old_count, new_start, new_count) =
                        parse_hunk_header(header_text).unwrap_or((1, 0, 1, 0));
                    hunks.push(DiffHunk {
                        old_start,
                        old_count,
                        new_start,
                        new_count,
                        header: header_text.clone(),
                        lines: Vec::new(),
                    });
                }
                DiffRow::CodeLine {
                    old_line,
                    new_line,
                    kind,
                    content,
                    word_highlights,
                } => {
                    if hunks.is_empty() {
                        hunks.push(DiffHunk {
                            old_start: old_line.map_or(1, |n| n as usize),
                            old_count: 0,
                            new_start: new_line.map_or(1, |n| n as usize),
                            new_count: 0,
                            header: "@@ -1,0 +1,0 @@".to_owned(),
                            lines: Vec::new(),
                        });
                    }
                    let hunk = hunks.last_mut().expect("hunk exists");
                    if *kind != LineKind::Added {
                        hunk.old_count =
                            hunk.old_count
                                .max(old_line.map_or(0, |n| {
                                    (n as usize).saturating_sub(hunk.old_start) + 1
                                }));
                    }
                    if *kind != LineKind::Removed {
                        hunk.new_count =
                            hunk.new_count
                                .max(new_line.map_or(0, |n| {
                                    (n as usize).saturating_sub(hunk.new_start) + 1
                                }));
                    }
                    hunk.lines.push(DiffSourceLine {
                        kind: *kind,
                        old_line: old_line.map(|n| n as usize),
                        new_line: new_line.map(|n| n as usize),
                        text: Arc::clone(content),
                        word_highlights: word_highlights.clone(),
                    });
                }
                DiffRow::LargeFileNotice {
                    size_bytes: sz,
                    is_binary: bin,
                } => {
                    size_bytes = *sz;
                    if *bin {
                        is_binary = true;
                    } else {
                        is_large = true;
                    }
                }
                DiffRow::FileHeader { .. }
                | DiffRow::CollapsedContext { .. }
                | DiffRow::SubmoduleSummary { .. } => {}
            }
        }

        if hunks.is_empty()
            && !is_binary
            && !is_large
            && !diff.patch.is_empty()
            && let Some(mut parsed) = parse_unified_patch(&diff.patch).into_iter().next()
        {
            parsed.path = path;
            parsed.old_path = old_path;
            parsed.added = diff.added;
            parsed.removed = diff.removed;
            return parsed;
        }

        let status = if diff.old_path.is_some() {
            DiffFileStatus::Renamed
        } else if diff.added > 0 && diff.removed == 0 && all_lines_added(&hunks) {
            DiffFileStatus::Added
        } else if diff.removed > 0 && diff.added == 0 && all_lines_removed(&hunks) {
            DiffFileStatus::Deleted
        } else if diff.added == 0
            && diff.removed == 0
            && hunks.is_empty()
            && !is_binary
            && !is_large
        {
            DiffFileStatus::Unchanged
        } else {
            DiffFileStatus::Modified
        };

        Self {
            path,
            old_path,
            status,
            added: diff.added,
            removed: diff.removed,
            is_binary,
            is_large,
            size_bytes,
            hunks,
            viewed: false,
            collapsed: false,
            full_old_lines: None,
            full_new_lines: None,
            expanded_gaps: HashMap::new(),
            conflicts: Vec::new(),
            raw_conflict_text: None,
            language: None,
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
        None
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

    pub fn from_file_diff(diff: &FileDiff) -> Self {
        Self {
            files: vec![DiffDocumentFile::from_file_diff(diff)],
        }
    }

    pub fn files(&self) -> &[DiffDocumentFile] {
        &self.files
    }

    pub fn files_mut(&mut self) -> &mut [DiffDocumentFile] {
        &mut self.files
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
}

#[cfg(test)]
mod tests;
