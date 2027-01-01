use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use crate::document::{DiffDocumentFile, merge_line_intervals};
use crate::state::{CustomSyntaxHighlighterFn, NativeDiffState};
use crate::syntax_highlighter::SyntaxHighlighter;
use crate::types::DiffSide;
use gpui_kit::component::ThemeColor;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::{App, Entity, HighlightStyle, Hsla, SharedString, StyledText};
use lru::LruCache;

const MAX_CACHED_FILE_HIGHLIGHTERS: usize = 512;
const MAX_HIGHLIGHT_BYTES: usize = 1024 * 1024;
const HIGHLIGHT_CHUNK_LINES: usize = 128;
const LOCAL_SYNC_FULL_FILE_MAX_LINES: usize = 256;
const LOCAL_SYNC_FULL_FILE_MAX_BYTES: usize = 16 * 1024;
const LOCAL_HIGHLIGHT_LOOKBEHIND_LINES: usize = 32;

pub(crate) async fn run_on_compute_pool<T, F>(
    #[allow(unused_variables)] bg: gpui_kit::BackgroundExecutor,
    task: F,
) -> T
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    #[cfg(all(not(target_family = "wasm"), not(test)))]
    {
        githunk_executor::GithunkExecutor::global()
            .spawn_oneshot(githunk_executor::GithunkExecutorPool::Compute, task)
            .await
            .expect("compute pool task dropped before producing a result")
    }
    #[cfg(any(target_family = "wasm", test))]
    {
        bg.spawn(async move { task() }).await
    }
}

#[cfg(test)]
type LineHighlightSpans = Vec<(Range<usize>, HighlightStyle)>;
type SharedLineSpans = Arc<[(Range<usize>, HighlightStyle)]>;

pub(crate) struct ChunkStyleCache {
    hl_theme_ptr: usize,
    loaded_chunks: Vec<bool>,
    line_spans: Vec<Option<SharedLineSpans>>,
}

impl ChunkStyleCache {
    fn new(line_count: usize, hl_theme_ptr: usize) -> Self {
        let chunk_count = line_count.div_ceil(HIGHLIGHT_CHUNK_LINES);
        Self {
            hl_theme_ptr,
            loaded_chunks: vec![false; chunk_count],
            line_spans: vec![None; line_count],
        }
    }

    fn reset(&mut self, line_count: usize, hl_theme_ptr: usize) {
        let chunk_count = line_count.div_ceil(HIGHLIGHT_CHUNK_LINES);
        self.hl_theme_ptr = hl_theme_ptr;
        self.loaded_chunks.clear();
        self.loaded_chunks.resize(chunk_count, false);
        self.line_spans.clear();
        self.line_spans.resize(line_count, None);
    }
}

struct CachedFileHighlighter {
    highlighter: Arc<SyntaxHighlighter>,
    hl_theme_ptr: usize,
    content_hash: u64,
    line_ranges: Arc<Vec<(usize, Range<usize>)>>,
    line_no_to_idx: Arc<HashMap<usize, usize>>,
    chunk_cache: Rc<RefCell<ChunkStyleCache>>,
}

pub(crate) struct CachedCustomHighlighter {
    custom_ptr: usize,
    hl_theme_ptr: usize,
    content_hash: u64,
    spans_by_line: Arc<HashMap<usize, SharedLineSpans>>,
}

pub(crate) type CustomHighlighterCache = Rc<RefCell<LruCache<String, CachedCustomHighlighter>>>;

pub(crate) fn new_custom_highlighter_cache() -> CustomHighlighterCache {
    Rc::new(RefCell::new(LruCache::new(
        std::num::NonZeroUsize::new(MAX_CACHED_FILE_HIGHLIGHTERS).expect("non-zero"),
    )))
}

fn has_visible_highlight_style(style: &HighlightStyle) -> bool {
    style.color.is_some()
        || style.font_weight.is_some()
        || style.font_style.is_some()
        || style.background_color.is_some()
        || style.underline.is_some()
        || style.strikethrough.is_some()
}

fn populate_chunk_styles(
    highlighter: &SyntaxHighlighter,
    hl_theme: &HighlightTheme,
    line_ranges: &[(usize, Range<usize>)],
    chunk_start_idx: usize,
    chunk_end_idx: usize,
    cache: &mut ChunkStyleCache,
) {
    if chunk_start_idx >= chunk_end_idx {
        return;
    }
    let chunk_byte_start = line_ranges[chunk_start_idx].1.start;
    let chunk_byte_end = line_ranges[chunk_end_idx - 1].1.end;
    if chunk_byte_start >= chunk_byte_end {
        return;
    }
    let raw = highlighter.styles(&(chunk_byte_start..chunk_byte_end), hl_theme);
    let mut span_ix = 0usize;
    for idx in chunk_start_idx..chunk_end_idx {
        let range = &line_ranges[idx].1;
        let line_start = range.start;
        let line_end = range.end;
        if line_start >= line_end {
            cache.line_spans[idx] = None;
            continue;
        }
        while span_ix < raw.len() && raw[span_ix].0.end <= line_start {
            span_ix += 1;
        }
        let mut line_spans: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        let mut j = span_ix;
        while j < raw.len() && raw[j].0.start < line_end {
            let (ref sr, style) = raw[j];
            if has_visible_highlight_style(&style) {
                let start = sr.start.max(line_start) - line_start;
                let end = sr.end.min(line_end) - line_start;
                if start < end {
                    line_spans.push((start..end, style));
                }
            }
            j += 1;
        }
        cache.line_spans[idx] = (!line_spans.is_empty()).then(|| Arc::from(line_spans));
    }
}

