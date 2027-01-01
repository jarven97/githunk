use std::cell::RefCell;
use std::num::NonZeroUsize;
use std::sync::Arc;

use gpui_kit::component::ThemeColor;
use gpui_kit::component::scroll::{ScrollableElement as _, Scrollbar};
use gpui_kit::component::text::TextView;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, ListAlignment, ListState, SharedString, div, list, px};
use lru::LruCache;

use crate::viewport::{RedrawCallback, bottom_spacer_height_for, render_viewport_height_observer};

#[derive(Clone, Debug)]
pub struct MarkdownDiffLabels {
    pub not_present: SharedString,
}

impl Default for MarkdownDiffLabels {
    fn default() -> Self {
        Self {
            not_present: crate::t!("diff.not_present").to_string().into(),
        }
    }
}

struct CachedSharedMarkdown {
    source: std::sync::Weak<String>,
    shared: SharedString,
}

thread_local! {
    static MARKDOWN_SHARED_CACHE: RefCell<Vec<CachedSharedMarkdown>> = const { RefCell::new(Vec::new()) };
}

pub fn cached_shared_markdown(text: &Arc<String>) -> SharedString {
    MARKDOWN_SHARED_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.iter().find(|e| {
            e.source
                .upgrade()
                .is_some_and(|prev| Arc::ptr_eq(&prev, text))
        }) {
            return entry.shared.clone();
        }
        let shared = SharedString::from(text.as_ref().clone());
        if cache.len() >= 4 {
            cache.remove(0);
        }
        cache.push(CachedSharedMarkdown {
            source: Arc::downgrade(text),
            shared: shared.clone(),
        });
        shared
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownDiffRow {
    Unchanged(SharedString),
    Removed(SharedString),
    Added(SharedString),
    Modified {
        before: SharedString,
        after: SharedString,
    },
}

pub fn split_markdown_blocks(source: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current = String::new();
    let mut fence: Option<(char, usize)> = None;

    let flush = |blocks: &mut Vec<String>, current: &mut String| {
        let trimmed = current.trim();
        if !trimmed.is_empty() {
            blocks.push(trimmed.to_owned());
        }
        current.clear();
    };

    for raw_line in source.lines() {
        let trimmed_start = raw_line.trim_start();
        if let Some((ch, min_len)) = fence {
            current.push_str(raw_line);
            current.push('\n');
            let count = trimmed_start.chars().take_while(|&c| c == ch).count();
            if count >= min_len && trimmed_start[count..].trim().is_empty() {
                fence = None;
                flush(&mut blocks, &mut current);
            }
            continue;
        }

        if let Some(ch @ ('`' | '~')) = trimmed_start.chars().next() {
            let count = trimmed_start.chars().take_while(|&c| c == ch).count();
            if count >= 3 {
                flush(&mut blocks, &mut current);
                fence = Some((ch, count));
                current.push_str(raw_line);
                current.push('\n');
                continue;
            }
        }

        if raw_line.trim().is_empty() {
            flush(&mut blocks, &mut current);
            continue;
        }

        if trimmed_start.starts_with('#')
            && trimmed_start
                .trim_start_matches('#')
                .starts_with(|c: char| c.is_whitespace())
        {
            flush(&mut blocks, &mut current);
            blocks.push(raw_line.trim().to_owned());
            continue;
        }

        current.push_str(raw_line);
        current.push('\n');
    }
    flush(&mut blocks, &mut current);
    blocks
}

fn coalesce_unchanged_rows(rows: Vec<MarkdownDiffRow>) -> Vec<MarkdownDiffRow> {
    let mut merged: Vec<MarkdownDiffRow> = Vec::with_capacity(rows.len());
    let mut pending_unchanged: Vec<String> = Vec::new();

    let flush_unchanged = |merged: &mut Vec<MarkdownDiffRow>, pending: &mut Vec<String>| {
        if !pending.is_empty() {
            merged.push(MarkdownDiffRow::Unchanged(SharedString::from(
                pending.join("\n\n"),
            )));
            pending.clear();
        }
    };

    for row in rows {
        match row {
            MarkdownDiffRow::Unchanged(text) => pending_unchanged.push(text.to_string()),
            other => {
                flush_unchanged(&mut merged, &mut pending_unchanged);
                merged.push(other);
            }
        }
    }
    flush_unchanged(&mut merged, &mut pending_unchanged);
    merged
}

pub fn align_markdown_blocks(before: Option<&str>, after: Option<&str>) -> Vec<MarkdownDiffRow> {
    let before_trimmed = before.map(str::trim).filter(|s| !s.is_empty());
    let after_trimmed = after.map(str::trim).filter(|s| !s.is_empty());

    match (before_trimmed, after_trimmed) {
        (None, None) => return Vec::new(),
        (None, Some(after_text)) => {
            return vec![MarkdownDiffRow::Added(SharedString::from(
                after_text.to_owned(),
            ))];
        }
        (Some(before_text), None) => {
            return vec![MarkdownDiffRow::Removed(SharedString::from(
                before_text.to_owned(),
            ))];
        }
        (Some(b), Some(a)) if b == a => {
            return vec![MarkdownDiffRow::Unchanged(SharedString::from(a.to_owned()))];
        }
        _ => {}
    }

    let before_blocks = before.map(split_markdown_blocks).unwrap_or_default();
    let after_blocks = after.map(split_markdown_blocks).unwrap_or_default();

    let n = before_blocks.len();
    let m = after_blocks.len();
    if n.saturating_mul(m) > 250_000 {
        let len = n.max(m);
        let mut rows = Vec::with_capacity(len);
        for i in 0..len {
            match (before_blocks.get(i), after_blocks.get(i)) {
                (Some(b), Some(a)) if b == a => {
                    rows.push(MarkdownDiffRow::Unchanged(SharedString::from(b.clone())));
                }
                (Some(b), Some(a)) => rows.push(MarkdownDiffRow::Modified {
                    before: SharedString::from(b.clone()),
                    after: SharedString::from(a.clone()),
                }),
                (Some(b), None) => {
                    rows.push(MarkdownDiffRow::Removed(SharedString::from(b.clone())));
                }
                (None, Some(a)) => {
                    rows.push(MarkdownDiffRow::Added(SharedString::from(a.clone())));
                }
                (None, None) => {}
            }
        }
        return coalesce_unchanged_rows(rows);
    }

    let stride = m + 1;
    let mut dp = vec![0u32; (n + 1) * stride];
    for i in (0..n).rev() {
        let row = i * stride;
        let next_row = (i + 1) * stride;
        for j in (0..m).rev() {
            dp[row + j] = if before_blocks[i] == after_blocks[j] {
                dp[next_row + j + 1] + 1
            } else {
                dp[next_row + j].max(dp[row + j + 1])
            };
        }
    }

    let mut rows = Vec::new();
    let mut pending_removed: Vec<String> = Vec::new();
    let mut pending_added: Vec<String> = Vec::new();

    let flush_pending =
        |rows: &mut Vec<MarkdownDiffRow>, removed: &mut Vec<String>, added: &mut Vec<String>| {
            let mut rem_iter = removed.drain(..);
            let mut add_iter = added.drain(..);
            for (before, after) in (&mut rem_iter).zip(&mut add_iter) {
                rows.push(MarkdownDiffRow::Modified {
                    before: SharedString::from(before),
                    after: SharedString::from(after),
                });
            }
            for b in rem_iter {
                rows.push(MarkdownDiffRow::Removed(SharedString::from(b)));
            }
            for a in add_iter {
                rows.push(MarkdownDiffRow::Added(SharedString::from(a)));
            }
        };

    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && before_blocks[i] == after_blocks[j] {
            flush_pending(&mut rows, &mut pending_removed, &mut pending_added);
            rows.push(MarkdownDiffRow::Unchanged(SharedString::from(
                before_blocks[i].clone(),
            )));
            i += 1;
            j += 1;
        } else if i < n && (j == m || dp[(i + 1) * stride + j] >= dp[i * stride + j + 1]) {
            pending_removed.push(before_blocks[i].clone());
            i += 1;
        } else {
            pending_added.push(after_blocks[j].clone());
            j += 1;
        }
    }
    flush_pending(&mut rows, &mut pending_removed, &mut pending_added);
    coalesce_unchanged_rows(rows)
}

