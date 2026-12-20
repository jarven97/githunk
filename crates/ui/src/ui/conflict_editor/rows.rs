use gpui_kit::SharedString;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::num::NonZeroUsize;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use super::*;

pub(super) struct CachedSideHighlighter {
    model_id: u64,
    side_id: u8,
    highlighter: Option<Arc<gpui_kit::component::highlighter::SyntaxHighlighter>>,
    line_ranges: Arc<HashMap<usize, Range<usize>>>,
    max_line_no: usize,
}

#[derive(Clone)]
pub(super) enum SideDisplayRow {
    CommonLine {
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
    },
    HunkHeader {
        hunk_index: usize,
        side_label: SharedString,
    },
    BaseHeader,
    BaseEmpty,
    BaseLine {
        line_no: usize,
        text: SharedString,
    },
    HunkEmpty {
        hunk_index: usize,
    },
    HunkLine {
        hunk_index: usize,
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
        changed_from_base: bool,
    },
}

pub(super) struct CachedSideRows {
    model_id: u64,
    side_id: u8,
    show_base: bool,
    rows: Arc<Vec<SideDisplayRow>>,
    max_line_chars: usize,
    line_to_row: Arc<HashMap<usize, usize>>,
    hunk_to_row: Arc<HashMap<usize, usize>>,
}

#[derive(Clone)]
pub(super) struct CachedInlineRows {
    rows: Arc<Vec<InlineDisplayRow>>,
    max_line_chars: usize,
    hunk_to_row: Arc<HashMap<usize, usize>>,
    overview_markers: Arc<Vec<ConflictOverviewMarker>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct InlineRowsCacheKey {
    model_id: u64,
    show_base: bool,
    choices_hash: u64,
    current_ranges_len: usize,
    incoming_ranges_len: usize,
}

thread_local! {
    static CONFLICT_HL_CACHE: RefCell<Vec<CachedSideHighlighter>> = const { RefCell::new(Vec::new()) };
    static CONFLICT_ROWS_CACHE: RefCell<Vec<CachedSideRows>> = const { RefCell::new(Vec::new()) };
    static CONFLICT_INLINE_ROWS_CACHE: RefCell<lru::LruCache<InlineRowsCacheKey, CachedInlineRows>> =
        RefCell::new(lru::LruCache::new(NonZeroUsize::new(4).expect("non-zero capacity")));
}

pub fn clear_conflict_editor_caches() {
    CONFLICT_HL_CACHE.with(|cache| cache.borrow_mut().clear());
    CONFLICT_ROWS_CACHE.with(|cache| cache.borrow_mut().clear());
    CONFLICT_INLINE_ROWS_CACHE.with(|cache| cache.borrow_mut().clear());
}

pub(super) type SideHighlighterResult = (
    Option<Arc<gpui_kit::component::highlighter::SyntaxHighlighter>>,
    Arc<HashMap<usize, Range<usize>>>,
    usize,
);

pub(super) fn side_highlighter_for(
    path: Option<&Path>,
    side: ConflictSide,
    model: &ThreeWayConflictModel,
) -> SideHighlighterResult {
    let side_id: u8 = match side {
        ConflictSide::Current => 0,
        ConflictSide::Incoming => 1,
    };
    if model.id != 0 {
        let hit = CONFLICT_HL_CACHE.with(|cache| {
            cache
                .borrow()
                .iter()
                .find(|e| e.model_id == model.id && e.side_id == side_id)
                .map(|e| {
                    (
                        e.highlighter.clone(),
                        Arc::clone(&e.line_ranges),
                        e.max_line_no,
                    )
                })
        });
        if let Some(hit) = hit {
            return hit;
        }
    }

    let lang = path.and_then(super::super::language::detect_language);
    let mut full_text = String::new();
    let mut line_ranges = HashMap::new();
    let mut max_line_no = 1usize;
    for seg in &model.segments {
        match seg {
            ConflictSegment::Common {
                lines,
                current_start_line,
                incoming_start_line,
            } => {
                let start_no = match side {
                    ConflictSide::Current => *current_start_line,
                    ConflictSide::Incoming => *incoming_start_line,
                };
                for (offset, line) in lines.iter().enumerate() {
                    let line_no = start_no + offset;
                    max_line_no = max_line_no.max(line_no);
                    if lang.is_some() {
                        let start = full_text.len();
                        full_text.push_str(line);
                        let end = full_text.len();
                        full_text.push('\n');
                        line_ranges.insert(line_no, start..end);
                    }
                }
            }
            ConflictSegment::Conflict(hunk) => {
                let (lines, start_no) = match side {
                    ConflictSide::Current => (&hunk.current_lines, hunk.current_start_line),
                    ConflictSide::Incoming => (&hunk.incoming_lines, hunk.incoming_start_line),
                };
                for (offset, line) in lines.iter().enumerate() {
                    let line_no = start_no + offset;
                    max_line_no = max_line_no.max(line_no);
                    if lang.is_some() {
                        let start = full_text.len();
                        full_text.push_str(line);
                        let end = full_text.len();
                        full_text.push('\n');
                        line_ranges.insert(line_no, start..end);
                    }
                }
            }
        }
    }
    // Skip tree-sitter parsing on huge files (> 1 MB) to keep conflict opening instant.
    let hl = if full_text.len() <= 1024 * 1024 {
        lang.map(|lang| {
            if lang == "vue" || lang == "scss" {
                crate::app::register_extra_languages();
            }
            let mut hl = gpui_kit::component::highlighter::SyntaxHighlighter::new(&lang);
            let rope = gpui_kit::component::Rope::from_str(&full_text);
            hl.update(None, &rope, None);
            Arc::new(hl)
        })
    } else {
        None
    };
    let line_ranges = Arc::new(line_ranges);
    if model.id != 0 {
        CONFLICT_HL_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 4 {
                cache.remove(0);
            }
            cache.push(CachedSideHighlighter {
                model_id: model.id,
                side_id,
                highlighter: hl.clone(),
                line_ranges: Arc::clone(&line_ranges),
                max_line_no,
            });
        });
    }
    (hl, line_ranges, max_line_no)
}