fn clip_spans_to_text(spans: SharedLineSpans, text: &str) -> Option<SharedLineSpans> {
    let content_len = text.len();
    if spans.iter().all(|(r, _)| {
        r.end <= content_len && text.is_char_boundary(r.start) && text.is_char_boundary(r.end)
    }) {
        Some(spans)
    } else {
        let filtered: Vec<(Range<usize>, HighlightStyle)> = spans
            .iter()
            .filter_map(|(r, style)| {
                (r.start < r.end
                    && r.end <= content_len
                    && text.is_char_boundary(r.start)
                    && text.is_char_boundary(r.end))
                .then_some((r.clone(), *style))
            })
            .collect();
        (!filtered.is_empty()).then(|| Arc::from(filtered))
    }
}

/// Viewport-local fallback highlighter that colors only the requested 128-line
/// chunk (+32 lines lookbehind) immediately on Frame 1 while a full-file parse
/// runs on `GithunkExecutorPool::Compute`.
pub(crate) struct LocalFallbackHighlighter {
    lang: String,
    hl_theme: Arc<HighlightTheme>,
    full: Arc<String>,
    line_ranges: Arc<Vec<(usize, Range<usize>)>>,
    line_no_to_idx: Arc<HashMap<usize, usize>>,
    loaded_chunks: Vec<bool>,
    line_spans: Vec<Option<SharedLineSpans>>,
    served_indices: HashSet<usize>,
}

impl LocalFallbackHighlighter {
    fn new(
        lang: String,
        hl_theme: Arc<HighlightTheme>,
        full: Arc<String>,
        line_ranges: Arc<Vec<(usize, Range<usize>)>>,
        line_no_to_idx: Arc<HashMap<usize, usize>>,
    ) -> Self {
        let line_count = line_ranges.len();
        let chunk_count = line_count.div_ceil(HIGHLIGHT_CHUNK_LINES);
        Self {
            lang,
            hl_theme,
            full,
            line_ranges,
            line_no_to_idx,
            loaded_chunks: vec![false; chunk_count],
            line_spans: vec![None; line_count],
            served_indices: HashSet::new(),
        }
    }

    fn sync_theme(&mut self, hl_theme: &Arc<HighlightTheme>) {
        if Arc::as_ptr(&self.hl_theme) != Arc::as_ptr(hl_theme) {
            self.hl_theme = Arc::clone(hl_theme);
            self.loaded_chunks.fill(false);
            self.line_spans.fill(None);
            self.served_indices.clear();
        }
    }

    fn styles_for_line(&mut self, line_no: usize, text: &str) -> Option<SharedLineSpans> {
        let &idx = self.line_no_to_idx.get(&line_no)?;
        let chunk_ix = idx / HIGHLIGHT_CHUNK_LINES;
        if !self.loaded_chunks.get(chunk_ix).copied().unwrap_or(true) {
            self.populate_local_chunk(chunk_ix);
            self.loaded_chunks[chunk_ix] = true;
        }
        self.served_indices.insert(idx);
        let spans = self.line_spans.get(idx).and_then(Clone::clone)?;
        clip_spans_to_text(spans, text)
    }

    fn populate_local_chunk(&mut self, chunk_ix: usize) {
        let line_count = self.line_ranges.len();
        let chunk_start = chunk_ix * HIGHLIGHT_CHUNK_LINES;
        let chunk_end = (chunk_start + HIGHLIGHT_CHUNK_LINES).min(line_count);
        if chunk_start >= chunk_end {
            return;
        }
        let window_start = chunk_start.saturating_sub(LOCAL_HIGHLIGHT_LOOKBEHIND_LINES);
        let window_byte_start = self.line_ranges[window_start].1.start;
        let window_byte_end = (self.line_ranges[chunk_end - 1].1.end + 1).min(self.full.len());
        if window_byte_start >= window_byte_end {
            return;
        }
        let window_text = &self.full[window_byte_start..window_byte_end];
        let local_hl = SyntaxHighlighter::new(&self.lang, window_text);
        let query_start = self.line_ranges[chunk_start].1.start - window_byte_start;
        let query_end = self.line_ranges[chunk_end - 1].1.end - window_byte_start;
        if query_start >= query_end {
            return;
        }
        let raw = local_hl.styles(&(query_start..query_end), self.hl_theme.as_ref());
        let mut span_ix = 0usize;
        for idx in chunk_start..chunk_end {
            let range = &self.line_ranges[idx].1;
            let line_start = range.start - window_byte_start;
            let line_end = range.end - window_byte_start;
            if line_start >= line_end {
                self.line_spans[idx] = None;
                continue;
            }
            while span_ix < raw.len() && raw[span_ix].0.end <= line_start {
                span_ix += 1;
            }
            let mut line_spans: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
            let mut j = span_ix;
            while j < raw.len() && raw[j].0.start < line_end {
                let (ref sr, style) = raw[j];
                if has_visible_highlight_style(&style) {
                    let start = sr.start.max(line_start) - line_start;
                    let end = sr.end.min(line_end) - line_start;
                    if start < end {
                        line_spans.push((start..end, style));
                    }
                }
                j += 1;
            }
            self.line_spans[idx] = (!line_spans.is_empty()).then(|| Arc::from(line_spans));
        }
    }

