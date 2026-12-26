use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use crate::document::{DiffDocumentFile, merge_line_intervals};
use crate::state::CustomSyntaxHighlighterFn;
use crate::types::DiffSide;
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};
use gpui_kit::component::{Rope, ThemeColor};
use gpui_kit::{HighlightStyle, Hsla, SharedString, StyledText};
use lru::LruCache;

const MAX_CACHED_FILE_HIGHLIGHTERS: usize = 128;
const MAX_HIGHLIGHT_BYTES: usize = 1024 * 1024;

struct CachedFileHighlighter {
    highlighter: Arc<SyntaxHighlighter>,
    hl_theme_ptr: usize,
    content_hash: u64,
    line_ranges: Arc<Vec<Range<usize>>>,
}

pub(crate) struct CachedCustomHighlighter {
    custom_ptr: usize,
    hl_theme_ptr: usize,
    content_hash: u64,
    spans_by_line: Arc<HashMap<usize, LineHighlightSpans>>,
}

pub(crate) type CustomHighlighterCache = Rc<RefCell<LruCache<String, CachedCustomHighlighter>>>;

pub(crate) fn new_custom_highlighter_cache() -> CustomHighlighterCache {
    Rc::new(RefCell::new(LruCache::new(
        std::num::NonZeroUsize::new(MAX_CACHED_FILE_HIGHLIGHTERS).expect("non-zero"),
    )))
}

type LineHighlightSpans = Vec<(Range<usize>, HighlightStyle)>;

/// On-demand per-side syntax highlighter handle queried only for visible rows.
pub(crate) enum PreparedSideHighlighter {
    TreeSitter {
        highlighter: Arc<SyntaxHighlighter>,
        hl_theme: Arc<HighlightTheme>,
        line_ranges: Arc<HashMap<usize, Range<usize>>>,
    },
    Custom {
        spans_by_line: Arc<HashMap<usize, LineHighlightSpans>>,
    },
}

impl PreparedSideHighlighter {
    pub(crate) fn styles_for_line(
        &self,
        line_no: usize,
        text: &str,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        if text.is_empty() {
            return Vec::new();
        }
        match self {
            Self::TreeSitter {
                highlighter,
                hl_theme,
                line_ranges,
            } => {
                let Some(range) = line_ranges.get(&line_no) else {
                    return Vec::new();
                };
                let line_start = range.start;
                let content_len = text.len();
                highlighter
                    .styles(range, hl_theme.as_ref())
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
            }
            Self::Custom { spans_by_line } => {
                spans_by_line.get(&line_no).cloned().unwrap_or_default()
            }
        }
    }
}

pub(crate) struct LazyDiffHighlighters {
    hl_theme: Arc<HighlightTheme>,
    custom_highlighter: Option<CustomSyntaxHighlighterFn>,
    custom_cache: CustomHighlighterCache,
    entries: RefCell<HashMap<(usize, DiffSide), Option<PreparedSideHighlighter>>>,
}

impl LazyDiffHighlighters {
    pub(crate) fn new(
        hl_theme: Arc<HighlightTheme>,
        custom_highlighter: Option<CustomSyntaxHighlighterFn>,
        custom_cache: CustomHighlighterCache,
    ) -> Self {
        Self {
            hl_theme,
            custom_highlighter,
            custom_cache,
            entries: RefCell::new(HashMap::new()),
        }
    }

    pub(crate) fn styles_for_line(
        &self,
        file_ix: usize,
        file: &DiffDocumentFile,
        side: DiffSide,
        line_no: usize,
        text: &str,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        if text.is_empty() {
            return Vec::new();
        }
        let key = (file_ix, side);
        if let Some(entry) = self.entries.borrow().get(&key) {
            return entry
                .as_ref()
                .map(|hl| hl.styles_for_line(line_no, text))
                .unwrap_or_default();
        }
        let built = build_side_highlighter(
            file,
            side,
            &self.hl_theme,
            self.custom_highlighter.as_ref(),
            &self.custom_cache,
        );
        let styles = built
            .as_ref()
            .map(|hl| hl.styles_for_line(line_no, text))
            .unwrap_or_default();
        self.entries.borrow_mut().insert(key, built);
        styles
    }
}

