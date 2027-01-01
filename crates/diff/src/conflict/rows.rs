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
    lang: String,
    highlighter: Option<Arc<crate::SyntaxHighlighter>>,
    line_ranges: Arc<HashMap<usize, Range<usize>>>,
    max_line_no: usize,
}

pub(super) struct CachedBaseHighlighter {
    model_id: u64,
    lang: String,
    highlighter: Option<Arc<crate::SyntaxHighlighter>>,
    line_ranges: Arc<HashMap<(usize, usize), Range<usize>>>,
}

pub(super) struct CachedSideIndent {
    model_id: u64,
    side_id: u8,
    indent: Arc<crate::indent_guides::SideIndentMeta>,
    folds: Arc<crate::folding::CodeFoldRanges>,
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
        byte_range: Option<Range<usize>>,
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
    ranges_len: usize,
    base_ranges_len: usize,
    folded_hash: u64,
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
    base_ranges_len: usize,
    current_folded_hash: u64,
    incoming_folded_hash: u64,
}

const CONFLICT_SYNC_HIGHLIGHT_MAX_BYTES: usize = 16 * 1024;

thread_local! {
    static CONFLICT_HL_CACHE: RefCell<Vec<CachedSideHighlighter>> = const { RefCell::new(Vec::new()) };
    static CONFLICT_BASE_HL_CACHE: RefCell<Vec<CachedBaseHighlighter>> = const { RefCell::new(Vec::new()) };
    static CONFLICT_HL_IN_FLIGHT: RefCell<HashSet<(u64, u8, String)>> = RefCell::new(HashSet::new());
    static CONFLICT_BASE_HL_IN_FLIGHT: RefCell<HashSet<(u64, String)>> = RefCell::new(HashSet::new());
    static CONFLICT_INDENT_CACHE: RefCell<Vec<CachedSideIndent>> = const { RefCell::new(Vec::new()) };
    static CONFLICT_ROWS_CACHE: RefCell<Vec<CachedSideRows>> = const { RefCell::new(Vec::new()) };
    static CONFLICT_INLINE_ROWS_CACHE: RefCell<lru::LruCache<InlineRowsCacheKey, CachedInlineRows>> =
        RefCell::new(lru::LruCache::new(NonZeroUsize::new(4).expect("non-zero capacity")));
}

pub fn clear_conflict_editor_caches() {
    CONFLICT_HL_CACHE.with(|cache| cache.borrow_mut().clear());
    CONFLICT_BASE_HL_CACHE.with(|cache| cache.borrow_mut().clear());
    CONFLICT_HL_IN_FLIGHT.with(|set| set.borrow_mut().clear());
    CONFLICT_BASE_HL_IN_FLIGHT.with(|set| set.borrow_mut().clear());
    CONFLICT_INDENT_CACHE.with(|cache| cache.borrow_mut().clear());
    CONFLICT_ROWS_CACHE.with(|cache| cache.borrow_mut().clear());
    CONFLICT_INLINE_ROWS_CACHE.with(|cache| cache.borrow_mut().clear());
}

pub(super) fn side_indent_meta_for(
    side: ConflictSide,
    model: &ThreeWayConflictModel,
) -> (
    Arc<crate::indent_guides::SideIndentMeta>,
    Arc<crate::folding::CodeFoldRanges>,
) {
    let side_id: u8 = match side {
        ConflictSide::Current => 0,
        ConflictSide::Incoming => 1,
    };
    if model.id != 0 {
        let hit = CONFLICT_INDENT_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            let pos = cache
                .iter()
                .position(|e| e.model_id == model.id && e.side_id == side_id)?;
            let entry = cache.remove(pos);
            let result = (Arc::clone(&entry.indent), Arc::clone(&entry.folds));
            cache.push(entry);
            Some(result)
        });
        if let Some(hit) = hit {
            return hit;
        }
    }
    let mut numbered: Vec<(usize, &str)> = Vec::new();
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
                    numbered.push((start_no + offset, line.as_str()));
                }
            }
            ConflictSegment::Conflict(hunk) => {
                let (lines, start_no) = match side {
                    ConflictSide::Current => (&hunk.current_lines, hunk.current_start_line),
                    ConflictSide::Incoming => (&hunk.incoming_lines, hunk.incoming_start_line),
                };
                for (offset, line) in lines.iter().enumerate() {
                    numbered.push((start_no + offset, line.as_str()));
                }
            }
        }
    }
    let indent = Arc::new(crate::indent_guides::SideIndentMeta::from_numbered_lines(
        numbered.iter().copied(),
    ));
    let folds = Arc::new(crate::folding::CodeFoldRanges::from_numbered_lines(
        numbered,
    ));
    if model.id != 0 {
        CONFLICT_INDENT_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 8 {
                cache.remove(0);
            }
            cache.push(CachedSideIndent {
                model_id: model.id,
                side_id,
                indent: Arc::clone(&indent),
                folds: Arc::clone(&folds),
            });
        });
    }
    (indent, folds)
}