pub(super) type SideDisplayRowsResult = (
    Arc<Vec<SideDisplayRow>>,
    usize,
    Arc<HashMap<usize, usize>>,
    Arc<HashMap<usize, usize>>,
);

pub(super) fn side_display_rows_for(
    side: ConflictSide,
    show_base: bool,
    model: &ThreeWayConflictModel,
    line_ranges: &HashMap<usize, Range<usize>>,
) -> SideDisplayRowsResult {
    let side_id: u8 = match side {
        ConflictSide::Current => 0,
        ConflictSide::Incoming => 1,
    };
    if model.id != 0 {
        let hit = CONFLICT_ROWS_CACHE.with(|cache| {
            cache
                .borrow()
                .iter()
                .find(|e| {
                    e.model_id == model.id && e.side_id == side_id && e.show_base == show_base
                })
                .map(|e| {
                    (
                        Arc::clone(&e.rows),
                        e.max_line_chars,
                        Arc::clone(&e.line_to_row),
                        Arc::clone(&e.hunk_to_row),
                    )
                })
        });
        if let Some(hit) = hit {
            return hit;
        }
    }

    let mut rows = Vec::new();
    let mut max_line_chars = 0usize;
    let mut line_to_row = HashMap::new();
    let mut hunk_to_row = HashMap::new();

    for seg in &model.segments {
        match seg {
            ConflictSegment::Common {
                lines,
                current_start_line,
                incoming_start_line,
            } => {
                let start_no = match side {
                    ConflictSide::Current => *current_start_line,
                    ConflictSide::Incoming => *incoming_start_line,
                };
                for (offset, line) in lines.iter().enumerate() {
                    let line_no = start_no + offset;
                    max_line_chars = max_line_chars.max(line.chars().count());
                    line_to_row.insert(line_no, rows.len());
                    rows.push(SideDisplayRow::CommonLine {
                        line_no,
                        text: SharedString::from(line.clone()),
                        byte_range: line_ranges.get(&line_no).cloned(),
                    });
                }
            }
            ConflictSegment::Conflict(hunk) => {
                let (hunk_lines, start_no, side_label) = match side {
                    ConflictSide::Current => (
                        &hunk.current_lines,
                        hunk.current_start_line,
                        hunk.current_label.as_str(),
                    ),
                    ConflictSide::Incoming => (
                        &hunk.incoming_lines,
                        hunk.incoming_start_line,
                        hunk.incoming_label.as_str(),
                    ),
                };
                hunk_to_row.insert(hunk.index, rows.len());
                rows.push(SideDisplayRow::HunkHeader {
                    hunk_index: hunk.index,
                    side_label: SharedString::from(side_label.to_owned()),
                });

                if show_base && let Some(base_lines) = hunk.base_lines.as_deref() {
                    rows.push(SideDisplayRow::BaseHeader);
                    if base_lines.is_empty() {
                        rows.push(SideDisplayRow::BaseEmpty);
                    } else {
                        for (b_ix, b_line) in base_lines.iter().enumerate() {
                            max_line_chars = max_line_chars.max(b_line.chars().count());
                            rows.push(SideDisplayRow::BaseLine {
                                line_no: b_ix + 1,
                                text: SharedString::from(b_line.clone()),
                            });
                        }
                    }
                }

                if hunk_lines.is_empty() {
                    rows.push(SideDisplayRow::HunkEmpty {
                        hunk_index: hunk.index,
                    });
                } else {
                    let base_diff = hunk
                        .base_lines
                        .as_deref()
                        .map(|base| changed_relative_to_base(base, hunk_lines));
                    for (l_ix, line) in hunk_lines.iter().enumerate() {
                        let line_no = start_no + l_ix;
                        max_line_chars = max_line_chars.max(line.chars().count());
                        line_to_row.insert(line_no, rows.len());
                        let changed_from_base = base_diff
                            .as_ref()
                            .and_then(|flags| flags.get(l_ix).copied())
                            .unwrap_or(false);
                        rows.push(SideDisplayRow::HunkLine {
                            hunk_index: hunk.index,
                            line_no,
                            text: SharedString::from(line.clone()),
                            byte_range: line_ranges.get(&line_no).cloned(),
                            changed_from_base,
                        });
                    }
                }
            }
        }
    }

    let rows = Arc::new(rows);
    let line_to_row = Arc::new(line_to_row);
    let hunk_to_row = Arc::new(hunk_to_row);
    if model.id != 0 {
        CONFLICT_ROWS_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 6 {
                cache.remove(0);
            }
            cache.push(CachedSideRows {
                model_id: model.id,
                side_id,
                show_base,
                rows: Arc::clone(&rows),
                max_line_chars,
                line_to_row: Arc::clone(&line_to_row),
                hunk_to_row: Arc::clone(&hunk_to_row),
            });
        });
    }
    (rows, max_line_chars, line_to_row, hunk_to_row)
}

