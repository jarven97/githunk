use super::*;

pub use githunk_ui::format_line_range_label;

pub fn normalize_diff_line_range(
    range: &DiffLineRange,
    files: &[DiffFile],
) -> (DiffSide, usize, usize) {
    if range.side() == range.end_side() {
        let start = range.start().min(range.end()).max(1);
        let end = range.start().max(range.end()).max(start);
        return (range.side(), start, end);
    }
    let end = range.end().max(1);
    let end_side = range.end_side();
    let (mut min_line, mut max_line) = (end, end);
    if let Some(file) = files.iter().find(|f| f.path() == range.path()) {
        let mut inside = false;
        for (pos, _) in file.source_lines() {
            let is_start = pos.side() == range.side() && pos.line() == range.start();
            let is_end = pos.side() == end_side && pos.line() == end;
            if is_start || is_end {
                inside = !inside;
                if pos.side() == end_side {
                    min_line = min_line.min(pos.line());
                    max_line = max_line.max(pos.line());
                }
                if !inside {
                    break;
                }
            } else if inside && pos.side() == end_side {
                min_line = min_line.min(pos.line());
                max_line = max_line.max(pos.line());
            }
        }
    }
    (end_side, min_line, max_line.max(min_line))
}

pub(crate) fn side_lines_match_path(side_lines: &ui::SideLinesCache, active_path: &str) -> bool {
    let any_entry = side_lines
        .modified
        .first()
        .or_else(|| side_lines.original.first());
    any_entry.is_some_and(|(pos, _)| pos.path() == active_path)
}

pub(crate) fn collect_side_lines_for_path(
    active_path: &str,
    patch: Option<&str>,
    files: &[DiffFile],
) -> ui::SideLinesCache {
    if let Some(patch_str) = patch
        && !patch_str.is_empty()
    {
        let cache = ui::SideLinesCache::from_patch(patch_str, files);
        if side_lines_match_path(&cache, active_path) {
            return cache;
        }
    }
    let mut cache = ui::SideLinesCache::default();
    if let Some(file) = files.iter().find(|f| f.path() == active_path) {
        for (pos, text) in file.source_lines() {
            let entry = (pos.clone(), text.to_string());
            match pos.side() {
                DiffSide::Original => cache.original.push(entry),
                DiffSide::Modified => cache.modified.push(entry),
            }
        }
    }
    cache
}

fn line_distance_to_hints(
    start_line: usize,
    end_line: usize,
    drag_endpoints: Option<(&DiffLinePosition, &DiffLinePosition)>,
    cursor_hint: Option<&DiffLinePosition>,
) -> usize {
    if let Some((anchor, focus)) = drag_endpoints {
        let hint_lo = anchor.line().min(focus.line());
        let hint_hi = anchor.line().max(focus.line());
        return start_line.abs_diff(hint_lo) + end_line.abs_diff(hint_hi);
    }
    if let Some(cursor) = cursor_hint {
        let c = cursor.line();
        if (start_line..=end_line).contains(&c) {
            return 0;
        }
        return c.abs_diff(start_line).min(c.abs_diff(end_line));
    }
    usize::MAX / 4
}

fn split_selected_text_lines(selected_text: &str) -> (Vec<&str>, bool) {
    let trailing_newline = selected_text.ends_with('\n');
    let without_trailing_nl = selected_text
        .strip_suffix("\r\n")
        .or_else(|| selected_text.strip_suffix('\n'))
        .unwrap_or(selected_text);
    let parts = without_trailing_nl
        .split('\n')
        .map(|part| part.strip_suffix('\r').unwrap_or(part))
        .collect();
    (parts, trailing_newline)
}

