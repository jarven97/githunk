//! Indent guide layout matching `gpui-base`'s `Editor` algorithm.

use std::collections::HashMap;
use std::ops::Range;

/// The guides of one visible row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct RowGuides {
    /// Number of guides, at columns `0, width, 2 * width, …`.
    pub count: usize,
    /// Index of the guide drawn as the active one, if this row has it.
    pub active: Option<usize>,
}

/// Returns leading indentation column count, or `None` for blank/whitespace-only lines.
pub(crate) fn line_indent_columns(line: &str, tab_size: usize) -> Option<usize> {
    let tab_w = tab_size.max(1);
    let mut cols = 0usize;
    for ch in line.chars() {
        match ch {
            ' ' => cols += 1,
            '\t' => {
                let rem = cols % tab_w;
                cols += tab_w - rem;
            }
            '\r' => {}
            _ => return Some(cols),
        }
    }
    None
}

/// Auto-detects 2-space vs 4-space indentation from up to 200 non-blank indented lines.
pub(crate) fn detect_tab_size<'a>(lines: impl Iterator<Item = &'a str>) -> usize {
    let mut count_2 = 0usize;
    let mut count_4 = 0usize;
    let mut seen = 0usize;
    let mut prev: Option<usize> = None;

    for line in lines {
        if seen >= 200 {
            break;
        }
        let Some(indent) = line_indent_columns(line, 4) else {
            continue;
        };
        seen += 1;
        if indent > 0 {
            if line.starts_with('\t') {
                return 4;
            }
            if let Some(p) = prev {
                let diff = indent.abs_diff(p);
                if diff == 2 {
                    count_2 += 1;
                } else if diff == 4 {
                    count_4 += 1;
                }
            }
            if indent % 4 != 0 && indent % 2 == 0 {
                count_2 += 2;
            }
        }
        prev = Some(indent);
    }

    if count_2 > count_4 { 2 } else { 4 }
}

/// Precomputed indent guide metadata for one side of a file.
#[derive(Debug, Clone)]
pub(crate) struct SideIndentMeta {
    pub tab_size: usize,
    line_to_idx: HashMap<usize, usize>,
    raw_indents: Vec<Option<usize>>,
    effective: Vec<usize>,
    counts: Vec<usize>,
}