    fn differs_from_full(
        &self,
        full_hl: &SyntaxHighlighter,
        full_chunk_cache: &mut ChunkStyleCache,
    ) -> bool {
        for &idx in &self.served_indices {
            let chunk_ix = idx / HIGHLIGHT_CHUNK_LINES;
            if !full_chunk_cache
                .loaded_chunks
                .get(chunk_ix)
                .copied()
                .unwrap_or(true)
            {
                let chunk_start = chunk_ix * HIGHLIGHT_CHUNK_LINES;
                let chunk_end = (chunk_start + HIGHLIGHT_CHUNK_LINES).min(self.line_ranges.len());
                populate_chunk_styles(
                    full_hl,
                    self.hl_theme.as_ref(),
                    self.line_ranges.as_slice(),
                    chunk_start,
                    chunk_end,
                    full_chunk_cache,
                );
                full_chunk_cache.loaded_chunks[chunk_ix] = true;
            }
            if self.line_spans[idx].as_deref() != full_chunk_cache.line_spans[idx].as_deref() {
                return true;
            }
        }
        false
    }
}

/// On-demand per-side syntax highlighter handle queried only for visible rows.
pub(crate) enum PreparedSideHighlighter {
    Syntax {
        highlighter: Arc<SyntaxHighlighter>,
        hl_theme: Arc<HighlightTheme>,
        line_ranges: Arc<Vec<(usize, Range<usize>)>>,
        line_no_to_idx: Arc<HashMap<usize, usize>>,
        chunk_cache: Rc<RefCell<ChunkStyleCache>>,
    },
    LocalFallback(Rc<RefCell<LocalFallbackHighlighter>>),
    Custom {
        spans_by_line: Arc<HashMap<usize, SharedLineSpans>>,
    },
}