#[allow(clippy::too_many_arguments)]
pub fn resolve_code_selection_range(
    active_path: &str,
    selected_lines: Option<DiffLineRange>,
    selected_text: &str,
    drag_endpoints: Option<(&DiffLinePosition, &DiffLinePosition)>,
    original_lines: &[(DiffLinePosition, String)],
    modified_lines: &[(DiffLinePosition, String)],
    preferred_side: DiffSide,
    cursor_hint: Option<&DiffLinePosition>,
    files: &[DiffFile],
) -> Option<DiffLineRange> {
    if let Some(range) = selected_lines
        && range.path() == active_path
    {
        let (side, lo, hi) = normalize_diff_line_range(&range, files);
        return Some(DiffLineRange::new(active_path.to_string(), side, lo, hi));
    }

    if selected_text.is_empty() {
        return None;
    }

    let scoped_drag =
        drag_endpoints.filter(|(a, b)| a.path() == active_path && b.path() == active_path);
    let (parts, trailing_newline) = split_selected_text_lines(selected_text);
    if parts.is_empty() {
        return None;
    }

    let primary_side = scoped_drag.map(|(a, _)| a.side()).unwrap_or(preferred_side);
    let other_side = match primary_side {
        DiffSide::Original => DiffSide::Modified,
        DiffSide::Modified => DiffSide::Original,
    };
    let candidate_sides = [primary_side, other_side];

    let mut best_match: Option<(usize, DiffSide, usize, usize)> = None;
    for side in candidate_sides {
        let lines = match side {
            DiffSide::Original => original_lines,
            DiffSide::Modified => modified_lines,
        };
        if lines.is_empty() {
            continue;
        }
        let side_drag = scoped_drag.filter(|(a, _)| a.side() == side);
        let side_cursor = cursor_hint.filter(|c| c.side() == side && c.path() == active_path);

        if parts.len() == 1 {
            let needle = parts[0];
            for (pos, line_text) in lines {
                if !needle.is_empty() && !line_text.contains(needle) {
                    continue;
                }
                if needle.is_empty() && !line_text.is_empty() {
                    continue;
                }
                let dist = line_distance_to_hints(pos.line(), pos.line(), side_drag, side_cursor);
                let replace = best_match.is_none_or(|(best_dist, best_side, _, _)| {
                    (side == primary_side && best_side != primary_side) || dist < best_dist
                });
                if replace {
                    best_match = Some((dist, side, pos.line(), pos.line()));
                }
            }
        } else if lines.len() >= parts.len() {
            for start_ix in 0..=lines.len() - parts.len() {
                let first = &lines[start_ix];
                let last = &lines[start_ix + parts.len() - 1];
                if !first.1.ends_with(parts[0]) || !last.1.starts_with(parts[parts.len() - 1]) {
                    continue;
                }
                let middle_ok = (1..parts.len() - 1).all(|j| lines[start_ix + j].1 == parts[j]);
                if !middle_ok {
                    continue;
                }
                let start_line = first.0.line();
                let end_line = last.0.line();
                if end_line < start_line {
                    continue;
                }
                let dist = line_distance_to_hints(start_line, end_line, side_drag, side_cursor);
                let replace = best_match.is_none_or(|(best_dist, best_side, _, _)| {
                    (side == primary_side && best_side != primary_side) || dist < best_dist
                });
                if replace {
                    best_match = Some((dist, side, start_line, end_line));
                }
            }
        }

        if best_match.is_some() && side == primary_side {
            break;
        }
    }

    if let Some((_, side, lo, hi)) = best_match {
        return Some(DiffLineRange::new(active_path.to_string(), side, lo, hi));
    }

    if let Some((anchor, focus)) = scoped_drag {
        let side = anchor.side();
        let mut lo = anchor.line().min(focus.line()).max(1);
        let mut hi = anchor.line().max(focus.line()).max(lo);
        if trailing_newline && hi > lo && (hi - lo + 1) == parts.len() + 1 {
            if focus.line() > anchor.line() {
                hi = hi.saturating_sub(1).max(lo);
            } else if anchor.line() > focus.line() {
                lo = (lo + 1).min(hi);
            }
        }
        return Some(DiffLineRange::new(active_path.to_string(), side, lo, hi));
    }

    None
}

pub use githunk_ui::{highlight_source_with_injections, register_extra_languages};