pub(super) type SideHighlighterResult = (
    Option<Arc<crate::SyntaxHighlighter>>,
    Arc<HashMap<usize, Range<usize>>>,
    usize,
);

#[cfg(test)]
pub(super) fn side_highlighter_for(
    path: Option<&Path>,
    side: ConflictSide,
    model: &ThreeWayConflictModel,
) -> SideHighlighterResult {
    let side_id: u8 = match side {
        ConflictSide::Current => 0,
        ConflictSide::Incoming => 1,
    };
    let lang = path.and_then(crate::language::detect_language);
    if model.id != 0
        && let Some(lang_str) = lang.as_deref()
    {
        let hit = CONFLICT_HL_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            let pos = cache.iter().position(|e| {
                e.model_id == model.id && e.side_id == side_id && e.lang == lang_str
            })?;
            let entry = cache.remove(pos);
            let result = (
                entry.highlighter.clone(),
                Arc::clone(&entry.line_ranges),
                entry.max_line_no,
            );
            cache.push(entry);
            Some(result)
        });
        if let Some(hit) = hit {
            return hit;
        }
    }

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
    // Skip syntax parsing on huge files (> 1 MB) to keep conflict opening instant.
    let hl = if full_text.len() <= 1024 * 1024 {
        lang.as_deref()
            .map(|lang| Arc::new(crate::SyntaxHighlighter::new(lang, &full_text)))
    } else {
        None
    };
    let line_ranges = Arc::new(line_ranges);
    // Only cache when a language was actually provided so pathless lookup calls
    // (e.g. `conflict_row_index_for_hunk`) can never poison real syntax highlights.
    if model.id != 0
        && let Some(lang) = lang
    {
        CONFLICT_HL_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 8 {
                cache.remove(0);
            }
            cache.push(CachedSideHighlighter {
                model_id: model.id,
                side_id,
                lang,
                highlighter: hl.clone(),
                line_ranges: Arc::clone(&line_ranges),
                max_line_no,
            });
        });
    }
    (hl, line_ranges, max_line_no)
}

pub(super) type BaseHighlighterResult = (
    Option<Arc<crate::SyntaxHighlighter>>,
    Arc<HashMap<(usize, usize), Range<usize>>>,
);

#[cfg(test)]
pub(super) fn base_highlighter_for(
    path: Option<&Path>,
    model: &ThreeWayConflictModel,
) -> BaseHighlighterResult {
    let Some(lang) = path.and_then(crate::language::detect_language) else {
        return (None, Arc::new(HashMap::new()));
    };
    if model.id != 0 {
        let hit = CONFLICT_BASE_HL_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            let pos = cache
                .iter()
                .position(|e| e.model_id == model.id && e.lang == lang)?;
            let entry = cache.remove(pos);
            let result = (entry.highlighter.clone(), Arc::clone(&entry.line_ranges));
            cache.push(entry);
            Some(result)
        });
        if let Some(hit) = hit {
            return hit;
        }
    }

    let mut full_text = String::new();
    let mut line_ranges = HashMap::new();
    for seg in &model.segments {
        if let ConflictSegment::Conflict(hunk) = seg
            && let Some(base_lines) = hunk.base_lines.as_deref()
        {
            for (b_ix, line) in base_lines.iter().enumerate() {
                let start = full_text.len();
                full_text.push_str(line);
                let end = full_text.len();
                full_text.push('\n');
                line_ranges.insert((hunk.index, b_ix), start..end);
            }
        }
    }
    let hl = if !full_text.is_empty() && full_text.len() <= 1024 * 1024 {
        Some(Arc::new(crate::SyntaxHighlighter::new(&lang, &full_text)))
    } else {
        None
    };
    let line_ranges = Arc::new(line_ranges);
    if model.id != 0 {
        CONFLICT_BASE_HL_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 4 {
                cache.remove(0);
            }
            cache.push(CachedBaseHighlighter {
                model_id: model.id,
                lang,
                highlighter: hl.clone(),
                line_ranges: Arc::clone(&line_ranges),
            });
        });
    }
    (hl, line_ranges)
}