pub(crate) type PreparedDiffHighlighters = Rc<LazyDiffHighlighters>;

/// Creates a lazy highlighter container that builds per-file/side highlighters
/// on demand only for visible rows and reuses cached entries across document
/// revisions and batch appends.
pub(crate) fn prepare_diff_highlighters(
    hl_theme_arc: &Arc<HighlightTheme>,
    custom_highlighter: Option<CustomSyntaxHighlighterFn>,
    custom_cache: CustomHighlighterCache,
) -> PreparedDiffHighlighters {
    Rc::new(LazyDiffHighlighters::new(
        Arc::clone(hl_theme_arc),
        custom_highlighter,
        custom_cache,
    ))
}

fn build_side_highlighter(
    file: &DiffDocumentFile,
    side: DiffSide,
    hl_theme_arc: &Arc<HighlightTheme>,
    custom_highlighter: Option<&CustomSyntaxHighlighterFn>,
    custom_cache: &CustomHighlighterCache,
) -> Option<PreparedSideHighlighter> {
    if file.is_binary || file.is_large || file.collapsed {
        return None;
    }
    let side_lines = file.side_source_lines(side);
    if side_lines.is_empty() {
        return None;
    }
    let total_bytes: usize = side_lines.iter().map(|(_, t)| t.len() + 1).sum();
    if total_bytes > MAX_HIGHLIGHT_BYTES {
        return None;
    }
    let hl_theme_ptr = Arc::as_ptr(hl_theme_arc) as usize;
    let texts: Vec<&str> = side_lines.iter().map(|(_, t)| *t).collect();
    let cache_key = format!("{}:{}", file.path, side.as_str());
    let content_hash = hash_lines(&texts);

    if let Some(custom) = custom_highlighter {
        let custom_ptr = Rc::as_ptr(custom) as *const () as usize;
        if let Some(cached) = custom_cache.borrow_mut().get(&cache_key)
            && cached.custom_ptr == custom_ptr
            && cached.hl_theme_ptr == hl_theme_ptr
            && cached.content_hash == content_hash
        {
            return Some(PreparedSideHighlighter::Custom {
                spans_by_line: Arc::clone(&cached.spans_by_line),
            });
        }
        let lang = file
            .language
            .clone()
            .or_else(|| crate::language::detect_language(Path::new(&file.path)))
            .unwrap_or_default();
        let mut full = String::with_capacity(total_bytes);
        let mut ranges = Vec::with_capacity(texts.len());
        for t in &texts {
            let s = full.len();
            full.push_str(t);
            ranges.push(s..full.len());
            full.push('\n');
        }
        let raw = custom(&lang, &full);
        let mut spans_by_line = HashMap::new();
        for (((line_no, _), r), t) in side_lines.iter().zip(ranges).zip(texts.iter()) {
            let start = r.start;
            let len = t.len();
            let line_spans: Vec<(Range<usize>, HighlightStyle)> = raw
                .iter()
                .filter_map(|(sr, st)| {
                    let lo = sr.start.saturating_sub(start);
                    let hi = sr.end.saturating_sub(start);
                    (sr.start < r.end
                        && sr.end > start
                        && lo < hi
                        && hi <= len
                        && t.is_char_boundary(lo)
                        && t.is_char_boundary(hi))
                    .then_some((lo..hi, *st))
                })
                .collect();
            if !line_spans.is_empty() {
                spans_by_line.insert(*line_no, line_spans);
            }
        }
        let spans_by_line = Arc::new(spans_by_line);
        custom_cache.borrow_mut().put(
            cache_key,
            CachedCustomHighlighter {
                custom_ptr,
                hl_theme_ptr,
                content_hash,
                spans_by_line: Arc::clone(&spans_by_line),
            },
        );
        return (!spans_by_line.is_empty())
            .then_some(PreparedSideHighlighter::Custom { spans_by_line });
    }

    let lang = crate::language::detect_language(Path::new(&file.path))?;
    let (highlighter, ranges) = NATIVE_DIFF_HIGHLIGHTERS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(existing) = cache.get_mut(&cache_key)
            && existing.line_ranges.len() == texts.len()
            && existing.content_hash == content_hash
        {
            existing.hl_theme_ptr = hl_theme_ptr;
            return (
                Arc::clone(&existing.highlighter),
                Arc::clone(&existing.line_ranges),
            );
        }
        let (hl, ranges) = build_highlighter(&lang, &texts);
        let ranges = Arc::new(ranges);
        cache.put(
            cache_key,
            CachedFileHighlighter {
                highlighter: Arc::clone(&hl),
                hl_theme_ptr,
                content_hash,
                line_ranges: Arc::clone(&ranges),
            },
        );
        (hl, ranges)
    });
    let mut line_ranges = HashMap::with_capacity(side_lines.len());
    for ((line_no, _), range) in side_lines.into_iter().zip(ranges.iter().cloned()) {
        line_ranges.insert(line_no, range);
    }
    Some(PreparedSideHighlighter::TreeSitter {
        highlighter,
        hl_theme: Arc::clone(hl_theme_arc),
        line_ranges: Arc::new(line_ranges),
    })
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
#[cfg(test)]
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
                existing.line_ranges = Arc::new(ranges);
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
                    line_ranges: Arc::new(ranges),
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

