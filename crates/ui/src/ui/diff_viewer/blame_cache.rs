use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::{App, SharedString};

use super::blame::format_blame_date;

/// Small files (<= 16 KiB) are parsed synchronously so frame 1 is already
/// syntax-colored with sub-millisecond cost; larger files up to 1 MiB are
/// parsed on `GithunkExecutorPool::Compute` and redraw once ready.
const BLAME_SYNC_HIGHLIGHT_MAX_BYTES: usize = 16 * 1024;
const BLAME_MAX_HIGHLIGHT_BYTES: usize = 1024 * 1024;

static BLAME_CACHE_GENERATION: AtomicU64 = AtomicU64::new(1);

pub(super) struct PreparedBlameRow {
    pub(super) prev_same: bool,
    pub(super) recency: f32,
    pub(super) date: SharedString,
    pub(super) author: SharedString,
    pub(super) short_oid: SharedString,
    pub(super) line_label: SharedString,
    pub(super) content: SharedString,
    pub(super) tooltip: SharedString,
    pub(super) byte_range: std::ops::Range<usize>,
}

pub(super) type BlameRowHighlight = Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)>;

struct CachedBlameRender {
    generation: u64,
    source: std::sync::Weak<githunk_core::FileBlame>,
    path: std::path::PathBuf,
    rows: Arc<Vec<PreparedBlameRow>>,
    highlighter: Option<Arc<githunk_diff::SyntaxHighlighter>>,
}

thread_local! {
    static BLAME_RENDER_CACHE: RefCell<Option<CachedBlameRender>> = const { RefCell::new(None) };
}

pub fn clear_blame_render_cache() {
    BLAME_CACHE_GENERATION.fetch_add(1, Ordering::Relaxed);
    BLAME_RENDER_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
}

async fn run_blame_highlight_on_compute<F, R>(cx: &gpui_kit::AsyncApp, f: F) -> R
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    #[cfg(all(not(target_family = "wasm"), not(test)))]
    {
        let _ = cx;
        githunk_executor::GithunkExecutor::global()
            .spawn_oneshot(githunk_executor::GithunkExecutorPool::Compute, f)
            .await
            .expect("githunk compute pool task dropped before producing a result")
    }
    #[cfg(any(target_family = "wasm", test))]
    {
        cx.background_executor().spawn(async move { f() }).await
    }
}