const MARKDOWN_DIFF_CACHE_CAPACITY: usize = 16;
const ASYNC_MARKDOWN_ALIGN_BYTES: usize = 64 * 1024;

struct CachedMarkdownDiff {
    before_src: Option<std::sync::Weak<String>>,
    after_src: Option<std::sync::Weak<String>>,
    rows: Arc<Vec<MarkdownDiffRow>>,
}

thread_local! {
    static MARKDOWN_DIFF_CACHE: RefCell<LruCache<(usize, usize), CachedMarkdownDiff>> = RefCell::new(
        LruCache::new(NonZeroUsize::new(MARKDOWN_DIFF_CACHE_CAPACITY).expect("non-zero"))
    );
}

fn markdown_cache_key(before: Option<&Arc<String>>, after: Option<&Arc<String>>) -> (usize, usize) {
    (
        before.map_or(0, |a| Arc::as_ptr(a) as usize),
        after.map_or(0, |a| Arc::as_ptr(a) as usize),
    )
}

fn weak_arc_eq(cached: Option<&std::sync::Weak<String>>, live: Option<&Arc<String>>) -> bool {
    match (cached, live) {
        (None, None) => true,
        (Some(w), Some(a)) => w.upgrade().is_some_and(|prev| Arc::ptr_eq(&prev, a)),
        _ => false,
    }
}