fn overlay_highlight_style(base: &mut HighlightStyle, next: HighlightStyle) {
    if next.color.is_some() {
        base.color = next.color;
    }
    if next.font_weight.is_some() {
        base.font_weight = next.font_weight;
    }
    if next.font_style.is_some() {
        base.font_style = next.font_style;
    }
    if next.background_color.is_some() {
        base.background_color = next.background_color;
    }
    if next.underline.is_some() {
        base.underline = next.underline;
    }
    if next.strikethrough.is_some() {
        base.strikethrough = next.strikethrough;
    }
    if next.fade_out.is_some() {
        base.fade_out = next.fade_out;
    }
}

pub(crate) fn compute_line_highlights(
    text: &str,
    syntax_spans: &[(Range<usize>, HighlightStyle)],
    word_highlights: &[Range<usize>],
    search_spans: &[(Range<usize>, Option<Hsla>, bool)],
    selection_range: Option<Range<usize>>,
    word_bg: Option<Hsla>,
    colors: &ThemeColor,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if text.is_empty() {
        return Vec::new();
    }
    // Fast path: most visible diff lines have no word-diff, search, or selection overlays.
    if word_highlights.is_empty() && search_spans.is_empty() && selection_range.is_none() {
        return syntax_spans.to_vec();
    }
    let syntax_ranges: Vec<Range<usize>> = syntax_spans.iter().map(|(r, _)| r.clone()).collect();
    let search_for_merge: Vec<(Range<usize>, bool)> = if search_spans.is_empty() {
        Vec::new()
    } else {
        search_spans
            .iter()
            .map(|(r, _, active)| (r.clone(), *active))
            .collect()
    };
    let merged = merge_line_intervals(
        text,
        &syntax_ranges,
        word_highlights,
        &search_for_merge,
        selection_range,
    );
    if merged.is_empty() {
        return Vec::new();
    }
    merged
        .into_iter()
        .map(|layer| {
            let mut style = HighlightStyle::default();
            for (r, syn_style) in syntax_spans {
                if r.start <= layer.range.start && layer.range.end <= r.end {
                    overlay_highlight_style(&mut style, *syn_style);
                }
            }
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
        .collect()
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
    let shared = if text.is_empty() {
        SharedString::from(" ")
    } else {
        SharedString::from(text.to_owned())
    };
    let highlights = compute_line_highlights(
        text,
        syntax_spans,
        word_highlights,
        search_spans,
        selection_range,
        word_bg,
        colors,
    );
    if highlights.is_empty() {
        StyledText::new(shared)
    } else {
        StyledText::new(shared).with_highlights(highlights)
    }
}

/// Maximum total source bytes before disabling Tree-sitter syntax highlighting
/// in the diff viewer to keep rendering responsive on large/generated files.
pub const MAX_SYNTAX_HIGHLIGHT_BYTES: usize = 512 * 1024;

/// Maximum single-line byte length before disabling Tree-sitter syntax highlighting
/// (e.g., minified JS/CSS/JSON bundles).
pub const MAX_SYNTAX_HIGHLIGHT_LINE_BYTES: usize = 2048;

pub fn exceeds_syntax_highlight_limits(text: &str) -> bool {
    text.len() > MAX_SYNTAX_HIGHLIGHT_BYTES
        || text
            .lines()
            .any(|line| line.len() > MAX_SYNTAX_HIGHLIGHT_LINE_BYTES)
}

/// Returns `true` when every parsed file has displayable lines but zero
/// additions and zero deletions (e.g., a pure rename with identical content).
pub fn is_unchanged_two_sided_diff(files: &[crate::document::DiffDocumentFile]) -> bool {
    !files.is_empty()
        && files.iter().all(|file| {
            file.additions() == 0 && file.deletions() == 0 && !file.source_lines().is_empty()
        })
}

pub fn should_bypass_syntax_highlighting(files: &[crate::document::DiffDocumentFile]) -> bool {
    let mut total_bytes = 0usize;
    for file in files {
        for (_, text) in file.source_lines() {
            if text.len() > MAX_SYNTAX_HIGHLIGHT_LINE_BYTES || text.contains("… [truncated ") {
                return true;
            }
            total_bytes = total_bytes.saturating_add(text.len());
            if total_bytes > MAX_SYNTAX_HIGHLIGHT_BYTES {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::DiffDocument;
    use std::cell::Cell;

    #[test]
    fn lazy_highlighters_build_on_demand_and_reuse_custom_cache_across_revisions() {
        let patch = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,1 +1,1 @@
-let a = 1;
+let a = 2;
diff --git a/b.rs b/b.rs
--- a/b.rs
+++ b/b.rs
@@ -1,1 +1,1 @@
-let b = 1;
+let b = 2;
";
        let doc = DiffDocument::from_patch(patch);
        let files = doc.files();
        assert_eq!(files.len(), 2);

        let calls = Rc::new(Cell::new(0usize));
        let calls_ref = Rc::clone(&calls);
        let custom: CustomSyntaxHighlighterFn = Rc::new(move |_lang, text| {
            calls_ref.set(calls_ref.get() + 1);
            if text.len() >= 3 {
                vec![(0..3, HighlightStyle::default())]
            } else {
                Vec::new()
            }
        });
        let theme = Arc::new(HighlightTheme::default_light());
        let custom_cache = new_custom_highlighter_cache();

        // Revision 1: creating the container does no work until a visible line is queried.
        let hl1 = prepare_diff_highlighters(
            &theme,
            Some(Rc::clone(&custom)),
            Rc::clone(&custom_cache),
        );
        assert_eq!(calls.get(), 0);

        // Querying file 0 builds only file 0's Modified side; file 1 stays unparsed.
        let spans = hl1.styles_for_line(0, &files[0], DiffSide::Modified, 1, "let a = 2;");
        assert_eq!(spans.len(), 1);
        assert_eq!(calls.get(), 1);

        // Second query for the same file hits the per-frame entry map.
        let spans_again = hl1.styles_for_line(0, &files[0], DiffSide::Modified, 1, "let a = 2;");
        assert_eq!(spans_again.len(), 1);
        assert_eq!(calls.get(), 1);

        // Revision 2 (simulating a batch append / reorder shifting file_ix to 1):
        // reusing `custom_cache` avoids re-invoking the custom highlighter.
        let hl2 = prepare_diff_highlighters(
            &theme,
            Some(Rc::clone(&custom)),
            Rc::clone(&custom_cache),
        );
        assert_eq!(calls.get(), 1);
        let spans_rev2 = hl2.styles_for_line(1, &files[0], DiffSide::Modified, 1, "let a = 2;");
        assert_eq!(spans_rev2.len(), 1);
        assert_eq!(calls.get(), 1);

        // Querying the previously unvisited file triggers highlighting for the first time.
        let _ = hl2.styles_for_line(0, &files[1], DiffSide::Modified, 1, "let b = 2;");
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn highlighter_cache_capacity_covers_max_multi_file_diff_sides() {
        assert!(MAX_CACHED_FILE_HIGHLIGHTERS >= 64 * 2);
    }
}