pub fn conflict_row_index_for_line(
    model: &ThreeWayConflictModel,
    side: ConflictSide,
    show_base: bool,
    line_no: usize,
) -> Option<usize> {
    let (_, line_ranges, _) = side_highlighter_for(None, side, model);
    let (_, _, line_to_row, _) = side_display_rows_for(side, show_base, model, &line_ranges);
    line_to_row.get(&line_no).copied()
}

pub fn conflict_row_index_for_hunk(
    model: &ThreeWayConflictModel,
    side: ConflictSide,
    show_base: bool,
    hunk_index: usize,
) -> Option<usize> {
    let (_, line_ranges, _) = side_highlighter_for(None, side, model);
    let (_, _, _, hunk_to_row) = side_display_rows_for(side, show_base, model, &line_ranges);
    hunk_to_row.get(&hunk_index).copied()
}

#[derive(Clone)]
pub(super) enum InlineDisplayRow {
    CommonLine {
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
    },
    HunkHeader {
        hunk_index: usize,
        current_label: SharedString,
        incoming_label: SharedString,
        choice: ConflictHunkChoice,
    },
    SectionLabel {
        side: Option<ConflictSide>,
        label: SharedString,
    },
    CurrentLine {
        hunk_index: usize,
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
    },
    BaseLine {
        line_no: usize,
        text: SharedString,
    },
    IncomingLine {
        hunk_index: usize,
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
    },
    ResolvedLine {
        hunk_index: usize,
        side: ConflictSide,
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
    },
    EmptyNote {
        label: SharedString,
    },
}