/// Non-blocking variant of [`side_highlighter_for`] for UI rendering: small
/// files (`<= 16 KB`) parse synchronously in `< 1ms`; larger files dispatch
/// `SyntaxHighlighter::new` to `GithunkExecutorPool::Compute` and invoke
/// `on_ready` when cached so the UI thread never blocks on 3-way conflict opens.
pub(super) fn side_highlighter_for_async(
    path: Option<&Path>,
    side: ConflictSide,
    model: &ThreeWayConflictModel,
    on_ready: Option<crate::viewport::RedrawCallback>,
    cx: &gpui_kit::App,
) -> SideHighlighterResult {
    let side_id: u8 = match side {
        ConflictSide::Current => 0,
        ConflictSide::Incoming => 1,
    };
    let lang = path.and_then(crate::language::detect_language);
    if model.id != 0
        && let Some(lang_str) = lang.as_deref()
    {
        let hit = CONFLICT_HL_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            let pos = cache.iter().position(|e| {
                e.model_id == model.id && e.side_id == side_id && e.lang == lang_str
            })?;
            let entry = cache.remove(pos);
            let result = (
                entry.highlighter.clone(),
                Arc::clone(&entry.line_ranges),
                entry.max_line_no,
            );
            cache.push(entry);
            Some(result)
        });
        if let Some(hit) = hit {
            return hit;
        }
    }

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
    let line_ranges = Arc::new(line_ranges);
    let Some(lang_str) = lang else {
        return (None, line_ranges, max_line_no);
    };
    if full_text.len() > 1024 * 1024 {
        return (None, line_ranges, max_line_no);
    }
    if model.id == 0 || full_text.len() <= CONFLICT_SYNC_HIGHLIGHT_MAX_BYTES {
        let hl = Some(Arc::new(crate::SyntaxHighlighter::new(
            &lang_str, &full_text,
        )));
        if model.id != 0 {
            CONFLICT_HL_CACHE.with(|cache| {
                let mut cache = cache.borrow_mut();
                if cache.len() >= 8 {
                    cache.remove(0);
                }
                cache.push(CachedSideHighlighter {
                    model_id: model.id,
                    side_id,
                    lang: lang_str,
                    highlighter: hl.clone(),
                    line_ranges: Arc::clone(&line_ranges),
                    max_line_no,
                });
            });
        }
        return (hl, line_ranges, max_line_no);
    }

    let model_id = model.id;
    let flight_key = (model_id, side_id, lang_str.clone());
    let should_spawn =
        CONFLICT_HL_IN_FLIGHT.with(|set| set.borrow_mut().insert(flight_key.clone()));
    if should_spawn {
        let bg = cx.background_executor().clone();
        let ranges_for_cache = Arc::clone(&line_ranges);
        cx.spawn(async move |cx| {
            let lang_for_parse = lang_str.clone();
            let hl = crate::highlight::run_on_compute_pool(bg, move || {
                Arc::new(crate::SyntaxHighlighter::new(&lang_for_parse, &full_text))
            })
            .await;
            cx.update(|cx| {
                CONFLICT_HL_IN_FLIGHT.with(|set| {
                    set.borrow_mut().remove(&flight_key);
                });
                CONFLICT_HL_CACHE.with(|cache| {
                    let mut cache = cache.borrow_mut();
                    if cache.len() >= 8 {
                        cache.remove(0);
                    }
                    cache.push(CachedSideHighlighter {
                        model_id,
                        side_id,
                        lang: lang_str,
                        highlighter: Some(hl),
                        line_ranges: ranges_for_cache,
                        max_line_no,
                    });
                });
                if let Some(cb) = on_ready {
                    cb(cx);
                }
            });
        })
        .detach();
    }
    (None, line_ranges, max_line_no)
}

