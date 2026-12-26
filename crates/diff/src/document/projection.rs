use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use smallvec::SmallVec;

use super::{DiffDocument, DiffDocumentFile, DiffFileStatus, DiffSourceLine};
use crate::types::{
    DiffHunkHeaderMode, DiffInlineSlotAnchor, DiffInlineSlotTarget, DiffLinePosition, DiffMode,
    DiffSide, LineKind,
};

#[derive(Clone, Debug)]
pub struct ProjectionOptions {
    pub mode: DiffMode,
    pub show_file_headers: bool,
    pub hunk_header_mode: DiffHunkHeaderMode,
    pub inline_anchors: Vec<DiffInlineSlotAnchor>,
    pub bottom_spacer: bool,
    pub context_lines: Option<usize>,
    pub min_collapsed_lines: usize,
}

impl Default for ProjectionOptions {
    fn default() -> Self {
        Self {
            mode: DiffMode::Unified,
            show_file_headers: false,
            hunk_header_mode: DiffHunkHeaderMode::Hidden,
            inline_anchors: Vec::new(),
            bottom_spacer: true,
            context_lines: Some(3),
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
        hunk_fold: Option<(usize, usize, usize)>,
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
    pub seq_indices: Vec<usize>,
    pub max_line_number: usize,
    pub overview_total_rows: usize,
    pub overview_total_file_headers: usize,
    pub overview_markers: Vec<crate::overview::DiffOverviewMarker>,
    pub(crate) side_indents: HashMap<(usize, DiffSide), Arc<crate::indent_guides::SideIndentMeta>>,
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

#[derive(Clone, Debug, PartialEq, Eq)]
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
            for line in lines {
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
                        "{key_prefix}:u:{:?}:{:?}:{:?}",
                        line.kind, line.old_line, line.new_line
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
                        key: format!("{key_prefix}:s:c:{:?}:{:?}", line.old_line, line.new_line),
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
                        key: format!("{key_prefix}:s:{old_no:?}:{new_no:?}"),
                        file_ix,
                        kind: DisplayRowKind::SplitLine {
                            hunk_ix,
                            left,
                            right,
                        },
                    });
                    push_inline_for_line(out, file_ix, file_anchors, old_no, new_no, seen_ids);
                }
            }
        }
    }
}

fn slice_has_inline_anchor(lines: &[DiffSourceLine], file_anchors: Option<&AnchorsByFile>) -> bool {
    let Some(fa) = file_anchors else {
        return false;
    };
    if fa.by_line.is_empty() {
        return false;
    }
    lines.iter().any(|l| {
        l.old_line
            .is_some_and(|o| fa.by_line.contains_key(&(DiffSide::Original, o)))
            || l.new_line
                .is_some_and(|n| fa.by_line.contains_key(&(DiffSide::Modified, n)))
    })
}