pub(super) fn inline_choices_hash(model: &ThreeWayConflictModel) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for seg in &model.segments {
        if let ConflictSegment::Conflict(hunk) = seg {
            (hunk.choice as u8).hash(&mut hasher);
        }
    }
    hasher.finish()
}

pub(super) type InlineDisplayRowsResult = (
    Arc<Vec<InlineDisplayRow>>,
    usize,
    Arc<HashMap<usize, usize>>,
    Arc<Vec<ConflictOverviewMarker>>,
);

pub(super) fn inline_display_rows_for(
    show_base: bool,
    model: &ThreeWayConflictModel,
    current_ranges: &HashMap<usize, Range<usize>>,
    incoming_ranges: &HashMap<usize, Range<usize>>,
) -> InlineDisplayRowsResult {
    let cache_key = (model.id != 0).then(|| InlineRowsCacheKey {
        model_id: model.id,
        show_base,
        choices_hash: inline_choices_hash(model),
        current_ranges_len: current_ranges.len(),
        incoming_ranges_len: incoming_ranges.len(),
    });
    if let Some(key) = cache_key {
        let hit = CONFLICT_INLINE_ROWS_CACHE.with(|cache| {
            cache.borrow_mut().get(&key).map(|entry| {
                (
                    Arc::clone(&entry.rows),
                    entry.max_line_chars,
                    Arc::clone(&entry.hunk_to_row),
                    Arc::clone(&entry.overview_markers),
                )
            })
        });
        if let Some(hit) = hit {
            return hit;
        }
    }

    let mut rows = Vec::new();
    let mut max_line_chars = 0usize;
    let mut hunk_to_row = HashMap::new();

    for seg in &model.segments {
        match seg {
            ConflictSegment::Common {
                lines,
                current_start_line,
                ..
            } => {
                for (ix, line) in lines.iter().enumerate() {
                    let line_no = current_start_line + ix;
                    max_line_chars = max_line_chars.max(line.chars().count());
                    rows.push(InlineDisplayRow::CommonLine {
                        line_no,
                        text: SharedString::from(line.clone()),
                        byte_range: current_ranges.get(&line_no).cloned(),
                    });
                }
            }
            ConflictSegment::Conflict(hunk) => {
                hunk_to_row.insert(hunk.index, rows.len());
                rows.push(InlineDisplayRow::HunkHeader {
                    hunk_index: hunk.index,
                    current_label: SharedString::from(hunk.current_label.clone()),
                    incoming_label: SharedString::from(hunk.incoming_label.clone()),
                    choice: hunk.choice,
                });

                match hunk.choice {
                    ConflictHunkChoice::Unresolved => {
                        rows.push(InlineDisplayRow::SectionLabel {
                            side: Some(ConflictSide::Current),
                            label: SharedString::from(format!(
                                "{} ({})",
                                crate::t!("conflict.pane_current"),
                                hunk.current_label
                            )),
                        });
                        if hunk.current_lines.is_empty() {
                            rows.push(InlineDisplayRow::EmptyNote {
                                label: SharedString::from(
                                    crate::t!("conflict.empty_side").to_string(),
                                ),
                            });
                        } else {
                            for (ix, line) in hunk.current_lines.iter().enumerate() {
                                let line_no = hunk.current_start_line + ix;
                                max_line_chars = max_line_chars.max(line.chars().count());
                                rows.push(InlineDisplayRow::CurrentLine {
                                    hunk_index: hunk.index,
                                    line_no,
                                    text: SharedString::from(line.clone()),
                                    byte_range: current_ranges.get(&line_no).cloned(),
                                });
                            }
                        }

                        if show_base && let Some(base_lines) = hunk.base_lines.as_deref() {
                            rows.push(InlineDisplayRow::SectionLabel {
                                side: None,
                                label: SharedString::from(
                                    crate::t!("conflict.base_ancestor").to_string(),
                                ),
                            });
                            if base_lines.is_empty() {
                                rows.push(InlineDisplayRow::EmptyNote {
                                    label: SharedString::from(
                                        crate::t!("conflict.base_empty").to_string(),
                                    ),
                                });
                            } else {
                                for (ix, line) in base_lines.iter().enumerate() {
                                    max_line_chars = max_line_chars.max(line.chars().count());
                                    rows.push(InlineDisplayRow::BaseLine {
                                        line_no: ix + 1,
                                        text: SharedString::from(line.clone()),
                                    });
                                }
                            }
                        }

                        rows.push(InlineDisplayRow::SectionLabel {
                            side: Some(ConflictSide::Incoming),
                            label: SharedString::from(format!(
                                "{} ({})",
                                crate::t!("conflict.pane_incoming"),
                                hunk.incoming_label
                            )),
                        });
                        if hunk.incoming_lines.is_empty() {
                            rows.push(InlineDisplayRow::EmptyNote {
                                label: SharedString::from(
                                    crate::t!("conflict.empty_side").to_string(),
                                ),
                            });
                        } else {
                            for (ix, line) in hunk.incoming_lines.iter().enumerate() {
                                let line_no = hunk.incoming_start_line + ix;
                                max_line_chars = max_line_chars.max(line.chars().count());
                                rows.push(InlineDisplayRow::IncomingLine {
                                    hunk_index: hunk.index,
                                    line_no,
                                    text: SharedString::from(line.clone()),
                                    byte_range: incoming_ranges.get(&line_no).cloned(),
                                });
                            }
                        }
                    }
                    ConflictHunkChoice::Current => {
                        if hunk.current_lines.is_empty() {
                            rows.push(InlineDisplayRow::EmptyNote {
                                label: SharedString::from(
                                    crate::t!("conflict.empty_side").to_string(),
                                ),
                            });
                        } else {
                            for (ix, line) in hunk.current_lines.iter().enumerate() {
                                let line_no = hunk.current_start_line + ix;
                                max_line_chars = max_line_chars.max(line.chars().count());
                                rows.push(InlineDisplayRow::ResolvedLine {
                                    hunk_index: hunk.index,
                                    side: ConflictSide::Current,
                                    line_no,
                                    text: SharedString::from(line.clone()),
                                    byte_range: current_ranges.get(&line_no).cloned(),
                                });
                            }
                        }
                    }
                    ConflictHunkChoice::Incoming => {
                        if hunk.incoming_lines.is_empty() {
                            rows.push(InlineDisplayRow::EmptyNote {
                                label: SharedString::from(
                                    crate::t!("conflict.empty_side").to_string(),
                                ),
                            });
                        } else {
                            for (ix, line) in hunk.incoming_lines.iter().enumerate() {
                                let line_no = hunk.incoming_start_line + ix;
                                max_line_chars = max_line_chars.max(line.chars().count());
                                rows.push(InlineDisplayRow::ResolvedLine {
                                    hunk_index: hunk.index,
                                    side: ConflictSide::Incoming,
                                    line_no,
                                    text: SharedString::from(line.clone()),
                                    byte_range: incoming_ranges.get(&line_no).cloned(),
                                });
                            }
                        }
                    }
                    ConflictHunkChoice::BothCurrentFirst => {
                        for (ix, line) in hunk.current_lines.iter().enumerate() {
                            let line_no = hunk.current_start_line + ix;
                            max_line_chars = max_line_chars.max(line.chars().count());
                            rows.push(InlineDisplayRow::ResolvedLine {
                                hunk_index: hunk.index,
                                side: ConflictSide::Current,
                                line_no,
                                text: SharedString::from(line.clone()),
                                byte_range: current_ranges.get(&line_no).cloned(),
                            });
                        }
                        for (ix, line) in hunk.incoming_lines.iter().enumerate() {
                            let line_no = hunk.incoming_start_line + ix;
                            max_line_chars = max_line_chars.max(line.chars().count());
                            rows.push(InlineDisplayRow::ResolvedLine {
                                hunk_index: hunk.index,
                                side: ConflictSide::Incoming,
                                line_no,
                                text: SharedString::from(line.clone()),
                                byte_range: incoming_ranges.get(&line_no).cloned(),
                            });
                        }
                    }
                    ConflictHunkChoice::BothIncomingFirst => {
                        for (ix, line) in hunk.incoming_lines.iter().enumerate() {
                            let line_no = hunk.incoming_start_line + ix;
                            max_line_chars = max_line_chars.max(line.chars().count());
                            rows.push(InlineDisplayRow::ResolvedLine {
                                hunk_index: hunk.index,
                                side: ConflictSide::Incoming,
                                line_no,
                                text: SharedString::from(line.clone()),
                                byte_range: incoming_ranges.get(&line_no).cloned(),
                            });
                        }
                        for (ix, line) in hunk.current_lines.iter().enumerate() {
                            let line_no = hunk.current_start_line + ix;
                            max_line_chars = max_line_chars.max(line.chars().count());
                            rows.push(InlineDisplayRow::ResolvedLine {
                                hunk_index: hunk.index,
                                side: ConflictSide::Current,
                                line_no,
                                text: SharedString::from(line.clone()),
                                byte_range: current_ranges.get(&line_no).cloned(),
                            });
                        }
                    }
                }
            }
        }
    }

    let overview_markers = Arc::new(extract_inline_overview_markers(&rows));
    let rows = Arc::new(rows);
    let hunk_to_row = Arc::new(hunk_to_row);
    if let Some(key) = cache_key {
        CONFLICT_INLINE_ROWS_CACHE.with(|cache| {
            cache.borrow_mut().put(
                key,
                CachedInlineRows {
                    rows: Arc::clone(&rows),
                    max_line_chars,
                    hunk_to_row: Arc::clone(&hunk_to_row),
                    overview_markers: Arc::clone(&overview_markers),
                },
            );
        });
    }
    (rows, max_line_chars, hunk_to_row, overview_markers)
}

