use std::cmp::Ordering;
use std::ops::Range;

use serde::{Deserialize, Serialize};

const EXCERPT_CONTEXT_PADDING: usize = 2;
const EXCERPT_MAX_LINES: usize = 24;

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum DiffSide {
    Original,
    #[default]
    Modified,
}

impl DiffSide {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Modified => "modified",
        }
    }

    pub const fn github_side(self) -> &'static str {
        match self {
            Self::Original => "LEFT",
            Self::Modified => "RIGHT",
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "original" | "LEFT" | "left" => Some(Self::Original),
            "modified" | "RIGHT" | "right" => Some(Self::Modified),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffMode {
    #[default]
    Unified,
    Split,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffInlineUnit {
    #[default]
    Word,
    Character,
}

/// 1-based line coordinate within a diff file on a specific side.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DiffLinePosition {
    path: String,
    side: DiffSide,
    line: usize,
}

impl DiffLinePosition {
    pub fn new(path: impl Into<String>, side: DiffSide, line: usize) -> Self {
        Self {
            path: path.into(),
            side,
            line,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn side(&self) -> DiffSide {
        self.side
    }

    pub fn line(&self) -> usize {
        self.line
    }
}

impl Ord for DiffLinePosition {
    fn cmp(&self, other: &Self) -> Ordering {
        self.path
            .cmp(&other.path)
            .then_with(|| self.side.cmp(&other.side))
            .then_with(|| self.line.cmp(&other.line))
    }
}

impl PartialOrd for DiffLinePosition {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// 1-based line coordinate paired with a byte offset within that line.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DiffTextPosition {
    position: DiffLinePosition,
    offset: usize,
}

impl DiffTextPosition {
    pub fn new(position: DiffLinePosition, offset: usize) -> Self {
        Self { position, offset }
    }

    pub fn position(&self) -> &DiffLinePosition {
        &self.position
    }

    pub fn offset(&self) -> usize {
        self.offset
    }
}

/// Inclusive 1-based line range within a diff file.
///
/// Single-side ranges normalize `start_line <= end_line`; multi-side ranges
/// preserve exact start and end sides/lines (matching GitHub PR review anchors).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DiffLineRange {
    path: String,
    start_side: DiffSide,
    side: DiffSide,
    start_line: usize,
    end_line: usize,
}

impl DiffLineRange {
    pub fn new(
        path: impl Into<String>,
        side: DiffSide,
        start_line: usize,
        end_line: usize,
    ) -> Self {
        let lo = start_line.min(end_line);
        let hi = start_line.max(end_line);
        Self {
            path: path.into(),
            start_side: side,
            side,
            start_line: lo,
            end_line: hi,
        }
    }

    pub fn new_multi_side(
        path: impl Into<String>,
        start_side: DiffSide,
        start_line: usize,
        end_side: DiffSide,
        end_line: usize,
    ) -> Self {
        if start_side == end_side {
            return Self::new(path, start_side, start_line, end_line);
        }
        Self {
            path: path.into(),
            start_side,
            side: end_side,
            start_line,
            end_line,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn side(&self) -> DiffSide {
        self.side
    }

    pub fn start_side(&self) -> DiffSide {
        self.start_side
    }

    pub fn start_line(&self) -> usize {
        self.start_line
    }

    pub fn end_line(&self) -> usize {
        self.end_line
    }

    pub fn start(&self) -> usize {
        self.start_line
    }

    pub fn end(&self) -> usize {
        self.end_line
    }

    pub fn end_side(&self) -> DiffSide {
        self.side
    }

    pub fn contains(&self, pos: &DiffLinePosition) -> bool {
        if self.path != pos.path {
            return false;
        }
        if self.start_side == self.side {
            pos.side == self.side && pos.line >= self.start_line && pos.line <= self.end_line
        } else {
            (pos.side == self.start_side && pos.line == self.start_line)
                || (pos.side == self.side && pos.line == self.end_line)
        }
    }
}

/// Target location where a variable-height inline widget is mounted in a diff view.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiffInlineSlotTarget {
    FileTop { path: String },
    Line(DiffLinePosition),
    FileBottom { path: String },
}

impl DiffInlineSlotTarget {
    pub fn path(&self) -> &str {
        match self {
            Self::FileTop { path } | Self::FileBottom { path } => path,
            Self::Line(pos) => pos.path(),
        }
    }

    pub fn position(&self) -> Option<&DiffLinePosition> {
        match self {
            Self::Line(pos) => Some(pos),
            Self::FileTop { .. } | Self::FileBottom { .. } => None,
        }
    }

    fn sort_rank(&self) -> u8 {
        match self {
            Self::FileTop { .. } => 0,
            Self::Line(_) => 1,
            Self::FileBottom { .. } => 2,
        }
    }
}

/// Stable anchor and ordering descriptor for a variable-height inline diff widget.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DiffInlineSlotAnchor {
    id: String,
    target: DiffInlineSlotTarget,
    order: i32,
}

impl DiffInlineSlotAnchor {
    pub fn line(id: impl Into<String>, position: DiffLinePosition) -> Self {
        Self {
            id: id.into(),
            target: DiffInlineSlotTarget::Line(position),
            order: 0,
        }
    }

    pub fn file_top(id: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            target: DiffInlineSlotTarget::FileTop { path: path.into() },
            order: 0,
        }
    }

    pub fn file_bottom(id: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            target: DiffInlineSlotTarget::FileBottom { path: path.into() },
            order: 0,
        }
    }

    pub fn with_order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn target(&self) -> &DiffInlineSlotTarget {
        &self.target
    }

    pub fn position(&self) -> Option<&DiffLinePosition> {
        self.target.position()
    }

    pub fn path(&self) -> &str {
        self.target.path()
    }

    pub fn order(&self) -> i32 {
        self.order
    }
}