pub(super) fn cached_blame_render(
    path: &Path,
    file_blame: &Arc<githunk_core::FileBlame>,
    on_request_redraw: Option<super::super::RedrawCallback>,
    cx: &App,
) -> (
    Arc<Vec<PreparedBlameRow>>,
    Option<Arc<githunk_diff::SyntaxHighlighter>>,
) {
    let len = file_blame.lines.len();

    let (rows, highlighter, pending_parse) = BLAME_RENDER_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && entry
                .source
                .upgrade()
                .is_some_and(|prev| Arc::ptr_eq(&prev, file_blame))
            && entry.path == path
        {
            return (Arc::clone(&entry.rows), entry.highlighter.clone(), None);
        }

        let uncommitted_label = crate::t!("blame.uncommitted").to_string();
        let total_bytes: usize = file_blame.lines.iter().map(|l| l.content.len() + 1).sum();
        let mut full_text = String::with_capacity(total_bytes);
        let mut rows = Vec::with_capacity(len);
        let time_span = (file_blame.max_time - file_blame.min_time) as f32;

        for (ix, entry) in file_blame.lines.iter().enumerate() {
            let prev_same = ix > 0
                && file_blame.lines[ix - 1].oid == entry.oid
                && file_blame.lines[ix - 1].short_oid == entry.short_oid;
            let recency = if file_blame.max_time > file_blame.min_time && entry.oid.is_some() {
                ((entry.author_time - file_blame.min_time) as f32 / time_span).clamp(0.0, 1.0)
            } else {
                0.7
            };
            let date_str = if entry.oid.is_some() {
                format_blame_date(entry.author_time)
            } else {
                "—".to_owned()
            };
            let tooltip_str = if entry.oid.is_some() {
                format!(
                    "{} · {} ({}) · {}",
                    entry.short_oid, entry.author, date_str, entry.summary
                )
            } else {
                uncommitted_label.clone()
            };
            let author_str = if entry.oid.is_some() {
                entry.author.clone()
            } else {
                uncommitted_label.clone()
            };
            let short_oid_str = if entry.oid.is_some() {
                entry.short_oid.clone()
            } else {
                String::new()
            };

            let start = full_text.len();
            full_text.push_str(&entry.content);
            let end = full_text.len();
            full_text.push('\n');

            rows.push(PreparedBlameRow {
                prev_same,
                recency,
                date: SharedString::from(date_str),
                author: SharedString::from(author_str),
                short_oid: SharedString::from(short_oid_str),
                line_label: SharedString::from(entry.line.to_string()),
                content: SharedString::from(entry.content.clone()),
                tooltip: SharedString::from(tooltip_str),
                byte_range: start..end,
            });
        }

        let generation = BLAME_CACHE_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        let (highlighter, pending_parse) = if full_text.len() <= BLAME_SYNC_HIGHLIGHT_MAX_BYTES {
            let hl = githunk_diff::detect_language(path)
                .map(|lang| Arc::new(githunk_diff::SyntaxHighlighter::new(&lang, &full_text)));
            (hl, None)
        } else if full_text.len() <= BLAME_MAX_HIGHLIGHT_BYTES {
            let pending =
                githunk_diff::detect_language(path).map(|lang| (generation, lang, full_text));
            (None, pending)
        } else {
            (None, None)
        };

        let rows = Arc::new(rows);
        *cache = Some(CachedBlameRender {
            generation,
            source: Arc::downgrade(file_blame),
            path: path.to_path_buf(),
            rows: Arc::clone(&rows),
            highlighter: highlighter.clone(),
        });
        (rows, highlighter, pending_parse)
    });

    if let Some((generation, lang, full_text)) = pending_parse {
        cx.spawn(async move |app| {
            let hl = Arc::new(
                run_blame_highlight_on_compute(app, move || {
                    githunk_diff::SyntaxHighlighter::new(&lang, &full_text)
                })
                .await,
            );
            let updated = BLAME_RENDER_CACHE.with(|cache| {
                if let Some(entry) = cache.borrow_mut().as_mut()
                    && entry.generation == generation
                {
                    entry.highlighter = Some(hl);
                    return true;
                }
                false
            });
            if updated && let Some(redraw) = on_request_redraw {
                app.update(|cx| redraw(cx));
            }
        })
        .detach();
    }

    (rows, highlighter)
}

/// Computes syntax highlights on demand for a single visible Blame row.
/// Calling this only for visible rows inside `uniform_list` keeps theme
/// switches and initial opens O(visible rows) instead of O(entire file).
pub(super) fn blame_row_highlights(
    row: &PreparedBlameRow,
    highlighter: Option<&githunk_diff::SyntaxHighlighter>,
    hl_theme: &gpui_kit::component::highlighter::HighlightTheme,
) -> BlameRowHighlight {
    let Some(hl) = highlighter else {
        return Vec::new();
    };
    let content_len = row.content.len();
    if content_len == 0 {
        return Vec::new();
    }
    let line_start = row.byte_range.start;
    hl.styles(&row.byte_range, hl_theme)
        .into_iter()
        .filter_map(|(r, style)| {
            let start = r.start.saturating_sub(line_start);
            let end = r.end.saturating_sub(line_start);
            (start < end
                && end <= content_len
                && row.content.is_char_boundary(start)
                && row.content.is_char_boundary(end))
            .then_some((start..end, style))
        })
        .collect()
}