pub fn conflict_inline_row_index_for_hunk(
    model: &ThreeWayConflictModel,
    show_base: bool,
    hunk_index: usize,
) -> Option<usize> {
    let (_, current_ranges, _) = side_highlighter_for(None, ConflictSide::Current, model);
    let (_, incoming_ranges, _) = side_highlighter_for(None, ConflictSide::Incoming, model);
    let (_, _, hunk_to_row, _) =
        inline_display_rows_for(show_base, model, &current_ranges, &incoming_ranges);
    hunk_to_row.get(&hunk_index).copied()
}

pub fn conflict_side_line_numbers(
    model: &ThreeWayConflictModel,
    side: ConflictSide,
    show_base: bool,
) -> Vec<usize> {
    let (_, line_ranges, _) = side_highlighter_for(None, side, model);
    let (display_rows, _, _, _) = side_display_rows_for(side, show_base, model, &line_ranges);
    display_rows
        .iter()
        .filter_map(|row| match row {
            SideDisplayRow::CommonLine { line_no, .. }
            | SideDisplayRow::HunkLine { line_no, .. } => Some(*line_no),
            _ => None,
        })
        .collect()
}

pub fn step_sorted_line_numbers(
    lines: &[usize],
    current: Option<usize>,
    delta: isize,
) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    let next_ix =
        match current.and_then(|line| lines.iter().position(|&candidate| candidate == line)) {
            Some(ix) => ix.saturating_add_signed(delta).min(lines.len() - 1),
            None if delta >= 0 => 0,
            None => lines.len() - 1,
        };
    Some(lines[next_ix])
}