impl Ord for DiffInlineSlotAnchor {
    fn cmp(&self, other: &Self) -> Ordering {
        self.path()
            .cmp(other.path())
            .then_with(|| self.target.sort_rank().cmp(&other.target.sort_rank()))
            .then_with(|| {
                let lhs = self.position().map(|p| (p.line(), p.side()));
                let rhs = other.position().map(|p| (p.line(), p.side()));
                lhs.cmp(&rhs)
            })
            .then_with(|| self.order.cmp(&other.order))
            .then_with(|| self.id.cmp(&other.id))
    }
}

impl PartialOrd for DiffInlineSlotAnchor {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Byte-range highlight within a single diff line (e.g. search matches).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DiffSpanHighlight {
    path: String,
    side: DiffSide,
    line: usize,
    byte_range: Range<usize>,
    is_active: bool,
}

impl DiffSpanHighlight {
    pub fn new(
        path: impl Into<String>,
        side: DiffSide,
        line: usize,
        byte_range: Range<usize>,
    ) -> Self {
        Self {
            path: path.into(),
            side,
            line,
            byte_range,
            is_active: false,
        }
    }

    pub fn active(mut self, is_active: bool) -> Self {
        self.is_active = is_active;
        self
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn side(&self) -> DiffSide {
        self.side
    }

    pub fn line(&self) -> usize {
        self.line
    }

    pub fn byte_range(&self) -> &Range<usize> {
        &self.byte_range
    }

    pub fn is_active(&self) -> bool {
        self.is_active
    }
}

/// Extracts a bounded code excerpt around `[start_line, end_line]` from
/// `(side, 1-based line_no, line_text)` entries.
pub fn extract_code_excerpt_from_source_lines(
    lines: &[(DiffSide, usize, &str)],
    side: Option<&str>,
    start_line: Option<u32>,
    end_line: Option<u32>,
) -> Option<String> {
    if lines.is_empty() {
        return None;
    }
    let start = start_line? as usize;
    let end = end_line.unwrap_or(start as u32).max(start as u32) as usize;
    let target_side = side.and_then(DiffSide::from_wire);

    let find_bounds = |filter_side: Option<DiffSide>| -> Option<(usize, usize)> {
        let mut first = None;
        let mut last = None;
        for (ix, (line_side, line_no, _)) in lines.iter().enumerate() {
            if filter_side.is_some_and(|expected| *line_side != expected) {
                continue;
            }
            if *line_no >= start && *line_no <= end {
                first.get_or_insert(ix);
                last = Some(ix);
            }
        }
        Some((first?, last?))
    };

    let (first, last) = find_bounds(target_side).or_else(|| {
        (target_side == Some(DiffSide::Original))
            .then(|| find_bounds(None))
            .flatten()
    })?;

    let window_start = first.saturating_sub(EXCERPT_CONTEXT_PADDING);
    let mut window_end = (last + EXCERPT_CONTEXT_PADDING + 1).min(lines.len());
    if window_end.saturating_sub(window_start) > EXCERPT_MAX_LINES {
        window_end = (window_start + EXCERPT_MAX_LINES).min(lines.len());
    }

    let excerpt: Vec<&str> = lines[window_start..window_end]
        .iter()
        .map(|(_, _, text)| text.trim_end_matches(['\r', '\n']))
        .collect();
    (!excerpt.is_empty()).then(|| excerpt.join("\n"))
}

fn strip_diff_header_path(raw: &str) -> &str {
    let trimmed = raw.trim().split('\t').next().unwrap_or("").trim();
    if trimmed == "/dev/null" {
        return "";
    }
    trimmed
        .strip_prefix("a/")
        .or_else(|| trimmed.strip_prefix("b/"))
        .unwrap_or(trimmed)
}

fn parse_hunk_start(header: &str) -> Option<(usize, usize)> {
    let inner = header.strip_prefix("@@ ")?;
    let mut parts = inner.split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;
    let old_start = old_part.split(',').next()?.parse::<usize>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<usize>().ok()?;
    Some((old_start, new_start))
}

/// Extracts a bounded code excerpt around `[start_line, end_line]` from a
/// unified Git diff patch for the file matching `path`.
///
/// Context lines remain deduplicated in output while matching queries on
/// either `original` or `modified` sides.
pub fn extract_code_excerpt_from_full_patch(
    patch: &str,
    path: &str,
    side: Option<&str>,
    start_line: Option<u32>,
    end_line: Option<u32>,
) -> Option<String> {
    let start = start_line? as usize;
    let end = end_line.unwrap_or(start as u32).max(start as u32) as usize;
    let target_side = side.and_then(DiffSide::from_wire);

    let mut entries: Vec<(Option<usize>, Option<usize>, &str)> = Vec::new();
    let mut current_old_path: Option<&str> = None;
    let mut current_new_path: Option<&str> = None;
    let mut in_matching_file = false;
    let mut in_hunk = false;
    let mut old_line = 0usize;
    let mut new_line = 0usize;

    for raw_line in patch.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.starts_with("diff --git ") {
            if in_matching_file && !entries.is_empty() {
                break;
            }
            current_old_path = None;
            current_new_path = None;
            in_matching_file = false;
            in_hunk = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("--- ")
            && !in_hunk
        {
            current_old_path = Some(strip_diff_header_path(rest));
            in_matching_file = current_new_path == Some(path)
                || (current_new_path.is_none() && current_old_path == Some(path));
            continue;
        }
        if let Some(rest) = line.strip_prefix("+++ ")
            && !in_hunk
        {
            let new_p = strip_diff_header_path(rest);
            current_new_path = (!new_p.is_empty()).then_some(new_p);
            in_matching_file = current_new_path == Some(path)
                || (current_new_path.is_none() && current_old_path == Some(path));
            continue;
        }
        if let Some((o_start, n_start)) = parse_hunk_start(line) {
            if in_matching_file {
                in_hunk = true;
                old_line = o_start;
                new_line = n_start;
            } else {
                in_hunk = false;
            }
            continue;
        }
        if !in_matching_file || !in_hunk {
            continue;
        }
        if line.starts_with('\\') {
            continue;
        }
        if let Some(text) = line.strip_prefix(' ') {
            entries.push((Some(old_line), Some(new_line), text));
            old_line += 1;
            new_line += 1;
        } else if let Some(text) = line.strip_prefix('-') {
            entries.push((Some(old_line), None, text));
            old_line += 1;
        } else if let Some(text) = line.strip_prefix('+') {
            entries.push((None, Some(new_line), text));
            new_line += 1;
        } else {
            in_hunk = false;
        }
    }

    if entries.is_empty() {
        return None;
    }

    let find_bounds = |filter_side: Option<DiffSide>| -> Option<(usize, usize)> {
        let mut first = None;
        let mut last = None;
        for (ix, (o_line, n_line, _)) in entries.iter().enumerate() {
            let matched = match filter_side {
                Some(DiffSide::Original) => o_line.is_some_and(|n| n >= start && n <= end),
                Some(DiffSide::Modified) => n_line.is_some_and(|n| n >= start && n <= end),
                None => {
                    n_line.is_some_and(|n| n >= start && n <= end)
                        || o_line.is_some_and(|n| n >= start && n <= end)
                }
            };
            if matched {
                first.get_or_insert(ix);
                last = Some(ix);
            }
        }
        Some((first?, last?))
    };

    let (first, last) = find_bounds(target_side).or_else(|| {
        (target_side == Some(DiffSide::Original))
            .then(|| find_bounds(None))
            .flatten()
    })?;

    let window_start = first.saturating_sub(EXCERPT_CONTEXT_PADDING);
    let mut window_end = (last + EXCERPT_CONTEXT_PADDING + 1).min(entries.len());
    if window_end.saturating_sub(window_start) > EXCERPT_MAX_LINES {
        window_end = (window_start + EXCERPT_MAX_LINES).min(entries.len());
    }

    let excerpt: Vec<&str> = entries[window_start..window_end]
        .iter()
        .map(|(_, _, text)| *text)
        .collect();
    (!excerpt.is_empty()).then(|| excerpt.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn diff_side_serde_and_wire_round_trip() {
        assert_eq!(
            serde_json::to_string(&DiffSide::Original).unwrap(),
            "\"original\""
        );
        assert_eq!(
            serde_json::to_string(&DiffSide::Modified).unwrap(),
            "\"modified\""
        );
        assert_eq!(
            serde_json::from_str::<DiffSide>("\"original\"").unwrap(),
            DiffSide::Original
        );
        assert_eq!(
            serde_json::from_str::<DiffSide>("\"modified\"").unwrap(),
            DiffSide::Modified
        );
        assert_eq!(DiffSide::from_wire("LEFT"), Some(DiffSide::Original));
        assert_eq!(DiffSide::from_wire("RIGHT"), Some(DiffSide::Modified));
        assert_eq!(DiffSide::Original.github_side(), "LEFT");
        assert_eq!(DiffSide::Modified.github_side(), "RIGHT");
        assert!(DiffSide::Original < DiffSide::Modified);
    }

    #[test]
    fn line_position_and_range_semantics() {
        let p_a = DiffLinePosition::new("a.rs", DiffSide::Original, 2);
        let p_b = DiffLinePosition::new("a.rs", DiffSide::Modified, 1);
        let p_c = DiffLinePosition::new("b.rs", DiffSide::Original, 1);
        assert!(p_a < p_b);
        assert!(p_b < p_c);

        let same_side = DiffLineRange::new("a.rs", DiffSide::Modified, 9, 5);
        assert_eq!(same_side.start_line(), 5);
        assert_eq!(same_side.end_line(), 9);
        assert!(same_side.contains(&DiffLinePosition::new("a.rs", DiffSide::Modified, 7)));
        assert!(!same_side.contains(&DiffLinePosition::new("a.rs", DiffSide::Original, 7)));

        let multi =
            DiffLineRange::new_multi_side("a.rs", DiffSide::Original, 10, DiffSide::Modified, 4);
        assert_eq!(multi.start_side(), DiffSide::Original);
        assert_eq!(multi.start_line(), 10);
        assert_eq!(multi.side(), DiffSide::Modified);
        assert_eq!(multi.end_line(), 4);
        assert!(multi.contains(&DiffLinePosition::new("a.rs", DiffSide::Original, 10)));
        assert!(multi.contains(&DiffLinePosition::new("a.rs", DiffSide::Modified, 4)));
        assert!(!multi.contains(&DiffLinePosition::new("a.rs", DiffSide::Modified, 7)));
    }

    #[test]
    fn inline_slot_anchor_orders_deterministically() {
        let mut anchors = [
            DiffInlineSlotAnchor::file_bottom("b-bot", "b.rs"),
            DiffInlineSlotAnchor::line(
                "a-l5-1",
                DiffLinePosition::new("a.rs", DiffSide::Modified, 5),
            )
            .with_order(2),
            DiffInlineSlotAnchor::line(
                "a-l5-0",
                DiffLinePosition::new("a.rs", DiffSide::Modified, 5),
            )
            .with_order(1),
            DiffInlineSlotAnchor::file_top("a-top", "a.rs"),
        ];
        anchors.sort();
        let ids: Vec<&str> = anchors.iter().map(DiffInlineSlotAnchor::id).collect();
        assert_eq!(ids, vec!["a-top", "a-l5-0", "a-l5-1", "b-bot"]);
    }

    #[test]
    fn extracts_excerpt_from_full_patch_without_duplicating_context() {
        let before: String = (1..=30).map(|i| format!("let line_{i} = {i};\n")).collect();
        let after: String = (1..=30)
            .map(|i| {
                if i == 25 {
                    "let line_25 = 250;\n".to_string()
                } else {
                    format!("let line_{i} = {i};\n")
                }
            })
            .collect();
        let diff = crate::diff_blobs(
            Path::new("src/demo.rs"),
            before.as_bytes(),
            after.as_bytes(),
        )
        .expect("diff blobs");

        let excerpt = extract_code_excerpt_from_full_patch(
            &diff.full_patch,
            "src/demo.rs",
            Some("modified"),
            Some(5),
            Some(8),
        )
        .expect("excerpt from full patch");
        assert!(excerpt.contains("let line_3 = 3;"));
        assert!(excerpt.contains("let line_5 = 5;"));
        assert!(excerpt.contains("let line_8 = 8;"));
        assert!(excerpt.contains("let line_10 = 10;"));
        assert_eq!(
            excerpt.lines().filter(|l| *l == "let line_5 = 5;").count(),
            1
        );

        let removed = extract_code_excerpt_from_full_patch(
            &diff.full_patch,
            "src/demo.rs",
            Some("original"),
            Some(25),
            Some(25),
        )
        .expect("removed line excerpt");
        assert!(removed.contains("let line_25 = 25;"));

        let unchanged_orig = extract_code_excerpt_from_full_patch(
            &diff.full_patch,
            "src/demo.rs",
            Some("original"),
            Some(6),
            Some(7),
        )
        .expect("unchanged original line excerpt");
        assert!(unchanged_orig.contains("let line_6 = 6;"));
        assert!(unchanged_orig.contains("let line_7 = 7;"));

        assert_eq!(
            extract_code_excerpt_from_full_patch(
                &diff.full_patch,
                "src/other.rs",
                Some("modified"),
                Some(5),
                Some(8)
            ),
            None
        );

        let capped = extract_code_excerpt_from_full_patch(
            &diff.full_patch,
            "src/demo.rs",
            Some("modified"),
            Some(1),
            Some(30),
        )
        .expect("capped excerpt");
        assert_eq!(capped.lines().count(), 24);
    }

    #[test]
    fn extracts_excerpt_from_source_lines() {
        let lines = vec![
            (DiffSide::Modified, 1, "fn a() {"),
            (DiffSide::Modified, 2, "    1"),
            (DiffSide::Modified, 3, "}"),
        ];
        let excerpt =
            extract_code_excerpt_from_source_lines(&lines, Some("modified"), Some(2), Some(2))
                .expect("excerpt");
        assert_eq!(excerpt, "fn a() {\n    1\n}");
    }
}