fn peek_cached_markdown_diff_rows(
    before: Option<&Arc<String>>,
    after: Option<&Arc<String>>,
) -> Option<Arc<Vec<MarkdownDiffRow>>> {
    let key = markdown_cache_key(before, after);
    MARKDOWN_DIFF_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let entry = cache.get(&key)?;
        if weak_arc_eq(entry.before_src.as_ref(), before)
            && weak_arc_eq(entry.after_src.as_ref(), after)
        {
            Some(Arc::clone(&entry.rows))
        } else {
            None
        }
    })
}

fn store_cached_markdown_diff_rows(
    before: Option<&Arc<String>>,
    after: Option<&Arc<String>>,
    rows: &Arc<Vec<MarkdownDiffRow>>,
) {
    let key = markdown_cache_key(before, after);
    MARKDOWN_DIFF_CACHE.with(|cache| {
        cache.borrow_mut().put(
            key,
            CachedMarkdownDiff {
                before_src: before.map(Arc::downgrade),
                after_src: after.map(Arc::downgrade),
                rows: Arc::clone(rows),
            },
        );
    });
}

fn cached_markdown_diff_rows(
    before: Option<&Arc<String>>,
    after: Option<&Arc<String>>,
) -> Arc<Vec<MarkdownDiffRow>> {
    if let Some(rows) = peek_cached_markdown_diff_rows(before, after) {
        return rows;
    }
    let rows = Arc::new(align_markdown_blocks(
        before.map(|s| s.as_str()),
        after.map(|s| s.as_str()),
    ));
    store_cached_markdown_diff_rows(before, after, &rows);
    rows
}

fn render_markdown_diff_row(ix: usize, row: &MarkdownDiffRow, colors: ThemeColor) -> AnyElement {
    let removed_bg = colors.danger.opacity(0.10);
    let added_bg = colors.success.opacity(0.10);
    let empty_bg = colors.background;

    let render_cell = |id: (&'static str, usize),
                       block: Option<SharedString>,
                       bg: Option<gpui_kit::Hsla>,
                       accent_bar: Option<gpui_kit::Hsla>| {
        let mut cell = div().flex_1().min_w_0().flex().flex_row();
        if let Some(bg) = bg {
            cell = cell.bg(bg);
        }
        if let Some(accent) = accent_bar {
            cell = cell.child(div().w(px(3.0)).flex_shrink_0().bg(accent));
        }
        match block {
            Some(markdown) => cell
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px_3()
                        .py_2()
                        .child(TextView::markdown(id, markdown).selectable(true)),
                )
                .into_any_element(),
            None => cell
                .bg(empty_bg)
                .child(div().flex_1().min_h(px(24.0)))
                .into_any_element(),
        }
    };

    let (left, right) = match row {
        MarkdownDiffRow::Unchanged(text) => (
            render_cell(("diff-md-l", ix), Some(text.clone()), None, None),
            render_cell(("diff-md-r", ix), Some(text.clone()), None, None),
        ),
        MarkdownDiffRow::Removed(text) => (
            render_cell(
                ("diff-md-l", ix),
                Some(text.clone()),
                Some(removed_bg),
                Some(colors.danger),
            ),
            render_cell(("diff-md-r", ix), None, None, None),
        ),
        MarkdownDiffRow::Added(text) => (
            render_cell(("diff-md-l", ix), None, None, None),
            render_cell(
                ("diff-md-r", ix),
                Some(text.clone()),
                Some(added_bg),
                Some(colors.success),
            ),
        ),
        MarkdownDiffRow::Modified { before, after } => (
            render_cell(
                ("diff-md-l", ix),
                Some(before.clone()),
                Some(removed_bg),
                Some(colors.danger),
            ),
            render_cell(
                ("diff-md-r", ix),
                Some(after.clone()),
                Some(added_bg),
                Some(colors.success),
            ),
        ),
    };
    div()
        .w_full()
        .flex()
        .flex_row()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .when(ix == 0, |d| {
                    d.debug_selector(|| "diff-markdown-before".into())
                })
                .child(left),
        )
        .child(div().w_px().flex_shrink_0().bg(colors.border))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .when(ix == 0, |d| {
                    d.debug_selector(|| "diff-markdown-after".into())
                })
                .child(right),
        )
        .into_any_element()
}