/// Non-blocking variant of [`base_highlighter_for`] for UI rendering.
pub(super) fn base_highlighter_for_async(
    path: Option<&Path>,
    model: &ThreeWayConflictModel,
    on_ready: Option<crate::viewport::RedrawCallback>,
    cx: &gpui_kit::App,
) -> BaseHighlighterResult {
    let Some(lang) = path.and_then(crate::language::detect_language) else {
        return (None, Arc::new(HashMap::new()));
    };
    if model.id != 0 {
        let hit = CONFLICT_BASE_HL_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            let pos = cache
                .iter()
                .position(|e| e.model_id == model.id && e.lang == lang)?;
            let entry = cache.remove(pos);
            let result = (entry.highlighter.clone(), Arc::clone(&entry.line_ranges));
            cache.push(entry);
            Some(result)
        });
        if let Some(hit) = hit {
            return hit;
        }
    }

    let mut full_text = String::new();
    let mut line_ranges = HashMap::new();
    for seg in &model.segments {
        if let ConflictSegment::Conflict(hunk) = seg
            && let Some(base_lines) = hunk.base_lines.as_deref()
        {
            for (b_ix, line) in base_lines.iter().enumerate() {
                let start = full_text.len();
                full_text.push_str(line);
                let end = full_text.len();
                full_text.push('\n');
                line_ranges.insert((hunk.index, b_ix), start..end);
            }
        }
    }
    let line_ranges = Arc::new(line_ranges);
    if full_text.is_empty() || full_text.len() > 1024 * 1024 {
        return (None, line_ranges);
    }
    if model.id == 0 || full_text.len() <= CONFLICT_SYNC_HIGHLIGHT_MAX_BYTES {
        let hl = Some(Arc::new(crate::SyntaxHighlighter::new(&lang, &full_text)));
        if model.id != 0 {
            CONFLICT_BASE_HL_CACHE.with(|cache| {
                let mut cache = cache.borrow_mut();
                if cache.len() >= 4 {
                    cache.remove(0);
                }
                cache.push(CachedBaseHighlighter {
                    model_id: model.id,
                    lang,
                    highlighter: hl.clone(),
                    line_ranges: Arc::clone(&line_ranges),
                });
            });
        }
        return (hl, line_ranges);
    }

    let model_id = model.id;
    let flight_key = (model_id, lang.clone());
    let should_spawn =
        CONFLICT_BASE_HL_IN_FLIGHT.with(|set| set.borrow_mut().insert(flight_key.clone()));
    if should_spawn {
        let bg = cx.background_executor().clone();
        let ranges_for_cache = Arc::clone(&line_ranges);
        cx.spawn(async move |cx| {
            let lang_for_parse = lang.clone();
            let hl = crate::highlight::run_on_compute_pool(bg, move || {
                Arc::new(crate::SyntaxHighlighter::new(&lang_for_parse, &full_text))
            })
            .await;
            cx.update(|cx| {
                CONFLICT_BASE_HL_IN_FLIGHT.with(|set| {
                    set.borrow_mut().remove(&flight_key);
                });
                CONFLICT_BASE_HL_CACHE.with(|cache| {
                    let mut cache = cache.borrow_mut();
                    if cache.len() >= 4 {
                        cache.remove(0);
                    }
                    cache.push(CachedBaseHighlighter {
                        model_id,
                        lang,
                        highlighter: Some(hl),
                        line_ranges: ranges_for_cache,
                    });
                });
                if let Some(cb) = on_ready {
                    cb(cx);
                }
            });
        })
        .detach();
    }
    (None, line_ranges)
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
    base_ranges: &HashMap<(usize, usize), Range<usize>>,
    hidden_lines: &HashSet<usize>,
) -> SideDisplayRowsResult {
    let side_id: u8 = match side {
        ConflictSide::Current => 0,
        ConflictSide::Incoming => 1,
    };
    let ranges_len = line_ranges.len();
    let base_ranges_len = if show_base { base_ranges.len() } else { 0 };
    let folded_hash = crate::folding::folded_lines_hash(hidden_lines);
    if model.id != 0 {
        let hit = CONFLICT_ROWS_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            let pos = cache.iter().position(|e| {
                e.model_id == model.id
                    && e.side_id == side_id
                    && e.show_base == show_base
                    && e.ranges_len == ranges_len
                    && e.base_ranges_len == base_ranges_len
                    && e.folded_hash == folded_hash
            })?;
            let entry = cache.remove(pos);
            let result = (
                Arc::clone(&entry.rows),
                entry.max_line_chars,
                Arc::clone(&entry.line_to_row),
                Arc::clone(&entry.hunk_to_row),
            );
            cache.push(entry);
            Some(result)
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
                    if hidden_lines.contains(&line_no) {
                        continue;
                    }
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
                                byte_range: base_ranges.get(&(hunk.index, b_ix)).cloned(),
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
                        if hidden_lines.contains(&line_no) {
                            continue;
                        }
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
                ranges_len,
                base_ranges_len,
                folded_hash,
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
    let empty = HashMap::new();
    let empty_base = HashMap::new();
    let empty_hidden = HashSet::new();
    let (_, _, line_to_row, _) =
        side_display_rows_for(side, show_base, model, &empty, &empty_base, &empty_hidden);
    line_to_row.get(&line_no).copied()
}

pub fn conflict_row_index_for_hunk(
    model: &ThreeWayConflictModel,
    side: ConflictSide,
    show_base: bool,
    hunk_index: usize,
) -> Option<usize> {
    let empty = HashMap::new();
    let empty_base = HashMap::new();
    let empty_hidden = HashSet::new();
    let (_, _, _, hunk_to_row) =
        side_display_rows_for(side, show_base, model, &empty, &empty_base, &empty_hidden);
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
        branch_label: Option<SharedString>,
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
        byte_range: Option<Range<usize>>,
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
        is_base: bool,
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
    base_ranges: &HashMap<(usize, usize), Range<usize>>,
    current_hidden: &HashSet<usize>,
    incoming_hidden: &HashSet<usize>,
) -> InlineDisplayRowsResult {
    let base_ranges_len = if show_base { base_ranges.len() } else { 0 };
    let current_folded_hash = crate::folding::folded_lines_hash(current_hidden);
    let incoming_folded_hash = crate::folding::folded_lines_hash(incoming_hidden);
    let cache_key = (model.id != 0).then(|| InlineRowsCacheKey {
        model_id: model.id,
        show_base,
        choices_hash: inline_choices_hash(model),
        current_ranges_len: current_ranges.len(),
        incoming_ranges_len: incoming_ranges.len(),
        base_ranges_len,
        current_folded_hash,
        incoming_folded_hash,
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
                    if current_hidden.contains(&line_no) {
                        continue;
                    }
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
                            branch_label: Some(SharedString::from(hunk.current_label.clone())),
                        });
                        if hunk.current_lines.is_empty() {
                            rows.push(InlineDisplayRow::EmptyNote { is_base: false });
                        } else {
                            for (ix, line) in hunk.current_lines.iter().enumerate() {
                                let line_no = hunk.current_start_line + ix;
                                if current_hidden.contains(&line_no) {
                                    continue;
                                }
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
                                branch_label: None,
                            });
                            if base_lines.is_empty() {
                                rows.push(InlineDisplayRow::EmptyNote { is_base: true });
                            } else {
                                for (ix, line) in base_lines.iter().enumerate() {
                                    max_line_chars = max_line_chars.max(line.chars().count());
                                    rows.push(InlineDisplayRow::BaseLine {
                                        line_no: ix + 1,
                                        text: SharedString::from(line.clone()),
                                        byte_range: base_ranges.get(&(hunk.index, ix)).cloned(),
                                    });
                                }
                            }
                        }

                        rows.push(InlineDisplayRow::SectionLabel {
                            side: Some(ConflictSide::Incoming),
                            branch_label: Some(SharedString::from(hunk.incoming_label.clone())),
                        });
                        if hunk.incoming_lines.is_empty() {
                            rows.push(InlineDisplayRow::EmptyNote { is_base: false });
                        } else {
                            for (ix, line) in hunk.incoming_lines.iter().enumerate() {
                                let line_no = hunk.incoming_start_line + ix;
                                if incoming_hidden.contains(&line_no) {
                                    continue;
                                }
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
                            rows.push(InlineDisplayRow::EmptyNote { is_base: false });
                        } else {
                            for (ix, line) in hunk.current_lines.iter().enumerate() {
                                let line_no = hunk.current_start_line + ix;
                                if current_hidden.contains(&line_no) {
                                    continue;
                                }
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
                            rows.push(InlineDisplayRow::EmptyNote { is_base: false });
                        } else {
                            for (ix, line) in hunk.incoming_lines.iter().enumerate() {
                                let line_no = hunk.incoming_start_line + ix;
                                if incoming_hidden.contains(&line_no) {
                                    continue;
                                }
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
                            if current_hidden.contains(&line_no) {
                                continue;
                            }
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
                            if incoming_hidden.contains(&line_no) {
                                continue;
                            }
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
                            if incoming_hidden.contains(&line_no) {
                                continue;
                            }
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
                            if current_hidden.contains(&line_no) {
                                continue;
                            }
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
    let empty = HashMap::new();
    let empty_base = HashMap::new();
    let empty_hidden = HashSet::new();
    let (_, _, hunk_to_row, _) = inline_display_rows_for(
        show_base,
        model,
        &empty,
        &empty,
        &empty_base,
        &empty_hidden,
        &empty_hidden,
    );
    hunk_to_row.get(&hunk_index).copied()
}

pub fn conflict_side_line_numbers(
    model: &ThreeWayConflictModel,
    side: ConflictSide,
    show_base: bool,
) -> Vec<usize> {
    let empty = HashMap::new();
    let empty_base = HashMap::new();
    let empty_hidden = HashSet::new();
    let (display_rows, _, _, _) =
        side_display_rows_for(side, show_base, model, &empty, &empty_base, &empty_hidden);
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