#[allow(clippy::too_many_arguments)]
fn push_hunk_with_folding(
    out: &mut ProjectedDiff,
    file: &DiffDocumentFile,
    file_ix: usize,
    hunk_ix: usize,
    lines: &[DiffSourceLine],
    opts: &ProjectionOptions,
    file_anchors: Option<&AnchorsByFile>,
    seen_ids: &mut std::collections::HashSet<String>,
) {
    let key_prefix = format!("h:{file_ix}:{hunk_ix}");
    let record_change_rows = opts.hunk_header_mode == DiffHunkHeaderMode::Hidden;
    let push_unfolded = |out: &mut ProjectedDiff,
                         seen_ids: &mut std::collections::HashSet<String>| {
        let mut ix = 0usize;
        while ix < lines.len() {
            let is_change = lines[ix].kind != LineKind::Context;
            let start = ix;
            while ix < lines.len() && (lines[ix].kind != LineKind::Context) == is_change {
                ix += 1;
            }
            let first_row = out.rows.len();
            push_source_lines(
                out,
                file_ix,
                &file.path,
                hunk_ix,
                &lines[start..ix],
                opts.mode,
                file_anchors,
                seen_ids,
                &key_prefix,
            );
            if is_change && record_change_rows && first_row < out.rows.len() {
                out.hunk_rows.push((first_row, file_ix, hunk_ix));
            }
        }
    };
    let Some(ctx) = opts.context_lines else {
        push_unfolded(out, seen_ids);
        return;
    };
    if !file.has_changes() || file.status == DiffFileStatus::Unchanged {
        push_unfolded(out, seen_ids);
        return;
    }

    let mut ix = 0usize;
    while ix < lines.len() {
        if lines[ix].kind != LineKind::Context {
            let change_start = ix;
            while ix < lines.len() && lines[ix].kind != LineKind::Context {
                ix += 1;
            }
            let first_change_row = out.rows.len();
            push_source_lines(
                out,
                file_ix,
                &file.path,
                hunk_ix,
                &lines[change_start..ix],
                opts.mode,
                file_anchors,
                seen_ids,
                &key_prefix,
            );
            if opts.hunk_header_mode == DiffHunkHeaderMode::Hidden
                && first_change_row < out.rows.len()
            {
                out.hunk_rows.push((first_change_row, file_ix, hunk_ix));
            }
            continue;
        }

        let run_start = ix;
        while ix < lines.len() && lines[ix].kind == LineKind::Context {
            ix += 1;
        }
        let run_end = ix;
        let has_change_before = run_start > 0;
        let has_change_after = run_end < lines.len();
        let keep_top = if has_change_before { ctx } else { 0 };
        let keep_bottom = if has_change_after { ctx } else { 0 };
        let fold_start = run_start + keep_top;
        let fold_end = run_end.saturating_sub(keep_bottom);
        let total_foldable = fold_end.saturating_sub(fold_start);

        if fold_end <= fold_start || total_foldable < opts.min_collapsed_lines {
            push_source_lines(
                out,
                file_ix,
                &file.path,
                hunk_ix,
                &lines[run_start..run_end],
                opts.mode,
                file_anchors,
                seen_ids,
                &key_prefix,
            );
            continue;
        }

        let fold_state = file.expanded_hunk_folds.get(&(hunk_ix, fold_start));
        let fully_expanded = fold_state.is_some_and(|s| s.fully_expanded);
        let from_top = fold_state.map_or(0, |s| s.from_top.min(total_foldable));
        let from_bottom = fold_state.map_or(0, |s| {
            s.from_bottom.min(total_foldable.saturating_sub(from_top))
        });
        let hidden_start = fold_start + from_top;
        let hidden_end = fold_end - from_bottom;
        let remaining = hidden_end.saturating_sub(hidden_start);

        if fully_expanded
            || remaining == 0
            || slice_has_inline_anchor(&lines[hidden_start..hidden_end], file_anchors)
        {
            push_source_lines(
                out,
                file_ix,
                &file.path,
                hunk_ix,
                &lines[run_start..run_end],
                opts.mode,
                file_anchors,
                seen_ids,
                &key_prefix,
            );
            continue;
        }

        if hidden_start > run_start {
            push_source_lines(
                out,
                file_ix,
                &file.path,
                hunk_ix,
                &lines[run_start..hidden_start],
                opts.mode,
                file_anchors,
                seen_ids,
                &key_prefix,
            );
        }

        let first_hidden = &lines[hidden_start];
        out.rows.push(DisplayRow {
            key: format!("hfold:{file_ix}:{hunk_ix}:{fold_start}"),
            file_ix,
            kind: DisplayRowKind::CollapsedContext {
                gap_ix: hunk_ix,
                hunk_fold: Some((hunk_ix, fold_start, total_foldable)),
                hidden_lines: remaining,
                old_start: first_hidden.old_line.unwrap_or(1),
                new_start: first_hidden.new_line.unwrap_or(1),
                can_expand_up: has_change_after,
                can_expand_down: has_change_before,
            },
        });

        if run_end > hidden_end {
            push_source_lines(
                out,
                file_ix,
                &file.path,
                hunk_ix,
                &lines[hidden_end..run_end],
                opts.mode,
                file_anchors,
                seen_ids,
                &key_prefix,
            );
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
    if !fully_expanded && opts.context_lines.is_some() && remaining >= opts.min_collapsed_lines {
        let top_len = gap.map_or(0, |g| g.from_top.len());
        out.rows.push(DisplayRow {
            key: format!("collapsed:{file_ix}:{gap_ix}"),
            file_ix,
            kind: DisplayRowKind::CollapsedContext {
                gap_ix,
                hunk_fold: None,
                hidden_lines: remaining,
                old_start: old_start + top_len,
                new_start: new_start + top_len,
                can_expand_up: can_expand_from_file && gap_ix < file.hunks.len(),
                can_expand_down: can_expand_from_file && gap_ix > 0,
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileProjectionKey {
    file_ix: usize,
    mode: DiffMode,
    show_file_headers: bool,
    hunk_header_mode: DiffHunkHeaderMode,
    context_lines: Option<usize>,
    min_collapsed_lines: usize,
    file_anchors: Option<AnchorsByFile>,
}

#[derive(Clone, Debug)]
pub(crate) struct CachedFileProjection {
    key: FileProjectionKey,
    file_snapshot: std::sync::Weak<DiffDocumentFile>,
    slice: ProjectedDiff,
    max_line_number: usize,
}

fn project_single_file_slice(
    file_ix: usize,
    file: &DiffDocumentFile,
    opts: &ProjectionOptions,
    file_anchors: Option<&AnchorsByFile>,
    seen_inline_ids: &mut std::collections::HashSet<String>,
) -> (ProjectedDiff, usize) {
    let mut out = ProjectedDiff::default();
    let max_line_number = file.max_line_number();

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
        return (out, max_line_number);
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
        return (out, max_line_number);
    }

    for (hunk_ix, hunk) in file.hunks.iter().enumerate() {
        push_context_gap(
            &mut out,
            file,
            file_ix,
            hunk_ix,
            opts,
            file_anchors,
            seen_inline_ids,
        );
        if opts.hunk_header_mode != DiffHunkHeaderMode::Hidden {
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
        }
        push_hunk_with_folding(
            &mut out,
            file,
            file_ix,
            hunk_ix,
            &hunk.lines,
            opts,
            file_anchors,
            seen_inline_ids,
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
            seen_inline_ids,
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

    for side in [DiffSide::Original, DiffSide::Modified] {
        let side_lines = file.side_source_lines(side);
        if !side_lines.is_empty() {
            out.side_indents.insert(
                (file_ix, side),
                Arc::new(crate::indent_guides::SideIndentMeta::from_numbered_lines(
                    side_lines,
                )),
            );
        }
    }

    (out, max_line_number)
}

fn finalize_projected_diff(
    mut out: ProjectedDiff,
    files: &[DiffDocumentFile],
    opts: &ProjectionOptions,
    max_line_number: usize,
) -> ProjectedDiff {
    if opts.bottom_spacer && !out.rows.is_empty() {
        out.rows.push(DisplayRow {
            key: "bottom-spacer".to_owned(),
            file_ix: files.len().saturating_sub(1),
            kind: DisplayRowKind::BottomSpacer,
        });
    }

    let mut seq_indices = vec![0usize; out.rows.len()];
    let mut next_seq = 0usize;
    for (ix, row) in out.rows.iter().enumerate() {
        if matches!(
            row.kind,
            DisplayRowKind::UnifiedLine { .. } | DisplayRowKind::SplitLine { .. }
        ) {
            seq_indices[ix] = next_seq;
            next_seq += 1;
        }
    }
    out.seq_indices = seq_indices;
    out.max_line_number = max_line_number.max(1);
    let (overview_total_rows, overview_markers) =
        crate::overview::extract_overview_markers(&out, files);
    out.overview_total_rows = overview_total_rows;
    out.overview_total_file_headers = out.file_header_rows.len();
    out.overview_markers = overview_markers;
    out
}

fn append_file_slice(out: &mut ProjectedDiff, slice: &ProjectedDiff) {
    let row_offset = out.rows.len();
    out.rows.extend(slice.rows.iter().cloned());
    for (key, local_row) in &slice.line_to_row {
        out.line_to_row
            .entry(key.clone())
            .or_insert(row_offset + *local_row);
    }
    for (local_row, path) in &slice.file_header_rows {
        out.file_header_rows
            .push((row_offset + *local_row, path.clone()));
    }
    for (local_row, file_ix, hunk_ix) in &slice.hunk_rows {
        out.hunk_rows
            .push((row_offset + *local_row, *file_ix, *hunk_ix));
    }
    for (k, v) in &slice.side_indents {
        out.side_indents.insert(*k, Arc::clone(v));
    }
    out.max_code_chars = out.max_code_chars.max(slice.max_code_chars);
    out.max_left_chars = out.max_left_chars.max(slice.max_left_chars);
    out.max_right_chars = out.max_right_chars.max(slice.max_right_chars);
}

/// Projects a [`DiffDocument`] incrementally per file, reusing cached file
/// slices whenever a file's `Weak<DiffDocumentFile>` still points to the same
/// live allocation, index, and projection options.
///
/// Inline anchor IDs are deduplicated per file; callers are expected to keep
/// anchor IDs unique across files within a document.
pub(crate) fn project_document_incremental(
    file_arcs: &[Arc<DiffDocumentFile>],
    files_raw: &[DiffDocumentFile],
    opts: &ProjectionOptions,
    cache: &mut HashMap<String, CachedFileProjection>,
) -> ProjectedDiff {
    let grouped = group_anchors(&opts.inline_anchors);
    let mut out = ProjectedDiff::default();
    let mut max_line_number = 1usize;
    let mut active_paths = std::collections::HashSet::with_capacity(file_arcs.len());

    for (file_ix, file_arc) in file_arcs.iter().enumerate() {
        active_paths.insert(file_arc.path.clone());
        let file_anchors = grouped.get(&file_arc.path);
        let key = FileProjectionKey {
            file_ix,
            mode: opts.mode,
            show_file_headers: opts.show_file_headers,
            hunk_header_mode: opts.hunk_header_mode,
            context_lines: opts.context_lines,
            min_collapsed_lines: opts.min_collapsed_lines,
            file_anchors: file_anchors.cloned(),
        };
        let cache_hit = cache.get(&file_arc.path).is_some_and(|entry| {
            entry.key == key
                && entry
                    .file_snapshot
                    .upgrade()
                    .is_some_and(|prev| Arc::ptr_eq(&prev, file_arc))
        });
        if !cache_hit {
            let mut seen_inline_ids = std::collections::HashSet::new();
            let (slice, file_max_line) = project_single_file_slice(
                file_ix,
                file_arc.as_ref(),
                opts,
                file_anchors,
                &mut seen_inline_ids,
            );
            cache.insert(
                file_arc.path.clone(),
                CachedFileProjection {
                    key,
                    file_snapshot: Arc::downgrade(file_arc),
                    slice,
                    max_line_number: file_max_line,
                },
            );
        }
        if let Some(entry) = cache.get(&file_arc.path) {
            append_file_slice(&mut out, &entry.slice);
            max_line_number = max_line_number.max(entry.max_line_number);
        }
    }
    cache.retain(|path, _| active_paths.contains(path));

    finalize_projected_diff(out, files_raw, opts, max_line_number)
}

/// Projects a [`DiffDocument`] into a flat list of [`DisplayRow`]s ready for
/// virtualized variable-height rendering.
pub fn project_document(doc: &DiffDocument, opts: &ProjectionOptions) -> ProjectedDiff {
    let mut out = ProjectedDiff::default();
    let grouped = group_anchors(&opts.inline_anchors);
    let mut seen_inline_ids = std::collections::HashSet::new();
    let mut max_line_number = 1usize;

    for (file_ix, file) in doc.files().iter().enumerate() {
        let file_anchors = grouped.get(&file.path);
        let (slice, file_max_line) =
            project_single_file_slice(file_ix, file, opts, file_anchors, &mut seen_inline_ids);
        append_file_slice(&mut out, &slice);
        max_line_number = max_line_number.max(file_max_line);
    }

    finalize_projected_diff(out, doc.files(), opts, max_line_number)
}