pub fn render_markdown_diff(
    before: Option<&Arc<String>>,
    after: Option<&Arc<String>>,
    labels: &MarkdownDiffLabels,
    on_request_redraw: Option<RedrawCallback>,
    colors: ThemeColor,
) -> AnyElement {
    let rows = cached_markdown_diff_rows(before, after);
    div()
        .debug_selector(|| "diff-markdown-preview".into())
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(colors.background)
        .child(render_viewport_height_observer(
            "diff-markdown",
            on_request_redraw,
        ))
        .child(if rows.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_color(colors.muted_foreground)
                .child(labels.not_present.clone())
                .into_any_element()
        } else {
            div()
                .debug_selector(|| "diff-markdown-synced-scroll".into())
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .overflow_y_scrollbar()
                .children(
                    rows.iter()
                        .enumerate()
                        .map(|(ix, row)| render_markdown_diff_row(ix, row, colors)),
                )
                .child(
                    div()
                        .h(bottom_spacer_height_for("diff-markdown"))
                        .flex_shrink_0(),
                )
                .into_any_element()
        })
        .into_any_element()
}

pub fn clear_markdown_caches() {
    MARKDOWN_SHARED_CACHE.with(|cache| {
        cache.borrow_mut().clear();
    });
    MARKDOWN_DIFF_CACHE.with(|cache| {
        cache.borrow_mut().clear();
    });
}

use githunk_util::path::is_markdown_path;

fn markdown_text_from_resource(side: &crate::renderer::DiffSideResource) -> Option<Arc<String>> {
    if let Some(text) = side.text() {
        return Some(Arc::clone(text));
    }
    let bytes = side.bytes()?;
    std::str::from_utf8(bytes)
        .ok()
        .map(|s| Arc::new(s.to_owned()))
}

/// Self-contained GPUI view rendering either a two-sided Markdown diff or a
/// single-file rendered Markdown preview.
pub struct MarkdownDiffView {
    before: Option<Arc<String>>,
    after: Option<Arc<String>>,
    single_preview: bool,
    rows: Arc<Vec<MarkdownDiffRow>>,
    rows_synced: bool,
    align_gen: u64,
    list_state: ListState,
}

impl MarkdownDiffView {
    pub fn new_diff(before: Option<Arc<String>>, after: Option<Arc<String>>) -> Self {
        Self {
            before,
            after,
            single_preview: false,
            rows: Arc::new(Vec::new()),
            rows_synced: false,
            align_gen: 0,
            list_state: ListState::new(0, ListAlignment::Top, px(320.0)),
        }
    }

    pub fn new_preview(text: Arc<String>) -> Self {
        Self {
            before: None,
            after: Some(text),
            single_preview: true,
            rows: Arc::new(Vec::new()),
            rows_synced: true,
            align_gen: 0,
            list_state: ListState::new(0, ListAlignment::Top, px(320.0)),
        }
    }

