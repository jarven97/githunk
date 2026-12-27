use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::SharedString;

use super::blame::format_blame_date;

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
    source: std::sync::Weak<githunk_core::FileBlame>,
    path: std::path::PathBuf,
    rows: Arc<Vec<PreparedBlameRow>>,
    highlighter: Option<Arc<gpui_kit::component::highlighter::SyntaxHighlighter>>,
    hl_theme_ptr: usize,
    row_highlights: Arc<Vec<BlameRowHighlight>>,
}

thread_local! {
    static BLAME_RENDER_CACHE: RefCell<Option<CachedBlameRender>> = const { RefCell::new(None) };
}

pub fn clear_blame_render_cache() {
    BLAME_RENDER_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
}

pub(super) fn cached_blame_render(
    path: &Path,
    file_blame: &Arc<githunk_core::FileBlame>,
    hl_theme_arc: &Arc<gpui_kit::component::highlighter::HighlightTheme>,
) -> (Arc<Vec<PreparedBlameRow>>, Arc<Vec<BlameRowHighlight>>) {
    let len = file_blame.lines.len();
    let hl_theme_ptr = Arc::as_ptr(hl_theme_arc) as usize;
    let hl_theme = hl_theme_arc.as_ref();

    BLAME_RENDER_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.as_mut()
            && entry
                .source
                .upgrade()
                .is_some_and(|prev| Arc::ptr_eq(&prev, file_blame))
            && entry.path == path
        {
            if entry.hl_theme_ptr != hl_theme_ptr {
                let row_highlights = compute_blame_row_highlights(
                    &entry.rows,
                    entry.highlighter.as_deref(),
                    hl_theme,
                );
                entry.hl_theme_ptr = hl_theme_ptr;
                entry.row_highlights = Arc::new(row_highlights);
            }
            return (Arc::clone(&entry.rows), Arc::clone(&entry.row_highlights));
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

        // Skip tree-sitter parsing on huge files (> 1 MB) to keep opening instant.
        let highlighter = if full_text.len() <= 1024 * 1024 {
            githunk_diff::detect_language(path).map(|lang| {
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

        let rows = Arc::new(rows);
        let row_highlights = Arc::new(compute_blame_row_highlights(
            &rows,
            highlighter.as_deref(),
            hl_theme,
        ));
        *cache = Some(CachedBlameRender {
            source: Arc::downgrade(file_blame),
            path: path.to_path_buf(),
            rows: Arc::clone(&rows),
            highlighter,
            hl_theme_ptr,
            row_highlights: Arc::clone(&row_highlights),
        });
        (rows, row_highlights)
    })
}

fn compute_blame_row_highlights(
    rows: &[PreparedBlameRow],
    highlighter: Option<&gpui_kit::component::highlighter::SyntaxHighlighter>,
    hl_theme: &gpui_kit::component::highlighter::HighlightTheme,
) -> Vec<Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)>> {
    let Some(hl) = highlighter else {
        return Vec::new();
    };
    rows.iter()
        .map(|row| {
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
        })
        .collect()
}