impl PreparedSideHighlighter {
    pub(crate) fn styles_for_line(&self, line_no: usize, text: &str) -> Option<SharedLineSpans> {
        if text.is_empty() {
            return None;
        }
        match self {
            Self::Syntax {
                highlighter,
                hl_theme,
                line_ranges,
                line_no_to_idx,
                chunk_cache,
            } => {
                let &idx = line_no_to_idx.get(&line_no)?;
                let chunk_ix = idx / HIGHLIGHT_CHUNK_LINES;
                let hl_theme_ptr = Arc::as_ptr(hl_theme) as usize;
                let mut cache = chunk_cache.borrow_mut();
                if cache.hl_theme_ptr != hl_theme_ptr {
                    cache.reset(line_ranges.len(), hl_theme_ptr);
                }
                if !cache.loaded_chunks.get(chunk_ix).copied().unwrap_or(true) {
                    let chunk_start = chunk_ix * HIGHLIGHT_CHUNK_LINES;
                    let chunk_end = (chunk_start + HIGHLIGHT_CHUNK_LINES).min(line_ranges.len());
                    populate_chunk_styles(
                        highlighter.as_ref(),
                        hl_theme.as_ref(),
                        line_ranges.as_slice(),
                        chunk_start,
                        chunk_end,
                        &mut cache,
                    );
                    cache.loaded_chunks[chunk_ix] = true;
                }
                let spans = cache.line_spans.get(idx).and_then(Clone::clone)?;
                clip_spans_to_text(spans, text)
            }
            Self::LocalFallback(local) => local.borrow_mut().styles_for_line(line_no, text),
            Self::Custom { spans_by_line } => spans_by_line.get(&line_no).cloned(),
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
    ) -> Option<SharedLineSpans> {
        if text.is_empty() {
            return None;
        }
        let key = (file_ix, side);
        if let Some(entry) = self.entries.borrow().get(&key) {
            return entry
                .as_ref()
                .and_then(|hl| hl.styles_for_line(line_no, text));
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
            .and_then(|hl| hl.styles_for_line(line_no, text));
        self.entries.borrow_mut().insert(key, built);
        styles
    }

    /// Non-blocking variant for UI rendering: serves cached syntax highlights
    /// immediately; small files parse synchronously in `< 1ms`; large files
    /// color the visible 128-line chunk immediately via `LocalFallbackHighlighter`
    /// while dispatching a deduplicated full-file parse to
    /// `GithunkExecutorPool::Compute`. When the full parse finishes, `state` is
    /// only notified if any already-rendered line changed (e.g., an upstream
    /// multi-line comment or string).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn styles_for_line_async(
        &self,
        file_ix: usize,
        file: &DiffDocumentFile,
        side: DiffSide,
        line_no: usize,
        text: &str,
        state: &Entity<NativeDiffState>,
        cx: &mut App,
    ) -> Option<SharedLineSpans> {
        if text.is_empty() {
            return None;
        }
        let key = (file_ix, side);
        if let Some(entry) = self.entries.borrow().get(&key) {
            return entry
                .as_ref()
                .and_then(|hl| hl.styles_for_line(line_no, text));
        }
        if self.custom_highlighter.is_some() {
            return self.styles_for_line(file_ix, file, side, line_no, text);
        }
        if file.collapsed {
            return None;
        }
        if file.is_binary || file.is_large {
            self.entries.borrow_mut().insert(key, None);
            return None;
        }
        let side_lines = file.side_source_lines(side);
        if side_lines.is_empty() {
            self.entries.borrow_mut().insert(key, None);
            return None;
        }
        let total_bytes: usize = side_lines.iter().map(|(_, t)| t.len() + 1).sum();
        let texts: Vec<&str> = side_lines.iter().map(|(_, t)| *t).collect();
        if exceeds_side_highlight_limits(&texts, total_bytes) {
            self.entries.borrow_mut().insert(key, None);
            return None;
        }
        let Some(lang) = file
            .language
            .clone()
            .or_else(|| crate::language::detect_language(Path::new(&file.path)))
        else {
            self.entries.borrow_mut().insert(key, None);
            return None;
        };
        let hl_theme_ptr = Arc::as_ptr(&self.hl_theme) as usize;
        let cache_key = format!("{}:{}", file.path, side.as_str());
        let content_hash = hash_side_lines(&side_lines);

        let cached_hit = NATIVE_DIFF_HIGHLIGHTERS.with(|cache| {
            let mut cache = cache.borrow_mut();
            let existing = cache.get_mut(&cache_key)?;
            if existing.line_ranges.len() != texts.len() || existing.content_hash != content_hash {
                return None;
            }
            if existing.hl_theme_ptr != hl_theme_ptr {
                existing.hl_theme_ptr = hl_theme_ptr;
                existing
                    .chunk_cache
                    .borrow_mut()
                    .reset(existing.line_ranges.len(), hl_theme_ptr);
            }
            Some((
                Arc::clone(&existing.highlighter),
                Arc::clone(&existing.line_ranges),
                Arc::clone(&existing.line_no_to_idx),
                Rc::clone(&existing.chunk_cache),
            ))
        });
        if let Some((highlighter, line_ranges, line_no_to_idx, chunk_cache)) = cached_hit {
            let built = PreparedSideHighlighter::Syntax {
                highlighter,
                hl_theme: Arc::clone(&self.hl_theme),
                line_ranges,
                line_no_to_idx,
                chunk_cache,
            };
            let styles = built.styles_for_line(line_no, text);
            self.entries.borrow_mut().insert(key, Some(built));
            return styles;
        }

        // Small files parse synchronously in < 1ms: cache directly with zero flash
        // and zero background task overhead.
        if side_lines.len() <= LOCAL_SYNC_FULL_FILE_MAX_LINES
            && total_bytes <= LOCAL_SYNC_FULL_FILE_MAX_BYTES
        {
            let PreparedHighlightSource {
                full,
                numbered_ranges,
                line_no_to_idx,
            } = prepare_highlight_source(&side_lines);
            let highlighter = Arc::new(SyntaxHighlighter::new(&lang, &full));
            let line_ranges = Arc::new(numbered_ranges);
            let line_no_to_idx = Arc::new(line_no_to_idx);
            let chunk_cache = Rc::new(RefCell::new(ChunkStyleCache::new(
                line_ranges.len(),
                hl_theme_ptr,
            )));
            NATIVE_DIFF_HIGHLIGHTERS.with(|cache| {
                cache.borrow_mut().put(
                    cache_key,
                    CachedFileHighlighter {
                        highlighter: Arc::clone(&highlighter),
                        hl_theme_ptr,
                        content_hash,
                        line_ranges: Arc::clone(&line_ranges),
                        line_no_to_idx: Arc::clone(&line_no_to_idx),
                        chunk_cache: Rc::clone(&chunk_cache),
                    },
                );
            });
            let built = PreparedSideHighlighter::Syntax {
                highlighter,
                hl_theme: Arc::clone(&self.hl_theme),
                line_ranges,
                line_no_to_idx,
                chunk_cache,
            };
            let styles = built.styles_for_line(line_no, text);
            self.entries.borrow_mut().insert(key, Some(built));
            return styles;
        }

        // Reuse an in-flight viewport-local fallback if a background full-file
        // parse is already running for this exact file/side content, and register
        // this entity so it also receives completion invalidation.
        let state_weak = state.downgrade();
        let existing_local = IN_FLIGHT_LOCAL_FALLBACKS.with(|in_flight| {
            let mut map = in_flight.borrow_mut();
            let entry = map.get_mut(&(cache_key.clone(), content_hash))?;
            if !entry.subscribers.iter().any(|s| s == &state_weak) {
                entry.subscribers.push(state_weak.clone());
            }
            Some(Rc::clone(&entry.local))
        });
        if let Some(local) = existing_local {
            local.borrow_mut().sync_theme(&self.hl_theme);
            let styles = local.borrow_mut().styles_for_line(line_no, text);
            self.entries
                .borrow_mut()
                .insert(key, Some(PreparedSideHighlighter::LocalFallback(local)));
            return styles;
        }

        let PreparedHighlightSource {
            full,
            numbered_ranges,
            line_no_to_idx,
        } = prepare_highlight_source(&side_lines);
        let full = Arc::new(full);
        let line_ranges = Arc::new(numbered_ranges);
        let line_no_to_idx = Arc::new(line_no_to_idx);
        let local = Rc::new(RefCell::new(LocalFallbackHighlighter::new(
            lang.clone(),
            Arc::clone(&self.hl_theme),
            Arc::clone(&full),
            Arc::clone(&line_ranges),
            Arc::clone(&line_no_to_idx),
        )));
        IN_FLIGHT_LOCAL_FALLBACKS.with(|in_flight| {
            in_flight.borrow_mut().insert(
                (cache_key.clone(), content_hash),
                InFlightLocalHighlight {
                    local: Rc::clone(&local),
                    subscribers: vec![state_weak],
                },
            );
        });
        let styles = local.borrow_mut().styles_for_line(line_no, text);
        self.entries.borrow_mut().insert(
            key,
            Some(PreparedSideHighlighter::LocalFallback(Rc::clone(&local))),
        );

        let bg = cx.background_executor().clone();
        let bg_full = Arc::clone(&full);
        let local_for_compare = Rc::clone(&local);
        cx.spawn(async move |cx| {
            let hl = run_on_compute_pool(bg, move || {
                Arc::new(SyntaxHighlighter::new(&lang, &bg_full))
            })
            .await;
            cx.update(|cx| {
                let local_guard = local_for_compare.borrow();
                let effective_theme_ptr = Arc::as_ptr(&local_guard.hl_theme) as usize;
                let mut chunk_cache = ChunkStyleCache::new(line_ranges.len(), effective_theme_ptr);
                let needs_repaint = local_guard.differs_from_full(hl.as_ref(), &mut chunk_cache);
                drop(local_guard);
                let chunk_cache = Rc::new(RefCell::new(chunk_cache));
                NATIVE_DIFF_HIGHLIGHTERS.with(|cache| {
                    cache.borrow_mut().put(
                        cache_key.clone(),
                        CachedFileHighlighter {
                            highlighter: hl,
                            hl_theme_ptr: effective_theme_ptr,
                            content_hash,
                            line_ranges,
                            line_no_to_idx,
                            chunk_cache,
                        },
                    );
                });
                let subscribers = IN_FLIGHT_LOCAL_FALLBACKS.with(|in_flight| {
                    in_flight
                        .borrow_mut()
                        .remove(&(cache_key, content_hash))
                        .map(|entry| entry.subscribers)
                        .unwrap_or_default()
                });
                for subscriber in subscribers {
                    let _ = subscriber.update(cx, |state, cx| {
                        if needs_repaint {
                            state.invalidate_prepared_highlighters(cx);
                        } else {
                            state.clear_prepared_highlighters_quiet();
                        }
                    });
                }
            });
        })
        .detach();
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

fn exceeds_side_highlight_limits(lines: &[&str], total_bytes: usize) -> bool {
    if total_bytes > MAX_HIGHLIGHT_BYTES {
        return true;
    }
    // Individual lines exceeding `MAX_SYNTAX_HIGHLIGHT_LINE_BYTES` are already
    // skipped safely inside `SyntaxHighlighter::parse_spans`. Only disable the
    // whole file when it looks like a minified bundle (high average line length).
    total_bytes > 4096 && (total_bytes / lines.len().max(1)) > 512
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
    let texts: Vec<&str> = side_lines.iter().map(|(_, t)| *t).collect();
    if exceeds_side_highlight_limits(&texts, total_bytes) {
        return None;
    }
    let hl_theme_ptr = Arc::as_ptr(hl_theme_arc) as usize;
    let cache_key = format!("{}:{}", file.path, side.as_str());
    let content_hash = hash_side_lines(&side_lines);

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
        let mut raw = custom(&lang, &full);
        if raw.windows(2).any(|w| w[0].0.start > w[1].0.start) {
            raw.sort_by_key(|(r, _)| (r.start, r.end));
        }
        let mut spans_by_line = HashMap::new();
        let mut span_ix = 0usize;
        for (((line_no, _), r), t) in side_lines.iter().zip(ranges).zip(texts.iter()) {
            let start = r.start;
            let end = r.end;
            let len = t.len();
            if len == 0 {
                continue;
            }
            while span_ix < raw.len() && raw[span_ix].0.end <= start {
                span_ix += 1;
            }
            let mut line_spans: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
            let mut j = span_ix;
            while j < raw.len() && raw[j].0.start < end {
                let (ref sr, st) = raw[j];
                if sr.end > start {
                    let lo = sr.start.saturating_sub(start);
                    let hi = sr.end.saturating_sub(start).min(len);
                    if lo < hi && t.is_char_boundary(lo) && t.is_char_boundary(hi) {
                        line_spans.push((lo..hi, st));
                    }
                }
                j += 1;
            }
            if !line_spans.is_empty() {
                spans_by_line.insert(*line_no, Arc::from(line_spans));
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

    let lang = file
        .language
        .clone()
        .or_else(|| crate::language::detect_language(Path::new(&file.path)))?;
    let (highlighter, line_ranges, line_no_to_idx, chunk_cache) =
        NATIVE_DIFF_HIGHLIGHTERS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if let Some(existing) = cache.get_mut(&cache_key)
                && existing.line_ranges.len() == texts.len()
                && existing.content_hash == content_hash
            {
                if existing.hl_theme_ptr != hl_theme_ptr {
                    existing.hl_theme_ptr = hl_theme_ptr;
                    existing
                        .chunk_cache
                        .borrow_mut()
                        .reset(existing.line_ranges.len(), hl_theme_ptr);
                }
                return (
                    Arc::clone(&existing.highlighter),
                    Arc::clone(&existing.line_ranges),
                    Arc::clone(&existing.line_no_to_idx),
                    Rc::clone(&existing.chunk_cache),
                );
            }
            let (hl, ranges) = build_highlighter(&lang, &texts);
            let mut numbered_ranges = Vec::with_capacity(side_lines.len());
            let mut line_no_to_idx = HashMap::with_capacity(side_lines.len());
            for (idx, ((line_no, _), range)) in side_lines.iter().zip(ranges).enumerate() {
                numbered_ranges.push((*line_no, range));
                line_no_to_idx.insert(*line_no, idx);
            }
            let line_ranges = Arc::new(numbered_ranges);
            let line_no_to_idx = Arc::new(line_no_to_idx);
            let chunk_cache = Rc::new(RefCell::new(ChunkStyleCache::new(
                line_ranges.len(),
                hl_theme_ptr,
            )));
            cache.put(
                cache_key,
                CachedFileHighlighter {
                    highlighter: Arc::clone(&hl),
                    hl_theme_ptr,
                    content_hash,
                    line_ranges: Arc::clone(&line_ranges),
                    line_no_to_idx: Arc::clone(&line_no_to_idx),
                    chunk_cache: Rc::clone(&chunk_cache),
                },
            );
            (hl, line_ranges, line_no_to_idx, chunk_cache)
        });
    Some(PreparedSideHighlighter::Syntax {
        highlighter,
        hl_theme: Arc::clone(hl_theme_arc),
        line_ranges,
        line_no_to_idx,
        chunk_cache,
    })
}

fn hash_side_lines(lines: &[(usize, &str)]) -> u64 {
    let mut hasher = DefaultHasher::new();
    lines.len().hash(&mut hasher);
    for (line_no, line) in lines {
        line_no.hash(&mut hasher);
        line.hash(&mut hasher);
        0u8.hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
fn hash_lines(lines: &[&str]) -> u64 {
    let mut hasher = DefaultHasher::new();
    lines.len().hash(&mut hasher);
    for line in lines {
        line.hash(&mut hasher);
        0u8.hash(&mut hasher);
    }
    hasher.finish()
}

type SharedLocalFallback = Rc<RefCell<LocalFallbackHighlighter>>;

struct InFlightLocalHighlight {
    local: SharedLocalFallback,
    subscribers: Vec<gpui_kit::WeakEntity<NativeDiffState>>,
}

thread_local! {
    static NATIVE_DIFF_HIGHLIGHTERS: RefCell<LruCache<String, CachedFileHighlighter>> = RefCell::new(
        LruCache::new(std::num::NonZeroUsize::new(MAX_CACHED_FILE_HIGHLIGHTERS).expect("non-zero"))
    );
    static IN_FLIGHT_LOCAL_FALLBACKS: RefCell<HashMap<(String, u64), InFlightLocalHighlight>> =
        RefCell::new(HashMap::new());
}

pub fn clear_native_diff_highlight_cache() {
    NATIVE_DIFF_HIGHLIGHTERS.with(|cache| {
        cache.borrow_mut().clear();
    });
    IN_FLIGHT_LOCAL_FALLBACKS.with(|in_flight| {
        in_flight.borrow_mut().clear();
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
) -> Vec<LineHighlightSpans> {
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
                if existing.hl_theme_ptr != hl_theme_ptr {
                    existing.hl_theme_ptr = hl_theme_ptr;
                    existing
                        .chunk_cache
                        .borrow_mut()
                        .reset(existing.line_ranges.len(), hl_theme_ptr);
                }
                existing
            } else {
                let (hl, ranges) = build_highlighter(&lang, lines);
                let numbered: Vec<(usize, Range<usize>)> = ranges
                    .into_iter()
                    .enumerate()
                    .map(|(i, r)| (i + 1, r))
                    .collect();
                let line_no_to_idx: HashMap<usize, usize> =
                    (0..numbered.len()).map(|i| (i + 1, i)).collect();
                existing.highlighter = hl;
                existing.hl_theme_ptr = hl_theme_ptr;
                existing.content_hash = content_hash;
                existing.line_ranges = Arc::new(numbered);
                existing.line_no_to_idx = Arc::new(line_no_to_idx);
                existing
                    .chunk_cache
                    .borrow_mut()
                    .reset(existing.line_ranges.len(), hl_theme_ptr);
                existing
            }
        } else {
            let (hl, ranges) = build_highlighter(&lang, lines);
            let numbered: Vec<(usize, Range<usize>)> = ranges
                .into_iter()
                .enumerate()
                .map(|(i, r)| (i + 1, r))
                .collect();
            let line_no_to_idx: HashMap<usize, usize> =
                (0..numbered.len()).map(|i| (i + 1, i)).collect();
            let chunk_cache = Rc::new(RefCell::new(ChunkStyleCache::new(
                numbered.len(),
                hl_theme_ptr,
            )));
            cache.put(
                cache_key.to_owned(),
                CachedFileHighlighter {
                    highlighter: hl,
                    hl_theme_ptr,
                    content_hash,
                    line_ranges: Arc::new(numbered),
                    line_no_to_idx: Arc::new(line_no_to_idx),
                    chunk_cache,
                },
            );
            cache.get_mut(cache_key).expect("just inserted")
        };

        entry
            .line_ranges
            .iter()
            .zip(lines.iter())
            .map(|((_, range), text)| {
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

struct PreparedHighlightSource {
    full: String,
    numbered_ranges: Vec<(usize, Range<usize>)>,
    line_no_to_idx: HashMap<usize, usize>,
}

fn prepare_highlight_source(side_lines: &[(usize, &str)]) -> PreparedHighlightSource {
    let total_bytes: usize = side_lines.iter().map(|(_, l)| l.len() + 1).sum();
    let mut full = String::with_capacity(total_bytes);
    let mut numbered_ranges = Vec::with_capacity(side_lines.len());
    let mut line_no_to_idx = HashMap::with_capacity(side_lines.len());
    for (idx, (line_no, line)) in side_lines.iter().enumerate() {
        let start = full.len();
        full.push_str(line);
        let end = full.len();
        full.push('\n');
        numbered_ranges.push((*line_no, start..end));
        line_no_to_idx.insert(*line_no, idx);
    }
    PreparedHighlightSource {
        full,
        numbered_ranges,
        line_no_to_idx,
    }
}

fn build_highlighter(lang: &str, lines: &[&str]) -> (Arc<SyntaxHighlighter>, Vec<Range<usize>>) {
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
    let hl = SyntaxHighlighter::new(lang, &full);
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
    shared_text: SharedString,
    syntax_spans: &[(Range<usize>, HighlightStyle)],
    word_highlights: &[Range<usize>],
    search_spans: &[(Range<usize>, Option<Hsla>, bool)],
    selection_range: Option<Range<usize>>,
    word_bg: Option<Hsla>,
    colors: &ThemeColor,
) -> StyledText {
    let text = shared_text.as_ref();
    let highlights = compute_line_highlights(
        text,
        syntax_spans,
        word_highlights,
        search_spans,
        selection_range,
        word_bg,
        colors,
    );
    let display = if text.is_empty() {
        SharedString::from(" ")
    } else {
        shared_text
    };
    if highlights.is_empty() {
        StyledText::new(display)
    } else {
        StyledText::new(display).with_highlights(highlights)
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
    use gpui_kit::AppContext;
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
        let hl1 =
            prepare_diff_highlighters(&theme, Some(Rc::clone(&custom)), Rc::clone(&custom_cache));
        assert_eq!(calls.get(), 0);

        // Querying file 0 builds only file 0's Modified side; file 1 stays unparsed.
        let spans = hl1
            .styles_for_line(0, &files[0], DiffSide::Modified, 1, "let a = 2;")
            .expect("spans");
        assert_eq!(spans.len(), 1);
        assert_eq!(calls.get(), 1);

        // Second query for the same file hits the per-frame entry map.
        let spans_again = hl1
            .styles_for_line(0, &files[0], DiffSide::Modified, 1, "let a = 2;")
            .expect("spans_again");
        assert_eq!(spans_again.len(), 1);
        assert_eq!(calls.get(), 1);

        // Revision 2 (simulating a batch append / reorder shifting file_ix to 1):
        // reusing `custom_cache` avoids re-invoking the custom highlighter.
        let hl2 =
            prepare_diff_highlighters(&theme, Some(Rc::clone(&custom)), Rc::clone(&custom_cache));
        assert_eq!(calls.get(), 1);
        let spans_rev2 = hl2
            .styles_for_line(1, &files[0], DiffSide::Modified, 1, "let a = 2;")
            .expect("spans_rev2");
        assert_eq!(spans_rev2.len(), 1);
        assert_eq!(calls.get(), 1);

        // Querying the previously unvisited file triggers highlighting for the first time.
        let _ = hl2.styles_for_line(0, &files[1], DiffSide::Modified, 1, "let b = 2;");
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn highlighter_cache_capacity_covers_max_multi_file_diff_sides() {
        const {
            assert!(MAX_CACHED_FILE_HIGHLIGHTERS >= 64 * 2);
        }
    }

    #[test]
    fn chunked_highlighter_caches_styles_for_large_3500_line_file_and_js_variants() {
        let theme = Arc::new(HighlightTheme::default_light());
        let custom_cache = new_custom_highlighter_cache();
        let hl = prepare_diff_highlighters(&theme, None, custom_cache);

        // Build a 3,500-line Rust file (~100 KB) and ensure chunk caching highlights lines.
        let mut patch = String::from(
            "diff --git a/big.rs b/big.rs\n--- a/big.rs\n+++ a/big.rs\n@@ -1,3500 +1,3500 @@\n",
        );
        for i in 1..=3500 {
            patch.push_str(&format!(" let val_{i}: usize = {i};\n"));
        }
        let doc = DiffDocument::from_patch(&patch);
        let file = &doc.files()[0];
        let s1 = hl.styles_for_line(0, file, DiffSide::Modified, 1, "let val_1: usize = 1;");
        assert!(s1.is_some_and(|s| !s.is_empty()));
        let s2 = hl.styles_for_line(
            0,
            file,
            DiffSide::Modified,
            100,
            "let val_100: usize = 100;",
        );
        assert!(s2.is_some_and(|s| !s.is_empty()));
        let s_far = hl.styles_for_line(
            0,
            file,
            DiffSide::Modified,
            3400,
            "let val_3400: usize = 3400;",
        );
        assert!(s_far.is_some_and(|s| !s.is_empty()));

        // Verify .jsx, .tsx, .mjs, .cjs all produce highlight spans.
        for (ext, line) in [
            (
                "jsx",
                "export const A = () => <div className=\"x\">hi</div>;",
            ),
            (
                "tsx",
                "export const A = ({ id }: { id: string }) => <div id={id} />;",
            ),
            ("mjs", "export const greet = (name) => `hi ${name}`;"),
            ("cjs", "module.exports = { answer: 42 };"),
        ] {
            let p = format!(
                "diff --git a/a.{ext} b/a.{ext}\n--- a/a.{ext}\n+++ a/a.{ext}\n@@ -1,1 +1,1 @@\n+{line}\n"
            );
            let d = DiffDocument::from_patch(&p);
            let spans =
                hl.styles_for_line(1 + ext.len(), &d.files()[0], DiffSide::Modified, 1, line);
            assert!(
                spans.is_some_and(|s| !s.is_empty()),
                "expected syntax highlights for .{ext}"
            );
        }
    }

    #[gpui_kit::test]
    fn local_highlighter_colors_first_frame_immediately_and_refines_silently(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        clear_native_diff_highlight_cache();
        let total_lines = LOCAL_SYNC_FULL_FILE_MAX_LINES + 144;
        let mut patch = format!(
            "diff --git a/local_silent.rs b/local_silent.rs\n--- a/local_silent.rs\n+++ a/local_silent.rs\n@@ -1,{total_lines} +1,{total_lines} @@\n"
        );
        for i in 1..=total_lines {
            patch.push_str(&format!(" let val_{i}: usize = {i};\n"));
        }
        let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx));
        let notifications = Rc::new(Cell::new(0usize));
        let notifications_ref = Rc::clone(&notifications);
        let _sub = cx.update(|cx| {
            cx.observe(&state, move |_, _| {
                notifications_ref.set(notifications_ref.get() + 1);
            })
        });
        let theme = Arc::new(HighlightTheme::default_light());
        let target_line = total_lines - 10;
        let target_text = format!("let val_{target_line}: usize = {target_line};");
        let first_pass = cx.update(|cx| {
            let file = state.read(cx).files()[0].clone();
            let hl = state.read(cx).prepared_highlighters(&theme);
            hl.styles_for_line_async(
                0,
                &file,
                DiffSide::Modified,
                target_line,
                &target_text,
                &state,
                cx,
            )
        });
        assert!(
            first_pass.as_ref().is_some_and(|spans| !spans.is_empty()),
            "large file must be colored immediately on frame 1 via viewport-local fallback"
        );

        cx.run_until_parked();

        assert_eq!(
            notifications.get(),
            0,
            "background full-file parse must not trigger a repaint when local spans already match"
        );
        let second_pass = cx.update(|cx| {
            let file = state.read(cx).files()[0].clone();
            let hl = state.read(cx).prepared_highlighters(&theme);
            hl.styles_for_line_async(
                0,
                &file,
                DiffSide::Modified,
                target_line,
                &target_text,
                &state,
                cx,
            )
        });
        assert_eq!(first_pass.as_deref(), second_pass.as_deref());
    }

    #[gpui_kit::test]
    fn local_highlighter_corrects_visible_line_when_upstream_multiline_comment_differs(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        clear_native_diff_highlight_cache();
        let total_lines = LOCAL_SYNC_FULL_FILE_MAX_LINES + 144;
        let mut patch = format!(
            "diff --git a/local_comment.rs b/local_comment.rs\n--- a/local_comment.rs\n+++ a/local_comment.rs\n@@ -1,{total_lines} +1,{total_lines} @@\n"
        );
        patch.push_str(" /* open multiline comment far above viewport\n");
        for i in 2..total_lines {
            patch.push_str(&format!(" let inside_comment_{i}: usize = {i};\n"));
        }
        patch.push_str(" */\n");
        let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx));
        let notifications = Rc::new(Cell::new(0usize));
        let notifications_ref = Rc::clone(&notifications);
        let _sub = cx.update(|cx| {
            cx.observe(&state, move |_, _| {
                notifications_ref.set(notifications_ref.get() + 1);
            })
        });
        let theme = Arc::new(HighlightTheme::default_light());
        let target_line = total_lines - 10;
        let target_text = format!("let inside_comment_{target_line}: usize = {target_line};");
        let first_pass = cx.update(|cx| {
            let file = state.read(cx).files()[0].clone();
            let hl = state.read(cx).prepared_highlighters(&theme);
            hl.styles_for_line_async(
                0,
                &file,
                DiffSide::Modified,
                target_line,
                &target_text,
                &state,
                cx,
            )
        });
        assert!(first_pass.as_ref().is_some_and(|spans| !spans.is_empty()));

        cx.run_until_parked();

        assert_eq!(
            notifications.get(),
            1,
            "background full-file parse must notify once when an upstream multi-line comment changes a rendered line"
        );
        let second_pass = cx.update(|cx| {
            let file = state.read(cx).files()[0].clone();
            let hl = state.read(cx).prepared_highlighters(&theme);
            hl.styles_for_line_async(
                0,
                &file,
                DiffSide::Modified,
                target_line,
                &target_text,
                &state,
                cx,
            )
        });
        assert_ne!(
            first_pass.as_deref(),
            second_pass.as_deref(),
            "full-file parse must replace provisional code spans with comment spans"
        );
    }

    #[test]
    fn long_single_line_in_normal_file_still_highlights_while_minified_bundle_skips() {
        let theme = Arc::new(HighlightTheme::default_light());
        let custom_cache = new_custom_highlighter_cache();
        let hl = prepare_diff_highlighters(&theme, None, custom_cache);

        // Normal multi-line Rust file containing one 3000-byte string literal line:
        // average line length is well below 512 bytes, so normal lines must still highlight.
        let long_str = "x".repeat(3000);
        let mut patch = String::from(
            "diff --git a/with_long_line.rs b/with_long_line.rs\n--- a/with_long_line.rs\n+++ a/with_long_line.rs\n@@ -1,31 +1,31 @@\n",
        );
        for i in 1..=30 {
            patch.push_str(&format!(" let normal_{i}: usize = {i};\n"));
        }
        patch.push_str(&format!(" let big = \"{long_str}\";\n"));
        let doc = DiffDocument::from_patch(&patch);
        let file = &doc.files()[0];
        let spans = hl.styles_for_line(0, file, DiffSide::Modified, 1, "let normal_1: usize = 1;");
        assert!(
            spans.is_some_and(|s| !s.is_empty()),
            "a single long line must not disable highlighting for the whole file"
        );

        // Minified JS bundle (1 line of 8000 bytes): average line length > 512, must skip.
        let minified = format!("const a={};", "1+".repeat(4000));
        let min_patch = format!(
            "diff --git a/bundle.js b/bundle.js\n--- a/bundle.js\n+++ a/bundle.js\n@@ -1,1 +1,1 @@\n+{minified}\n"
        );
        let min_doc = DiffDocument::from_patch(&min_patch);
        let min_file = &min_doc.files()[0];
        let min_spans = hl.styles_for_line(1, min_file, DiffSide::Modified, 1, &minified);
        assert!(
            min_spans.is_none(),
            "minified bundle exceeding average line length threshold should skip highlighting"
        );
    }

    #[test]
    fn explicit_file_language_override_highlights_extensionless_file() {
        let theme = Arc::new(HighlightTheme::default_light());
        let custom_cache = new_custom_highlighter_cache();
        let hl = prepare_diff_highlighters(&theme, None, custom_cache);

        let patch = "\
diff --git a/scripts/run_task b/scripts/run_task
--- a/scripts/run_task
+++ b/scripts/run_task
@@ -1,1 +1,1 @@
-let x = 1;
+let x = 2;
";
        let doc = DiffDocument::from_patch(patch);
        let mut file = doc.files()[0].clone();
        // Without language override, extensionless path has no detected language.
        assert!(
            hl.styles_for_line(0, &file, DiffSide::Modified, 1, "let x = 2;")
                .is_none()
        );

        // With explicit `file.language = Some("rust")`, highlighting must activate.
        file.language = Some("rust".to_string());
        let spans = hl.styles_for_line(1, &file, DiffSide::Modified, 1, "let x = 2;");
        assert!(
            spans.is_some_and(|s| !s.is_empty()),
            "explicit file.language override must be respected for extensionless files"
        );
    }
}
