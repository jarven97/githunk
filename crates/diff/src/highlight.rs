use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use crate::document::merge_line_intervals;
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};
use gpui_kit::component::{Rope, ThemeColor};
use gpui_kit::{HighlightStyle, Hsla, SharedString, StyledText};
use lru::LruCache;

const MAX_CACHED_FILE_HIGHLIGHTERS: usize = 32;
const MAX_HIGHLIGHT_BYTES: usize = 1024 * 1024;

struct CachedFileHighlighter {
    highlighter: Arc<SyntaxHighlighter>,
    hl_theme_ptr: usize,
    content_hash: u64,
    line_ranges: Vec<Range<usize>>,
}

fn hash_lines(lines: &[&str]) -> u64 {
    let mut hasher = DefaultHasher::new();
    lines.len().hash(&mut hasher);
    for line in lines {
        line.hash(&mut hasher);
        0u8.hash(&mut hasher);
    }
    hasher.finish()
}

thread_local! {
    static NATIVE_DIFF_HIGHLIGHTERS: RefCell<LruCache<String, CachedFileHighlighter>> = RefCell::new(
        LruCache::new(std::num::NonZeroUsize::new(MAX_CACHED_FILE_HIGHLIGHTERS).expect("non-zero"))
    );
}

pub fn clear_native_diff_highlight_cache() {
    NATIVE_DIFF_HIGHLIGHTERS.with(|cache| {
        cache.borrow_mut().clear();
    });
}

/// Computes per-line syntax highlight spans for a file's source lines using a
/// bounded LRU cache keyed by `cache_key` and invalidated when `hl_theme` changes.
pub(crate) fn file_line_syntax_spans(
    cache_key: &str,
    path: &Path,
    lines: &[&str],
    hl_theme_arc: &Arc<HighlightTheme>,
) -> Vec<Vec<(Range<usize>, HighlightStyle)>> {
    if lines.is_empty() {
        return Vec::new();
    }
    let total_bytes: usize = lines.iter().map(|l| l.len() + 1).sum();
    if total_bytes > MAX_HIGHLIGHT_BYTES {
        return Vec::new();
    }
    let Some(lang) = crate::language::detect_language(path) else {
        return Vec::new();
    };
    let hl_theme_ptr = Arc::as_ptr(hl_theme_arc) as usize;
    let hl_theme = hl_theme_arc.as_ref();
    let content_hash = hash_lines(lines);

    NATIVE_DIFF_HIGHLIGHTERS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let entry = if let Some(existing) = cache.get_mut(cache_key) {
            if existing.line_ranges.len() == lines.len() && existing.content_hash == content_hash {
                existing.hl_theme_ptr = hl_theme_ptr;
                existing
            } else {
                let (hl, ranges) = build_highlighter(&lang, lines);
                existing.highlighter = hl;
                existing.hl_theme_ptr = hl_theme_ptr;
                existing.content_hash = content_hash;
                existing.line_ranges = ranges;
                existing
            }
        } else {
            let (hl, ranges) = build_highlighter(&lang, lines);
            cache.put(
                cache_key.to_owned(),
                CachedFileHighlighter {
                    highlighter: hl,
                    hl_theme_ptr,
                    content_hash,
                    line_ranges: ranges,
                },
            );
            cache.get_mut(cache_key).expect("just inserted")
        };

        entry
            .line_ranges
            .iter()
            .zip(lines.iter())
            .map(|(range, text)| {
                let content_len = text.len();
                if content_len == 0 {
                    return Vec::new();
                }
                let line_start = range.start;
                entry
                    .highlighter
                    .styles(range, hl_theme)
                    .into_iter()
                    .filter_map(|(r, style)| {
                        let start = r.start.saturating_sub(line_start);
                        let end = r.end.saturating_sub(line_start);
                        (start < end
                            && end <= content_len
                            && text.is_char_boundary(start)
                            && text.is_char_boundary(end))
                        .then_some((start..end, style))
                    })
                    .collect()
            })
            .collect()
    })
}

fn build_highlighter(lang: &str, lines: &[&str]) -> (Arc<SyntaxHighlighter>, Vec<Range<usize>>) {
    if lang == "vue" || lang == "scss" {
        crate::language::register_extra_languages();
    }
    let total_bytes: usize = lines.iter().map(|l| l.len() + 1).sum();
    let mut full = String::with_capacity(total_bytes);
    let mut ranges = Vec::with_capacity(lines.len());
    for line in lines {
        let start = full.len();
        full.push_str(line);
        let end = full.len();
        full.push('\n');
        ranges.push(start..end);
    }
    let mut hl = SyntaxHighlighter::new(lang);
    let rope = Rope::from_str(&full);
    hl.update(None, &rope, None);
    (Arc::new(hl), ranges)
}

/// Builds a single `StyledText` per line by linearly merging syntax, word-diff,
/// search highlight, and selection intervals (avoiding multi-div span explosion).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_line_styled_text(
    text: &str,
    syntax_spans: &[(Range<usize>, HighlightStyle)],
    word_highlights: &[Range<usize>],
    search_spans: &[(Range<usize>, Option<Hsla>, bool)],
    selection_range: Option<Range<usize>>,
    word_bg: Option<Hsla>,
    colors: &ThemeColor,
) -> StyledText {
    let shared = SharedString::from(if text.is_empty() {
        " ".to_owned()
    } else {
        text.to_owned()
    });
    if text.is_empty() {
        return StyledText::new(shared);
    }
    let syntax_ranges: Vec<Range<usize>> = syntax_spans.iter().map(|(r, _)| r.clone()).collect();
    let search_for_merge: Vec<(Range<usize>, bool)> = search_spans
        .iter()
        .map(|(r, _, active)| (r.clone(), *active))
        .collect();
    let merged = merge_line_intervals(
        text,
        &syntax_ranges,
        word_highlights,
        &search_for_merge,
        selection_range,
    );
    if merged.is_empty() {
        return StyledText::new(shared);
    }
    let highlights: Vec<(Range<usize>, HighlightStyle)> = merged
        .into_iter()
        .map(|layer| {
            let mut style = layer
                .syntax_idx
                .and_then(|ix| syntax_spans.get(ix))
                .map(|(_, s)| *s)
                .unwrap_or_default();
            if layer.word_diff
                && let Some(bg) = word_bg
            {
                style.background_color = Some(bg);
            }
            if let Some(is_active) = layer.search {
                let custom_bg = search_spans
                    .iter()
                    .find(|(r, _, _)| r.start <= layer.range.start && layer.range.end <= r.end)
                    .and_then(|(_, bg, _)| *bg);
                style.background_color = Some(custom_bg.unwrap_or_else(|| {
                    if is_active {
                        colors.warning.opacity(0.6)
                    } else {
                        colors.warning.opacity(0.28)
                    }
                }));
            }
            if layer.selected {
                style.background_color = Some(colors.selection);
            }
            (layer.range, style)
        })
        .collect();
    StyledText::new(shared).with_highlights(highlights)
}
