use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use smallvec::SmallVec;

use super::{DiffDocument, DiffDocumentFile, DiffFileStatus, DiffSourceLine};
use crate::diff_row::LineKind;
use crate::diff_types::{
    DiffInlineSlotAnchor, DiffInlineSlotTarget, DiffLinePosition, DiffMode, DiffSide,
};

#[derive(Clone, Debug)]
pub struct ProjectionOptions {
    pub mode: DiffMode,
    pub show_file_headers: bool,
    pub inline_anchors: Vec<DiffInlineSlotAnchor>,
    pub bottom_spacer: bool,
    pub min_collapsed_lines: usize,
}

impl Default for ProjectionOptions {
    fn default() -> Self {
        Self {
            mode: DiffMode::Unified,
            show_file_headers: false,
            inline_anchors: Vec::new(),
            bottom_spacer: true,
            min_collapsed_lines: 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitCell {
    pub kind: LineKind,
    pub line_no: usize,
    pub text: Arc<str>,
    pub word_highlights: SmallVec<[Range<usize>; 4]>,
}

/// Flattened display row produced by [`project_document`].
///
/// Every row carries a stable domain-derived `key` so GPUI elements never rely
/// on mutable list indices for identity.
#[derive(Clone, Debug)]
pub struct DisplayRow {
    pub key: String,
    pub file_ix: usize,
    pub kind: DisplayRowKind,
}

#[derive(Clone, Debug)]
pub enum DisplayRowKind {
    FileHeader {
        path: String,
        old_path: Option<String>,
        status: DiffFileStatus,
        added: u32,
        removed: u32,
        viewed: bool,
        collapsed: bool,
    },
    HunkHeader {
        hunk_ix: usize,
        header: String,
        old_start: usize,
        old_count: usize,
        new_start: usize,
        new_count: usize,
    },
    CollapsedContext {
        gap_ix: usize,
        hidden_lines: usize,
        old_start: usize,
        new_start: usize,
        can_expand_up: bool,
        can_expand_down: bool,
    },
    UnifiedLine {
        hunk_ix: usize,
        kind: LineKind,
        old_line: Option<usize>,
        new_line: Option<usize>,
        text: Arc<str>,
        word_highlights: SmallVec<[Range<usize>; 4]>,
    },
    SplitLine {
        hunk_ix: usize,
        left: Option<SplitCell>,
        right: Option<SplitCell>,
    },
    InlineWidget {
        anchor: DiffInlineSlotAnchor,
    },
    Notice {
        is_binary: bool,
        is_large: bool,
        size_bytes: u64,
    },
    BottomSpacer,
}

/// Projected flat row stream plus lookup indices for fast scroll/navigation.
#[derive(Clone, Debug, Default)]
pub struct ProjectedDiff {
    pub rows: Vec<DisplayRow>,
    pub line_to_row: HashMap<(String, DiffSide, usize), usize>,
    pub file_header_rows: Vec<(usize, String)>,
    pub hunk_rows: Vec<(usize, usize, usize)>,
    pub max_code_chars: usize,
    pub max_left_chars: usize,
    pub max_right_chars: usize,
}

impl ProjectedDiff {
    pub fn row_for_line(&self, pos: &DiffLinePosition) -> Option<usize> {
        self.line_to_row
            .get(&(pos.path().to_owned(), pos.side(), pos.line()))
            .copied()
    }

    /// Returns `(file_header_row_ix, path)` for the file owning `top_row_ix`.
    pub fn sticky_file_for_row(&self, top_row_ix: usize) -> Option<(usize, &str)> {
        if self.file_header_rows.is_empty() {
            return None;
        }
        let pos = self
            .file_header_rows
            .partition_point(|(row_ix, _)| *row_ix <= top_row_ix);
        if pos == 0 {
            return None;
        }
        let (row_ix, path) = &self.file_header_rows[pos - 1];
        Some((*row_ix, path.as_str()))
    }

    pub fn next_hunk_row(&self, current_row: usize) -> Option<usize> {
        self.hunk_rows
            .iter()
            .find(|(row_ix, _, _)| *row_ix > current_row)
            .map(|(row_ix, _, _)| *row_ix)
    }

    pub fn prev_hunk_row(&self, current_row: usize) -> Option<usize> {
        self.hunk_rows
            .iter()
            .rev()
            .find(|(row_ix, _, _)| *row_ix < current_row)
            .map(|(row_ix, _, _)| *row_ix)
    }
}

struct AnchorsByFile {
    top: Vec<DiffInlineSlotAnchor>,
    bottom: Vec<DiffInlineSlotAnchor>,
    by_line: HashMap<(DiffSide, usize), Vec<DiffInlineSlotAnchor>>,
}

fn group_anchors(anchors: &[DiffInlineSlotAnchor]) -> HashMap<String, AnchorsByFile> {
    let mut sorted = anchors.to_vec();
    sorted.sort();
    let mut map: HashMap<String, AnchorsByFile> = HashMap::new();
    for anchor in sorted {
        let entry = map
            .entry(anchor.path().to_owned())
            .or_insert_with(|| AnchorsByFile {
                top: Vec::new(),
                bottom: Vec::new(),
                by_line: HashMap::new(),
            });
        match anchor.target() {
            DiffInlineSlotTarget::FileTop { .. } => entry.top.push(anchor),
            DiffInlineSlotTarget::FileBottom { .. } => entry.bottom.push(anchor),
            DiffInlineSlotTarget::Line(pos) => entry
                .by_line
                .entry((pos.side(), pos.line()))
                .or_default()
                .push(anchor),
        }
    }
    map
}

fn push_inline_for_line(
    out: &mut ProjectedDiff,
    file_ix: usize,
    file_anchors: Option<&AnchorsByFile>,
    old_line: Option<usize>,
    new_line: Option<usize>,
    seen_ids: &mut std::collections::HashSet<String>,
) {
    let Some(fa) = file_anchors else {
        return;
    };
    for (side, line_opt) in [
        (DiffSide::Original, old_line),
        (DiffSide::Modified, new_line),
    ] {
        let Some(line_no) = line_opt else {
            continue;
        };
        if let Some(list) = fa.by_line.get(&(side, line_no)) {
            for anchor in list {
                if seen_ids.insert(anchor.id().to_owned()) {
                    out.rows.push(DisplayRow {
                        key: format!("inline:{file_ix}:{}", anchor.id()),
                        file_ix,
                        kind: DisplayRowKind::InlineWidget {
                            anchor: anchor.clone(),
                        },
                    });
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_source_lines(
    out: &mut ProjectedDiff,
    file_ix: usize,
    path: &str,
    hunk_ix: usize,
    lines: &[DiffSourceLine],
    mode: DiffMode,
    file_anchors: Option<&AnchorsByFile>,
    seen_ids: &mut std::collections::HashSet<String>,
    key_prefix: &str,
) {
    match mode {
        DiffMode::Unified => {
            for (li, line) in lines.iter().enumerate() {
                let row_ix = out.rows.len();
                if let Some(o) = line.old_line {
                    out.line_to_row
                        .entry((path.to_owned(), DiffSide::Original, o))
                        .or_insert(row_ix);
                }
                if let Some(n) = line.new_line {
                    out.line_to_row
                        .entry((path.to_owned(), DiffSide::Modified, n))
                        .or_insert(row_ix);
                }
                out.max_code_chars = out.max_code_chars.max(line.text.chars().count());
                out.rows.push(DisplayRow {
                    key: format!(
                        "{key_prefix}:u:{li}:{:?}:{:?}",
                        line.old_line, line.new_line
                    ),
                    file_ix,
                    kind: DisplayRowKind::UnifiedLine {
                        hunk_ix,
                        kind: line.kind,
                        old_line: line.old_line,
                        new_line: line.new_line,
                        text: Arc::clone(&line.text),
                        word_highlights: line.word_highlights.clone(),
                    },
                });
                push_inline_for_line(
                    out,
                    file_ix,
                    file_anchors,
                    line.old_line,
                    line.new_line,
                    seen_ids,
                );
            }
        }
        DiffMode::Split => {
            let mut ix = 0usize;
            let mut pair_ix = 0usize;
            while ix < lines.len() {
                if lines[ix].kind == LineKind::Context {
                    let line = &lines[ix];
                    let row_ix = out.rows.len();
                    let left = line.old_line.map(|o| {
                        out.line_to_row
                            .entry((path.to_owned(), DiffSide::Original, o))
                            .or_insert(row_ix);
                        SplitCell {
                            kind: LineKind::Context,
                            line_no: o,
                            text: Arc::clone(&line.text),
                            word_highlights: SmallVec::new(),
                        }
                    });
                    let right = line.new_line.map(|n| {
                        out.line_to_row
                            .entry((path.to_owned(), DiffSide::Modified, n))
                            .or_insert(row_ix);
                        SplitCell {
                            kind: LineKind::Context,
                            line_no: n,
                            text: Arc::clone(&line.text),
                            word_highlights: SmallVec::new(),
                        }
                    });
                    let chars = line.text.chars().count();
                    out.max_left_chars = out.max_left_chars.max(chars);
                    out.max_right_chars = out.max_right_chars.max(chars);
                    out.rows.push(DisplayRow {
                        key: format!(
                            "{key_prefix}:s:{pair_ix}:c:{:?}:{:?}",
                            line.old_line, line.new_line
                        ),
                        file_ix,
                        kind: DisplayRowKind::SplitLine {
                            hunk_ix,
                            left,
                            right,
                        },
                    });
                    push_inline_for_line(
                        out,
                        file_ix,
                        file_anchors,
                        line.old_line,
                        line.new_line,
                        seen_ids,
                    );
                    ix += 1;
                    pair_ix += 1;
                    continue;
                }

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
                let pair_count = (rem_end - rem_start).max(add_end - add_start);
                for offset in 0..pair_count {
                    let row_ix = out.rows.len();
                    let left_src =
                        (rem_start + offset < rem_end).then(|| &lines[rem_start + offset]);
                    let right_src =
                        (add_start + offset < add_end).then(|| &lines[add_start + offset]);
                    let old_no = left_src.and_then(|l| l.old_line);
                    let new_no = right_src.and_then(|l| l.new_line);
                    let left = left_src.and_then(|l| {
                        let line_no = l.old_line?;
                        out.line_to_row
                            .entry((path.to_owned(), DiffSide::Original, line_no))
                            .or_insert(row_ix);
                        out.max_left_chars = out.max_left_chars.max(l.text.chars().count());
                        Some(SplitCell {
                            kind: LineKind::Removed,
                            line_no,
                            text: Arc::clone(&l.text),
                            word_highlights: l.word_highlights.clone(),
                        })
                    });
                    let right = right_src.and_then(|l| {
                        let line_no = l.new_line?;
                        out.line_to_row
                            .entry((path.to_owned(), DiffSide::Modified, line_no))
                            .or_insert(row_ix);
                        out.max_right_chars = out.max_right_chars.max(l.text.chars().count());
                        Some(SplitCell {
                            kind: LineKind::Added,
                            line_no,
                            text: Arc::clone(&l.text),
                            word_highlights: l.word_highlights.clone(),
                        })
                    });
                    out.rows.push(DisplayRow {
                        key: format!("{key_prefix}:s:{pair_ix}:{old_no:?}:{new_no:?}"),
                        file_ix,
                        kind: DisplayRowKind::SplitLine {
                            hunk_ix,
                            left,
                            right,
                        },
                    });
                    push_inline_for_line(out, file_ix, file_anchors, old_no, new_no, seen_ids);
                    pair_ix += 1;
                }
            }
        }
    }
}

fn push_context_gap(
    out: &mut ProjectedDiff,
    file: &DiffDocumentFile,
    file_ix: usize,
    gap_ix: usize,
    opts: &ProjectionOptions,
    file_anchors: Option<&AnchorsByFile>,
    seen_ids: &mut std::collections::HashSet<String>,
) {
    let Some((old_start, new_start, total_hidden)) = file.gap_bounds(gap_ix) else {
        return;
    };
    let gap = file.expanded_gaps.get(&gap_ix);
    let can_expand_from_file = file.full_new_lines.is_some();

    if let Some(g) = gap
        && !g.from_top.is_empty()
    {
        push_source_lines(
            out,
            file_ix,
            &file.path,
            gap_ix,
            &g.from_top,
            opts.mode,
            file_anchors,
            seen_ids,
            &format!("gap:{file_ix}:{gap_ix}:top"),
        );
    }

    let revealed = gap.map_or(0, |g| g.from_top.len() + g.from_bottom.len());
    let remaining = total_hidden.saturating_sub(revealed);
    let fully_expanded = gap.is_some_and(|g| g.fully_expanded);
    if !fully_expanded && remaining >= opts.min_collapsed_lines {
        let top_len = gap.map_or(0, |g| g.from_top.len());
        out.rows.push(DisplayRow {
            key: format!("collapsed:{file_ix}:{gap_ix}"),
            file_ix,
            kind: DisplayRowKind::CollapsedContext {
                gap_ix,
                hidden_lines: remaining,
                old_start: old_start + top_len,
                new_start: new_start + top_len,
                can_expand_up: can_expand_from_file && gap_ix > 0,
                can_expand_down: can_expand_from_file,
            },
        });
    }

    if let Some(g) = gap
        && !g.from_bottom.is_empty()
    {
        push_source_lines(
            out,
            file_ix,
            &file.path,
            gap_ix,
            &g.from_bottom,
            opts.mode,
            file_anchors,
            seen_ids,
            &format!("gap:{file_ix}:{gap_ix}:bot"),
        );
    }
}

/// Projects a [`DiffDocument`] into a flat list of [`DisplayRow`]s ready for
/// virtualized variable-height rendering.
pub fn project_document(doc: &DiffDocument, opts: &ProjectionOptions) -> ProjectedDiff {
    let mut out = ProjectedDiff::default();
    let grouped = group_anchors(&opts.inline_anchors);
    let mut seen_inline_ids = std::collections::HashSet::new();

    for (file_ix, file) in doc.files().iter().enumerate() {
        let file_anchors = grouped.get(&file.path);
        if opts.show_file_headers {
            let row_ix = out.rows.len();
            out.file_header_rows.push((row_ix, file.path.clone()));
            out.rows.push(DisplayRow {
                key: format!("file-header:{file_ix}:{}", file.path),
                file_ix,
                kind: DisplayRowKind::FileHeader {
                    path: file.path.clone(),
                    old_path: file.old_path.clone(),
                    status: file.status,
                    added: file.added,
                    removed: file.removed,
                    viewed: file.viewed,
                    collapsed: file.collapsed,
                },
            });
        }

        if file.collapsed {
            continue;
        }

        if let Some(fa) = file_anchors {
            for anchor in &fa.top {
                if seen_inline_ids.insert(anchor.id().to_owned()) {
                    out.rows.push(DisplayRow {
                        key: format!("inline:{file_ix}:{}", anchor.id()),
                        file_ix,
                        kind: DisplayRowKind::InlineWidget {
                            anchor: anchor.clone(),
                        },
                    });
                }
            }
        }

        if file.is_binary || file.is_large {
            out.rows.push(DisplayRow {
                key: format!("notice:{file_ix}:{}", file.path),
                file_ix,
                kind: DisplayRowKind::Notice {
                    is_binary: file.is_binary,
                    is_large: file.is_large,
                    size_bytes: file.size_bytes,
                },
            });
            continue;
        }

        for (hunk_ix, hunk) in file.hunks.iter().enumerate() {
            push_context_gap(
                &mut out,
                file,
                file_ix,
                hunk_ix,
                opts,
                file_anchors,
                &mut seen_inline_ids,
            );
            let hunk_row_ix = out.rows.len();
            out.hunk_rows.push((hunk_row_ix, file_ix, hunk_ix));
            out.rows.push(DisplayRow {
                key: format!("hunk:{file_ix}:{hunk_ix}:{}", hunk.header),
                file_ix,
                kind: DisplayRowKind::HunkHeader {
                    hunk_ix,
                    header: hunk.header.clone(),
                    old_start: hunk.old_start,
                    old_count: hunk.old_count,
                    new_start: hunk.new_start,
                    new_count: hunk.new_count,
                },
            });
            push_source_lines(
                &mut out,
                file_ix,
                &file.path,
                hunk_ix,
                &hunk.lines,
                opts.mode,
                file_anchors,
                &mut seen_inline_ids,
                &format!("h:{file_ix}:{hunk_ix}"),
            );
        }

        if !file.hunks.is_empty() {
            push_context_gap(
                &mut out,
                file,
                file_ix,
                file.hunks.len(),
                opts,
                file_anchors,
                &mut seen_inline_ids,
            );
        }

        if let Some(fa) = file_anchors {
            for anchor in &fa.bottom {
                if seen_inline_ids.insert(anchor.id().to_owned()) {
                    out.rows.push(DisplayRow {
                        key: format!("inline:{file_ix}:{}", anchor.id()),
                        file_ix,
                        kind: DisplayRowKind::InlineWidget {
                            anchor: anchor.clone(),
                        },
                    });
                }
            }
        }
    }

    if opts.bottom_spacer && !out.rows.is_empty() {
        out.rows.push(DisplayRow {
            key: "bottom-spacer".to_owned(),
            file_ix: doc.files().len().saturating_sub(1),
            kind: DisplayRowKind::BottomSpacer,
        });
    }

    out
}