    fn ensure_diff_rows_synced(&mut self, cx: &mut gpui_kit::Context<Self>) {
        if self.single_preview || self.rows_synced {
            return;
        }
        self.rows_synced = true;
        if let Some(cached) =
            peek_cached_markdown_diff_rows(self.before.as_ref(), self.after.as_ref())
        {
            self.apply_diff_rows(cached);
            return;
        }
        let total_bytes = self.before.as_ref().map_or(0, |s| s.len())
            + self.after.as_ref().map_or(0, |s| s.len());
        if !cfg!(test) && total_bytes > ASYNC_MARKDOWN_ALIGN_BYTES {
            self.align_gen = self.align_gen.wrapping_add(1);
            let req_gen = self.align_gen;
            let before = self.before.clone();
            let after = self.after.clone();
            let bg = cx.background_executor().clone();
            cx.spawn(async move |view, cx| {
                let before_bg = before.clone();
                let after_bg = after.clone();
                let rows = crate::highlight::run_on_compute_pool(bg, move || {
                    Arc::new(align_markdown_blocks(
                        before_bg.as_deref().map(String::as_str),
                        after_bg.as_deref().map(String::as_str),
                    ))
                })
                .await;
                let _ = view.update(cx, |this, cx| {
                    store_cached_markdown_diff_rows(before.as_ref(), after.as_ref(), &rows);
                    if this.align_gen != req_gen {
                        return;
                    }
                    this.apply_diff_rows(rows);
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let rows = cached_markdown_diff_rows(self.before.as_ref(), self.after.as_ref());
        self.apply_diff_rows(rows);
    }

    fn apply_diff_rows(&mut self, rows: Arc<Vec<MarkdownDiffRow>>) {
        let item_count = if rows.is_empty() { 0 } else { rows.len() + 1 };
        self.rows = rows;
        self.list_state.reset(item_count);
    }

    pub fn set_diff(
        &mut self,
        before: Option<Arc<String>>,
        after: Option<Arc<String>>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.before = before;
        self.after = after;
        self.single_preview = false;
        self.rows_synced = false;
        self.align_gen = self.align_gen.wrapping_add(1);
        self.ensure_diff_rows_synced(cx);
        cx.notify();
    }

    pub fn set_preview(&mut self, text: Arc<String>, cx: &mut gpui_kit::Context<Self>) {
        self.before = None;
        self.after = Some(text);
        self.single_preview = true;
        self.rows_synced = true;
        self.align_gen = self.align_gen.wrapping_add(1);
        cx.notify();
    }
}

impl gpui_kit::Render for MarkdownDiffView {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::component::ActiveTheme as _;
        let colors = cx.theme().colors;
        if self.single_preview {
            let text = self.after.as_ref();
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .size_full()
                .flex()
                .flex_col()
                .bg(colors.background)
                .child(render_viewport_height_observer(
                    "file-preview-markdown",
                    None,
                ))
                .child(
                    div()
                        .debug_selector(|| "file-preview-markdown".into())
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .overflow_y_scrollbar()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .px_3()
                                .py_2()
                                .when_some(text, |el, text| {
                                    el.child(
                                        TextView::markdown(
                                            "file-preview-markdown-body",
                                            cached_shared_markdown(text),
                                        )
                                        .selectable(true),
                                    )
                                })
                                .child(
                                    div()
                                        .h(bottom_spacer_height_for("file-preview-markdown"))
                                        .flex_shrink_0(),
                                ),
                        ),
                )
                .into_any_element()
        } else {
            self.ensure_diff_rows_synced(cx);
            let labels = MarkdownDiffLabels::default();
            let rows = Arc::clone(&self.rows);
            let list_state = self.list_state.clone();
            div()
                .debug_selector(|| "diff-markdown-preview".into())
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .size_full()
                .flex()
                .flex_col()
                .bg(colors.background)
                .child(render_viewport_height_observer("diff-markdown", None))
                .child(if rows.is_empty() {
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p_6()
                        .text_color(colors.muted_foreground)
                        .child(labels.not_present.clone())
                        .into_any_element()
                } else {
                    let rows_for_list = Arc::clone(&rows);
                    div()
                        .debug_selector(|| "diff-markdown-synced-scroll".into())
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .child(
                            list(list_state.clone(), move |ix, _window, _cx| {
                                if let Some(row) = rows_for_list.get(ix) {
                                    render_markdown_diff_row(ix, row, colors)
                                } else {
                                    div()
                                        .h(bottom_spacer_height_for("diff-markdown"))
                                        .flex_shrink_0()
                                        .into_any_element()
                                }
                            })
                            .size_full(),
                        )
                        .child(Scrollbar::vertical(&list_state))
                        .into_any_element()
                })
                .into_any_element()
        }
    }
}

/// Built-in [`crate::renderer::DiffRenderer`] for Markdown documents.
pub struct MarkdownDiffRenderer;

impl crate::renderer::DiffRenderer for MarkdownDiffRenderer {
    fn descriptor(&self) -> crate::renderer::DiffRendererDescriptor {
        crate::renderer::DiffRendererDescriptor {
            id: "builtin.markdown",
            label: crate::t!("diff.visual").to_string().into(),
            priority: 100,
            supports_source_toggle: true,
            supports_single_preview: true,
        }
    }

    fn supports(&self, input: &crate::renderer::DiffRenderInput) -> bool {
        if !is_markdown_path(&input.path) {
            return false;
        }
        input
            .before
            .as_ref()
            .and_then(markdown_text_from_resource)
            .is_some()
            || input
                .after
                .as_ref()
                .and_then(markdown_text_from_resource)
                .is_some()
    }

    fn create_diff_view(
        &self,
        input: crate::renderer::DiffRenderInput,
        _window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) -> gpui_kit::AnyView {
        use gpui_kit::AppContext as _;
        let before = input.before.as_ref().and_then(markdown_text_from_resource);
        let after = input.after.as_ref().and_then(markdown_text_from_resource);
        cx.new(|_| MarkdownDiffView::new_diff(before, after)).into()
    }

    fn update_diff_view(
        &self,
        view: &gpui_kit::AnyView,
        input: crate::renderer::DiffRenderInput,
        _window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) {
        if let Ok(entity) = view.clone().downcast::<MarkdownDiffView>() {
            let before = input.before.as_ref().and_then(markdown_text_from_resource);
            let after = input.after.as_ref().and_then(markdown_text_from_resource);
            entity.update(cx, |v, cx| v.set_diff(before, after, cx));
        }
    }

    fn create_preview_view(
        &self,
        side: crate::renderer::DiffSideResource,
        _window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) -> Option<gpui_kit::AnyView> {
        use gpui_kit::AppContext as _;
        let text = markdown_text_from_resource(&side)?;
        Some(cx.new(|_| MarkdownDiffView::new_preview(text)).into())
    }

    fn update_preview_view(
        &self,
        view: &gpui_kit::AnyView,
        side: crate::renderer::DiffSideResource,
        _window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) {
        if let Ok(entity) = view.clone().downcast::<MarkdownDiffView>()
            && let Some(text) = markdown_text_from_resource(&side)
        {
            entity.update(cx, |v, cx| v.set_preview(text, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_markdown_blocks_preserves_fences_and_splits_headings() {
        let src = "# Title\n\nParagraph one.\nLine two.\n\n```rust\nfn a() {}\n\nfn b() {}\n```\n\n## Next";
        let blocks = split_markdown_blocks(src);
        assert_eq!(
            blocks,
            vec![
                "# Title",
                "Paragraph one.\nLine two.",
                "```rust\nfn a() {}\n\nfn b() {}\n```",
                "## Next",
            ]
        );
    }

    #[test]
    fn align_markdown_blocks_coalesces_unchanged_and_pairs_modified() {
        let before = "# Doc\n\nAlpha\n\nOld paragraph\n\nTail";
        let after = "# Doc\n\nAlpha\n\nNew paragraph\n\nTail\n\nExtra";
        let rows = align_markdown_blocks(Some(before), Some(after));
        assert_eq!(
            rows,
            vec![
                MarkdownDiffRow::Unchanged(SharedString::from("# Doc\n\nAlpha")),
                MarkdownDiffRow::Modified {
                    before: SharedString::from("Old paragraph"),
                    after: SharedString::from("New paragraph"),
                },
                MarkdownDiffRow::Unchanged(SharedString::from("Tail")),
                MarkdownDiffRow::Added(SharedString::from("Extra")),
            ]
        );

        assert_eq!(
            align_markdown_blocks(Some("only old"), None),
            vec![MarkdownDiffRow::Removed(SharedString::from("only old"))]
        );
        assert_eq!(
            align_markdown_blocks(None, Some("only new")),
            vec![MarkdownDiffRow::Added(SharedString::from("only new"))]
        );
    }

    #[test]
    fn markdown_diff_lru_cache_retains_multiple_documents() {
        clear_markdown_caches();
        let before_a = Arc::new("# Doc A\n\nOld A".to_owned());
        let after_a = Arc::new("# Doc A\n\nNew A".to_owned());
        let before_b = Arc::new("# Doc B\n\nOld B".to_owned());
        let after_b = Arc::new("# Doc B\n\nNew B".to_owned());

        let rows_a1 = cached_markdown_diff_rows(Some(&before_a), Some(&after_a));
        let rows_b1 = cached_markdown_diff_rows(Some(&before_b), Some(&after_b));
        let rows_a2 = cached_markdown_diff_rows(Some(&before_a), Some(&after_a));
        let rows_b2 = cached_markdown_diff_rows(Some(&before_b), Some(&after_b));

        assert!(Arc::ptr_eq(&rows_a1, &rows_a2));
        assert!(Arc::ptr_eq(&rows_b1, &rows_b2));
    }
}
