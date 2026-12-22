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
use crate::diff_types::{DiffLinePosition, DiffSide};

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
}

impl DiffDocumentFile {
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

fn all_lines_added(hunks: &[DiffHunk]) -> bool {
    !hunks.is_empty()
        && hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .all(|l| l.kind == LineKind::Added)
}

fn all_lines_removed(hunks: &[DiffHunk]) -> bool {
    !hunks.is_empty()
        && hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .all(|l| l.kind == LineKind::Removed)
}

fn strip_prefix_path(raw: &str) -> String {
    let trimmed = raw.trim().split('\t').next().unwrap_or("").trim();
    if trimmed == "/dev/null" {
        return String::new();
    }
    trimmed
        .strip_prefix("a/")
        .or_else(|| trimmed.strip_prefix("b/"))
        .unwrap_or(trimmed)
        .to_owned()
}

pub fn parse_hunk_header(header: &str) -> Option<(usize, usize, usize, usize)> {
    let rest = header.strip_prefix("@@ ")?;
    let mut parts = rest.split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;
    let parse_pair = |spec: &str| -> Option<(usize, usize)> {
        if let Some((s, c)) = spec.split_once(',') {
            Some((s.parse().ok()?, c.parse().ok()?))
        } else {
            Some((spec.parse().ok()?, 1))
        }
    };
    let (old_start, old_count) = parse_pair(old_part)?;
    let (new_start, new_count) = parse_pair(new_part)?;
    Some((old_start, old_count, new_start, new_count))
}

/// Parses a single-file or multi-file unified Git diff patch into [`DiffDocumentFile`]s.
pub fn parse_unified_patch(patch: &str) -> Vec<DiffDocumentFile> {
    let mut files: Vec<DiffDocumentFile> = Vec::new();
    let mut current: Option<DiffDocumentFile> = None;
    let mut in_hunk = false;
    let mut old_line = 0usize;
    let mut new_line = 0usize;

    let finish_file = |current: &mut Option<DiffDocumentFile>, out: &mut Vec<DiffDocumentFile>| {
        if let Some(file) = current.take()
            && !file.path.is_empty()
        {
            out.push(file);
        }
    };

    for raw in patch.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("diff --git ") {
            finish_file(&mut current, &mut files);
            in_hunk = false;
            let mut parts = rest.split_whitespace();
            let a_path = parts.next().map(strip_prefix_path).unwrap_or_default();
            let b_path = parts.next().map(strip_prefix_path).unwrap_or_default();
            let path = if !b_path.is_empty() { b_path } else { a_path };
            current = Some(DiffDocumentFile {
                path,
                old_path: None,
                status: DiffFileStatus::Modified,
                added: 0,
                removed: 0,
                is_binary: false,
                is_large: false,
                size_bytes: 0,
                hunks: Vec::new(),
                viewed: false,
                collapsed: false,
                full_old_lines: None,
                full_new_lines: None,
                expanded_gaps: HashMap::new(),
            });
            continue;
        }
        let file = current.get_or_insert_with(|| DiffDocumentFile {
            path: String::new(),
            old_path: None,
            status: DiffFileStatus::Modified,
            added: 0,
            removed: 0,
            is_binary: false,
            is_large: false,
            size_bytes: 0,
            hunks: Vec::new(),
            viewed: false,
            collapsed: false,
            full_old_lines: None,
            full_new_lines: None,
            expanded_gaps: HashMap::new(),
        });

        if !in_hunk {
            if line.starts_with("new file mode") {
                file.status = DiffFileStatus::Added;
                continue;
            }
            if line.starts_with("deleted file mode") {
                file.status = DiffFileStatus::Deleted;
                continue;
            }
            if let Some(from) = line.strip_prefix("rename from ") {
                file.status = DiffFileStatus::Renamed;
                file.old_path = Some(from.trim().to_owned());
                continue;
            }
            if let Some(to) = line.strip_prefix("rename to ") {
                file.status = DiffFileStatus::Renamed;
                file.path = to.trim().to_owned();
                continue;
            }
            if line.starts_with("Binary files ") || line == "GIT binary patch" {
                file.is_binary = true;
                continue;
            }
            if let Some(rest) = line.strip_prefix("--- ") {
                let p = strip_prefix_path(rest);
                if p.is_empty() {
                    file.status = DiffFileStatus::Added;
                } else if file.path.is_empty() {
                    file.path = p;
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("+++ ") {
                let p = strip_prefix_path(rest);
                if p.is_empty() {
                    file.status = DiffFileStatus::Deleted;
                } else {
                    file.path = p;
                }
                continue;
            }
        }

        if let Some((os, oc, ns, nc)) = parse_hunk_header(line) {
            in_hunk = true;
            old_line = os;
            new_line = ns;
            file.hunks.push(DiffHunk {
                old_start: os,
                old_count: oc,
                new_start: ns,
                new_count: nc,
                header: line.to_owned(),
                lines: Vec::new(),
            });
            continue;
        }

        if !in_hunk {
            continue;
        }
        if line.starts_with('\\') {
            continue;
        }
        let Some(hunk) = file.hunks.last_mut() else {
            continue;
        };
        if let Some(text) = line.strip_prefix(' ') {
            hunk.lines.push(DiffSourceLine {
                kind: LineKind::Context,
                old_line: Some(old_line),
                new_line: Some(new_line),
                text: Arc::from(truncate_display_line(text).as_ref()),
                word_highlights: SmallVec::new(),
            });
            old_line += 1;
            new_line += 1;
        } else if let Some(text) = line.strip_prefix('-') {
            hunk.lines.push(DiffSourceLine {
                kind: LineKind::Removed,
                old_line: Some(old_line),
                new_line: None,
                text: Arc::from(truncate_display_line(text).as_ref()),
                word_highlights: SmallVec::new(),
            });
            old_line += 1;
            file.removed += 1;
        } else if let Some(text) = line.strip_prefix('+') {
            hunk.lines.push(DiffSourceLine {
                kind: LineKind::Added,
                old_line: None,
                new_line: Some(new_line),
                text: Arc::from(truncate_display_line(text).as_ref()),
                word_highlights: SmallVec::new(),
            });
            new_line += 1;
            file.added += 1;
        } else {
            in_hunk = false;
        }
    }

    finish_file(&mut current, &mut files);
    files
}

#[cfg(test)]
mod tests;