impl SideIndentMeta {
    pub(crate) fn from_numbered_lines<'a>(
        lines: impl IntoIterator<Item = (usize, &'a str)>,
    ) -> Self {
        let collected: Vec<(usize, &'a str)> = lines.into_iter().collect();
        if collected.is_empty() {
            return Self {
                tab_size: 4,
                line_to_idx: HashMap::new(),
                raw_indents: Vec::new(),
                effective: Vec::new(),
                counts: Vec::new(),
            };
        }
        let tab_size = detect_tab_size(collected.iter().map(|(_, text)| *text));
        let mut line_to_idx = HashMap::with_capacity(collected.len());
        let mut raw_indents = Vec::with_capacity(collected.len());
        for (idx, (line_no, text)) in collected.into_iter().enumerate() {
            line_to_idx.entry(line_no).or_insert(idx);
            raw_indents.push(line_indent_columns(text, tab_size));
        }
        let effective = effective_indents(&raw_indents, 0, 0, tab_size);
        let counts = effective
            .iter()
            .map(|&indent| indent.div_ceil(tab_size))
            .collect();
        Self {
            tab_size,
            line_to_idx,
            raw_indents,
            effective,
            counts,
        }
    }

    /// Computes the `(level, row_index_range)` of the active indent block holding `cursor_line`.
    pub(crate) fn active_block_for_line(
        &self,
        cursor_line: usize,
    ) -> Option<(usize, Range<usize>)> {
        let &cursor = self.line_to_idx.get(&cursor_line)?;
        active_block(
            &self.raw_indents,
            &self.counts,
            &self.effective,
            self.tab_size,
            cursor,
        )
    }

    /// Returns indent guides for `line_no` in O(1), applying `active_block` when provided.
    pub(crate) fn guides_for_line(
        &self,
        line_no: usize,
        active_block: Option<(usize, &Range<usize>)>,
    ) -> RowGuides {
        let Some(&idx) = self.line_to_idx.get(&line_no) else {
            return RowGuides::default();
        };
        let count = self.counts[idx];
        let active = active_block
            .and_then(|(level, range)| (range.contains(&idx) && count > level).then_some(level));
        RowGuides { count, active }
    }
}

fn effective_indents(
    rows: &[Option<usize>],
    above: usize,
    below: usize,
    width: usize,
) -> Vec<usize> {
    let mut previous = Vec::with_capacity(rows.len());
    let mut last = above;
    for row in rows {
        if let Some(indent) = row {
            last = *indent;
        }
        previous.push(last);
    }
    let mut effective = vec![0; rows.len()];
    let mut next = below;
    for (ix, row) in rows.iter().enumerate().rev() {
        effective[ix] = match row {
            Some(indent) => {
                next = *indent;
                *indent
            }
            None => blank_indent(previous[ix], next, width),
        };
    }
    effective
}

fn blank_indent(previous: usize, next: usize, width: usize) -> usize {
    let (low, high) = (previous.min(next), previous.max(next));
    (low + width).min(high)
}

fn active_block(
    rows: &[Option<usize>],
    counts: &[usize],
    effective: &[usize],
    width: usize,
    cursor: usize,
) -> Option<(usize, Range<usize>)> {
    if width == 0 {
        return None;
    }
    let cursor_indent = *effective.get(cursor)?;
    let is_blank = rows.get(cursor)?.is_none();
    let next = rows[cursor + 1..].iter().find_map(|row| *row).unwrap_or(0);
    let previous = rows[..cursor]
        .iter()
        .rev()
        .find_map(|row| *row)
        .unwrap_or(0);
    let covers = |row: usize, level: usize| counts[row] > level;

    if !is_blank && next > cursor_indent {
        let level = cursor_indent.div_ceil(width);
        let end = (cursor + 1..rows.len())
            .find(|&row| !covers(row, level))
            .unwrap_or(rows.len());
        return (end > cursor + 1).then_some((level, cursor + 1..end));
    }
    if !is_blank && previous > cursor_indent {
        let level = cursor_indent.div_ceil(width);
        let start = (0..cursor)
            .rev()
            .find(|&row| !covers(row, level))
            .map_or(0, |row| row + 1);
        return (start < cursor).then_some((level, start..cursor));
    }
    let level = counts[cursor].checked_sub(1)?;
    let start = (0..cursor)
        .rev()
        .find(|&row| !covers(row, level))
        .map_or(0, |row| row + 1);
    let end = (cursor..rows.len())
        .find(|&row| !covers(row, level))
        .unwrap_or(rows.len());
    Some((level, start..end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta_from(lines: &[&str]) -> SideIndentMeta {
        SideIndentMeta::from_numbered_lines(
            lines.iter().copied().enumerate().map(|(i, s)| (i + 1, s)),
        )
    }

    #[test]
    fn nested_blocks_and_blank_lines_compute_guides() {
        let lines = ["fn a() {", "    if x {", "", "        y();", "    }", "}"];
        let meta = meta_from(&lines);
        assert_eq!(meta.tab_size, 4);
        let counts: Vec<usize> = (1..=lines.len())
            .map(|n| meta.guides_for_line(n, None).count)
            .collect();
        assert_eq!(counts, vec![0, 1, 2, 2, 1, 0]);
    }

    #[test]
    fn active_block_highlights_opener_closer_inside_and_blank_line() {
        let lines = ["fn a() {", "    let x = 1;", "", "    let y = 2;", "}"];
        let meta = meta_from(&lines);

        // Opener highlights block below it.
        let opener = meta.active_block_for_line(1).expect("opener block");
        assert_eq!(opener.0, 0);
        assert_eq!(
            (1..=5)
                .map(|n| meta.guides_for_line(n, Some((opener.0, &opener.1))).active)
                .collect::<Vec<_>>(),
            vec![None, Some(0), Some(0), Some(0), None]
        );

        // Closer highlights block above it.
        let closer = meta.active_block_for_line(5).expect("closer block");
        assert_eq!(closer, opener);

        // Inside line highlights innermost guide.
        let inside = meta.active_block_for_line(2).expect("inside block");
        assert_eq!(inside, opener);

        // Blank line inside block highlights its block.
        let blank = meta.active_block_for_line(3).expect("blank block");
        assert_eq!(blank, opener);
    }

    #[test]
    fn detect_tab_size_distinguishes_two_and_four_spaces() {
        assert_eq!(
            detect_tab_size(["fn a() {", "  if x {", "    y();", "  }", "}"].into_iter()),
            2
        );
        assert_eq!(
            detect_tab_size(["fn a() {", "    if x {", "        y();", "    }", "}"].into_iter()),
            4
        );
    }
}
