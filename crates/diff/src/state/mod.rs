mod accessors;
mod interaction;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use crate::blink::DiffCaretBlink;
use crate::document::{
    CachedFileProjection, DiffDocument, DiffDocumentFile, DiffSelection, DiffSourceLine,
    DiffTextAnchor, ExpandDirection, ProjectedDiff, ProjectionOptions,
    project_document_incremental,
};
use crate::h_scrollbar::DiffHorizontalScrollHandle;
use crate::highlight::{
    CustomHighlighterCache, PreparedDiffHighlighters, new_custom_highlighter_cache,
};
use crate::types::{
    DiffHunkHeaderMode, DiffInlineSlotAnchor, DiffInlineUnit, DiffLinePosition, DiffLineRange,
    DiffMode, DiffSide,
};
use gpui_kit::{
    Context, EventEmitter, FocusHandle, Focusable, HighlightStyle, ListAlignment, ListOffset,
    ListState, OngoingScroll, Pixels, Subscription, WindowId, px,
};

use self::accessors::row_line_anchors;
pub(crate) use self::accessors::sanitize_split_ratio;

pub const DEFAULT_DIFF_SPLIT_RATIO: f32 = 0.5;
pub const DIFF_SPLIT_RATIO_MIN: f32 = 0.15;
pub const DIFF_SPLIT_RATIO_MAX: f32 = 0.85;
const DEFAULT_ESTIMATED_ROW_HEIGHT: Pixels = px(22.0);
const DEFAULT_INLINE_MAX_LINE_LENGTH: usize = 1024;
const LARGE_SPLICE_RESET_THRESHOLD: usize = 32;

pub type CustomSyntaxHighlighterFn = Rc<dyn Fn(&str, &str) -> Vec<(Range<usize>, HighlightStyle)>>;

#[derive(Clone, Debug)]
enum TextDragMode {
    Char(DiffTextAnchor),
    Word {
        path: String,
        side: DiffSide,
        line: usize,
        range: Range<usize>,
    },
    Line {
        path: String,
        side: DiffSide,
        line: usize,
    },
}

#[derive(Clone, Debug)]
struct ScrollAnchor {
    at_top: bool,
    primary_line: Option<DiffLinePosition>,
    alt_line: Option<DiffLinePosition>,
    file_path: Option<String>,
    row_key: String,
    offset_in_item: Pixels,
}

#[derive(Clone, Debug)]
pub enum NativeDiffEvent {
    LineClicked(DiffLinePosition),
    LineHovered(Option<DiffLinePosition>),
    SelectionStarted(DiffLinePosition),
    SelectionChanged(Option<DiffLineRange>),
    SelectionEnded(DiffLineRange),
    Scrolled,
    SplitRatioChanged(f32),
    ExpandContext {
        path: String,
        gap_ix: usize,
        direction: ExpandDirection,
    },
    FileViewedToggled {
        path: String,
        viewed: bool,
    },
    GutterAddCommentRange(DiffLineRange),
}

/// Retained state owner for GitHunk's native variable-height diff viewer.
pub struct NativeDiffState {
    document: DiffDocument,
    mode: DiffMode,
    inline_unit: Option<DiffInlineUnit>,
    inline_max_line_length: usize,
    split_ratio: f32,
    show_file_headers: bool,
    hunk_header_mode: DiffHunkHeaderMode,
    sticky_header: bool,
    bottom_spacer: bool,
    context_lines: Option<usize>,
    expansion_lines: usize,
    min_collapsed_lines: usize,
    all_unchanged_expanded: bool,
    list_state: ListState,
    h_scroll: DiffHorizontalScrollHandle,
    selection: Option<DiffSelection>,
    text_caret: Option<DiffTextAnchor>,
    cursor: Option<DiffLinePosition>,
    hovered_line: Option<DiffLinePosition>,
    gutter_drag: Option<(DiffLinePosition, DiffLinePosition)>,
    line_number_drag: Option<(DiffLinePosition, DiffLinePosition)>,
    text_drag: Option<TextDragMode>,
    split_divider_dragging: bool,
    custom_highlighter: Option<CustomSyntaxHighlighterFn>,
    last_sticky_path: Option<String>,
    full_context: bool,
    projected: Arc<ProjectedDiff>,
    files_snapshot: Arc<[Arc<DiffDocumentFile>]>,
    projection_cache: HashMap<String, CachedFileProjection>,
    estimated_row_height: Pixels,
    last_list_width: Pixels,
    last_list_height: Pixels,
    doc_revision: u64,
    hl_cache: RefCell<Option<(u64, usize, PreparedDiffHighlighters)>>,
    custom_hl_cache: CustomHighlighterCache,
    ongoing_scroll: Rc<RefCell<OngoingScroll>>,
    inline_anchors_key: Vec<DiffInlineSlotAnchor>,
    focus_handle: FocusHandle,
    pub(crate) caret_blink: DiffCaretBlink,
    pub(crate) focus_sub_window: Option<WindowId>,
    pub(crate) focus_subscriptions: Vec<Subscription>,
    pub(crate) window_active_override: bool,
    _blink_policy_sub: Subscription,
}

impl EventEmitter<NativeDiffEvent> for NativeDiffState {}

impl Focusable for NativeDiffState {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl NativeDiffState {
    pub fn new(document: impl Into<DiffDocument>, cx: &mut Context<Self>) -> Self {
        let mut document = document.into();
        let inline_unit = Some(DiffInlineUnit::Word);
        let inline_max_line_length = DEFAULT_INLINE_MAX_LINE_LENGTH;
        for file in document.files_mut() {
            file.recompute_inline_highlights_with_limit(inline_unit, inline_max_line_length);
        }
        let show_file_headers = document.files().len() > 1;
        let opts = ProjectionOptions {
            mode: DiffMode::Unified,
            show_file_headers,
            hunk_header_mode: DiffHunkHeaderMode::Hidden,
            inline_anchors: Vec::new(),
            bottom_spacer: true,
            context_lines: Some(3),
            min_collapsed_lines: 4,
        };
        let files_snapshot: Arc<[Arc<DiffDocumentFile>]> =
            document.files().iter().cloned().map(Arc::new).collect();
        let mut projection_cache = HashMap::new();
        let projected = Arc::new(project_document_incremental(
            &files_snapshot,
            document.files(),
            &opts,
            &mut projection_cache,
        ));
        let list_state = ListState::new(projected.rows.len(), ListAlignment::Top, px(240.0))
            .with_uniform_item_height(DEFAULT_ESTIMATED_ROW_HEIGHT);
        let weak = cx.entity().downgrade();
        list_state.set_scroll_handler(move |_, _, cx| {
            let weak = weak.clone();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |s, cx| {
                    let next_sticky = s.sticky_file().map(|(_, p)| p);
                    let sticky_changed = next_sticky != s.last_sticky_path;
                    if sticky_changed {
                        s.last_sticky_path = next_sticky;
                    }
                    cx.emit(NativeDiffEvent::Scrolled);
                    if sticky_changed {
                        cx.notify();
                    }
                });
            });
        });
        let caret_blink = DiffCaretBlink::new(cx);
        let blink_policy_sub =
            cx.observe_global::<gpui_kit::base::Theme>(|this, cx| this.on_blink_policy_changed(cx));
        Self {
            document,
            mode: DiffMode::Unified,
            inline_unit,
            inline_max_line_length,
            split_ratio: DEFAULT_DIFF_SPLIT_RATIO,
            show_file_headers,
            hunk_header_mode: DiffHunkHeaderMode::Hidden,
            sticky_header: true,
            bottom_spacer: true,
            context_lines: Some(3),
            expansion_lines: 20,
            min_collapsed_lines: 4,
            all_unchanged_expanded: false,
            list_state,
            h_scroll: DiffHorizontalScrollHandle::default(),
            selection: None,
            text_caret: None,
            cursor: None,
            hovered_line: None,
            gutter_drag: None,
            line_number_drag: None,
            text_drag: None,
            split_divider_dragging: false,
            custom_highlighter: None,
            last_sticky_path: None,
            full_context: false,
            projected,
            files_snapshot,
            projection_cache,
            estimated_row_height: DEFAULT_ESTIMATED_ROW_HEIGHT,
            last_list_width: px(0.0),
            last_list_height: px(0.0),
            doc_revision: 1,
            hl_cache: RefCell::new(None),
            custom_hl_cache: new_custom_highlighter_cache(),
            ongoing_scroll: Rc::new(RefCell::new(OngoingScroll::default())),
            inline_anchors_key: Vec::new(),
            focus_handle: cx.focus_handle(),
            caret_blink,
            focus_sub_window: None,
            focus_subscriptions: Vec::new(),
            window_active_override: true,
            _blink_policy_sub: blink_policy_sub,
        }
    }

    pub fn from_patch(patch: &str, cx: &mut Context<Self>) -> Self {
        Self::new(DiffDocument::from_patch(patch), cx)
    }

    pub fn with_mode(mut self, mode: DiffMode) -> Self {
        self.mode = mode;
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_split_ratio(mut self, ratio: f32) -> Self {
        self.split_ratio = sanitize_split_ratio(ratio);
        self
    }

    pub fn with_inline_unit(mut self, unit: Option<DiffInlineUnit>) -> Self {
        self.inline_unit = unit;
        let max_len = self.inline_max_line_length;
        for file in self.document.files_mut() {
            file.recompute_inline_highlights_with_limit(unit, max_len);
        }
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_inline_max_line_length(mut self, length: usize) -> Self {
        self.inline_max_line_length = length;
        let unit = self.inline_unit;
        for file in self.document.files_mut() {
            file.recompute_inline_highlights_with_limit(unit, length);
        }
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_show_file_headers(mut self, show: bool) -> Self {
        self.show_file_headers = show;
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_hunk_header_mode(mut self, mode: DiffHunkHeaderMode) -> Self {
        self.hunk_header_mode = mode;
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_sticky_header(mut self, sticky: bool) -> Self {
        self.sticky_header = sticky;
        self
    }

    pub fn with_bottom_spacer(mut self, bottom_spacer: bool) -> Self {
        self.bottom_spacer = bottom_spacer;
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_context_lines(mut self, lines: Option<usize>) -> Self {
        self.context_lines = lines;
        self.all_unchanged_expanded = lines.is_none();
        self.full_context = lines.is_none();
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_expansion_lines(mut self, lines: usize) -> Self {
        self.expansion_lines = lines.max(1);
        self
    }

    pub fn with_min_collapsed_lines(mut self, lines: usize) -> Self {
        self.min_collapsed_lines = lines.max(1);
        self.reproject_preserving_scroll(true);
        self
    }

    fn projection_options(&self) -> ProjectionOptions {
        ProjectionOptions {
            mode: self.mode,
            show_file_headers: self.show_file_headers,
            hunk_header_mode: self.hunk_header_mode,
            inline_anchors: self.inline_anchors_key.clone(),
            bottom_spacer: self.bottom_spacer,
            context_lines: if self.all_unchanged_expanded {
                None
            } else {
                self.context_lines
            },
            min_collapsed_lines: self.min_collapsed_lines,
        }
    }

    fn capture_scroll_anchor(&self) -> ScrollAnchor {
        let top = self.list_state.logical_scroll_top();
        if top.item_ix == 0
            && top.offset_in_item <= px(0.5)
            && !self.show_file_headers
            && self.document.files().len() <= 1
        {
            return ScrollAnchor {
                at_top: true,
                primary_line: None,
                alt_line: None,
                file_path: None,
                row_key: String::new(),
                offset_in_item: px(0.0),
            };
        }
        let rows = &self.projected.rows;
        let clamped_ix = top.item_ix.min(rows.len().saturating_sub(1));
        let Some(top_row) = rows.get(clamped_ix) else {
            return ScrollAnchor {
                at_top: true,
                primary_line: None,
                alt_line: None,
                file_path: None,
                row_key: String::new(),
                offset_in_item: px(0.0),
            };
        };
        let file_path = self
            .files_snapshot
            .get(top_row.file_ix)
            .map(|f| f.path.clone())
            .or_else(|| {
                self.document
                    .files()
                    .get(top_row.file_ix)
                    .map(|f| f.path.clone())
            });
        let mut primary_line = None;
        let mut alt_line = None;
        if !matches!(
            top_row.kind,
            crate::document::DisplayRowKind::FileHeader { .. }
        ) {
            for row in rows.iter().skip(clamped_ix) {
                if row.file_ix != top_row.file_ix {
                    break;
                }
                if let Some((p, a)) = row_line_anchors(row, file_path.as_deref()) {
                    primary_line = p;
                    alt_line = a;
                    break;
                }
            }
        }
        ScrollAnchor {
            at_top: false,
            primary_line,
            alt_line,
            file_path,
            row_key: top_row.key.clone(),
            offset_in_item: top.offset_in_item,
        }
    }

    fn sync_files_snapshot(&mut self, dirty_paths: Option<&[&str]>) {
        let Some(dirty_paths) = dirty_paths else {
            self.files_snapshot = self
                .document
                .files()
                .iter()
                .cloned()
                .map(Arc::new)
                .collect();
            return;
        };
        let mut prev_by_path: HashMap<&str, &Arc<DiffDocumentFile>> =
            HashMap::with_capacity(self.files_snapshot.len());
        for arc in self.files_snapshot.iter() {
            prev_by_path.insert(arc.path.as_str(), arc);
        }
        let next: Vec<Arc<DiffDocumentFile>> = self
            .document
            .files()
            .iter()
            .map(|file| {
                let is_dirty = dirty_paths.contains(&file.path.as_str());
                if !is_dirty && let Some(existing) = prev_by_path.get(file.path.as_str()) {
                    Arc::clone(existing)
                } else {
                    Arc::new(file.clone())
                }
            })
            .collect();
        self.files_snapshot = Arc::from(next);
    }

    fn reproject_preserving_scroll(&mut self, reset_to_top: bool) {
        self.reproject_with_dirty(reset_to_top, None);
    }

    fn reproject_with_dirty(&mut self, reset_to_top: bool, dirty_paths: Option<&[&str]>) {
        let anchor_item_ix = self.list_state.logical_scroll_top().item_ix;
        let anchor = (!reset_to_top).then(|| self.capture_scroll_anchor());
        let old_rows = self.projected.rows.clone();
        self.sync_files_snapshot(dirty_paths);
        let projected = project_document_incremental(
            &self.files_snapshot,
            self.document.files(),
            &self.projection_options(),
            &mut self.projection_cache,
        );
        let mut needs_restore = !reset_to_top;
        if reset_to_top {
            self.list_state
                .reset_with_uniform_height(projected.rows.len(), self.estimated_row_height);
        } else {
            let prefix = old_rows
                .iter()
                .zip(&projected.rows)
                .take_while(|(a, b)| a.key == b.key)
                .count();
            let suffix = old_rows
                .iter()
                .rev()
                .zip(projected.rows.iter().rev())
                .take(old_rows.len().min(projected.rows.len()) - prefix)
                .take_while(|(a, b)| a.key == b.key)
                .count();
            let old_len = old_rows.len();
            let new_len = projected.rows.len();
            if prefix < old_len || prefix < new_len {
                let inserted = new_len - prefix - suffix;
                // Only fall back to a full layout reset on complete replacement
                // (prefix == 0 && suffix == 0) with many rows. For partial edits
                // and progressive multi-file appends, `splice` preserves measured
                // heights for existing rows and prevents scroll jitter.
                if prefix == 0 && suffix == 0 && inserted > LARGE_SPLICE_RESET_THRESHOLD {
                    self.list_state
                        .reset_with_uniform_height(new_len, self.estimated_row_height);
                } else {
                    self.list_state.splice(prefix..old_len - suffix, inserted);
                }
                // Pure appends strictly below the current scroll top need no
                // `scroll_to` adjustment.
                if prefix > anchor_item_ix {
                    needs_restore = false;
                }
            } else {
                needs_restore = false;
            }
        }
        self.projected = Arc::new(projected);
        self.doc_revision = self.doc_revision.wrapping_add(1);
        if needs_restore && let Some(anchor) = anchor {
            self.restore_scroll_anchor(&anchor);
        }
        self.last_sticky_path = self.sticky_file().map(|(_, p)| p);
    }

    #[cfg(test)]
    pub(crate) fn estimated_row_height(&self) -> Pixels {
        self.estimated_row_height
    }

    /// Re-applies uniform height hints when row height changes or after GPUI's
    /// `List::prepaint` wipes `size_hint` on first layout / width resize.
    pub(crate) fn sync_layout_metrics(
        &mut self,
        row_height: Pixels,
        list_width: Pixels,
        list_height: Pixels,
    ) -> bool {
        let height_changed = (self.estimated_row_height - row_height).abs() > px(0.5);
        let width_changed =
            list_width > px(0.0) && (self.last_list_width - list_width).abs() > px(0.5);
        let list_height_changed =
            list_height > px(0.0) && (self.last_list_height - list_height).abs() > px(0.5);
        if !height_changed && !width_changed && !list_height_changed {
            return false;
        }
        if list_height > px(0.0) {
            self.last_list_height = list_height;
        }
        if !height_changed && !width_changed {
            if matches!(
                self.projected.rows.last().map(|r| &r.kind),
                Some(crate::document::DisplayRowKind::BottomSpacer)
            ) {
                let last = self.projected.rows.len() - 1;
                self.list_state.remeasure_items(last..last + 1);
            }
            return true;
        }
        let anchor = self.capture_scroll_anchor();
        self.estimated_row_height = row_height;
        if list_width > px(0.0) {
            self.last_list_width = list_width;
        }
        self.list_state
            .reset_with_uniform_height(self.projected.rows.len(), row_height);
        self.restore_scroll_anchor(&anchor);
        true
    }

    fn restore_scroll_anchor(&self, anchor: &ScrollAnchor) {
        if self.projected.rows.is_empty() {
            return;
        }
        if anchor.at_top {
            self.list_state.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            });
            return;
        }
        if let Some(row_ix) = anchor
            .primary_line
            .as_ref()
            .and_then(|p| self.projected.row_for_line(p))
            .or_else(|| {
                anchor
                    .alt_line
                    .as_ref()
                    .and_then(|p| self.projected.row_for_line(p))
            })
            .or_else(|| {
                self.projected
                    .rows
                    .iter()
                    .position(|r| r.key == anchor.row_key)
            })
        {
            self.list_state.scroll_to(ListOffset {
                item_ix: row_ix,
                offset_in_item: anchor.offset_in_item,
            });
            return;
        }
        if let Some(path) = anchor.file_path.as_deref()
            && let Some((hdr_ix, _)) = self
                .projected
                .file_header_rows
                .iter()
                .find(|(_, p)| p == path)
        {
            let offset = if anchor.offset_in_item <= px(0.5) {
                px(0.0)
            } else {
                anchor.offset_in_item
            };
            self.list_state.scroll_to(ListOffset {
                item_ix: *hdr_ix,
                offset_in_item: offset,
            });
            return;
        }
        let fallback = self
            .list_state
            .logical_scroll_top()
            .item_ix
            .min(self.projected.rows.len().saturating_sub(1));
        self.list_state.scroll_to(ListOffset {
            item_ix: fallback,
            offset_in_item: px(0.0),
        });
    }

    /// Synchronizes variable-height inline widget anchors without resetting
    /// scroll or mutating `ListState` when the anchor set has not changed.
    pub fn sync_inline_anchors(&mut self, anchors: &[DiffInlineSlotAnchor]) -> bool {
        let mut sorted = anchors.to_vec();
        sorted.sort();
        if sorted == self.inline_anchors_key {
            return false;
        }
        self.inline_anchors_key = sorted;
        self.reproject_with_dirty(false, Some(&[]));
        true
    }

    pub fn set_document(&mut self, mut document: DiffDocument, cx: &mut Context<Self>) {
        let collapsed_paths: std::collections::HashSet<String> = self
            .document
            .files()
            .iter()
            .filter(|f| f.collapsed)
            .map(|f| f.path.clone())
            .collect();
        let unit = self.inline_unit;
        let max_len = self.inline_max_line_length;
        for file in document.files_mut() {
            if collapsed_paths.contains(&file.path) {
                file.collapsed = true;
            }
            file.recompute_inline_highlights_with_limit(unit, max_len);
        }
        self.show_file_headers = document.files().len() > 1;
        self.document = document;
        self.h_scroll.reset();
        self.selection = None;
        self.text_caret = None;
        self.gutter_drag = None;
        self.line_number_drag = None;
        self.text_drag = None;
        self.caret_blink.stop(cx);
        self.reproject_preserving_scroll(true);
        cx.notify();
    }

    pub fn set_files(&mut self, files: Vec<DiffDocumentFile>, cx: &mut Context<Self>) {
        self.set_document(DiffDocument::new(files), cx);
    }

    /// Appends additional diff files while preserving the reader's current
    /// scroll position and selection. Used by progressive multi-file loading.
    pub fn append_files(&mut self, mut files: Vec<DiffDocumentFile>, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        let unit = self.inline_unit;
        let max_len = self.inline_max_line_length;
        for file in &mut files {
            file.recompute_inline_highlights_with_limit(unit, max_len);
        }
        let dirty: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
        let dirty_refs: Vec<&str> = dirty.iter().map(String::as_str).collect();
        self.document.extend_files(files);
        if self.document.files().len() > 1 {
            self.show_file_headers = true;
        }
        self.reproject_with_dirty(false, Some(&dirty_refs));
        cx.notify();
    }

    /// Appends additional diff files and orders all document files according to
    /// `canonical_order` while preserving the reader's scroll anchor.
    pub fn append_files_ordered(
        &mut self,
        mut files: Vec<DiffDocumentFile>,
        canonical_order: &[String],
        cx: &mut Context<Self>,
    ) {
        if files.is_empty() {
            return;
        }
        let unit = self.inline_unit;
        let max_len = self.inline_max_line_length;
        for file in &mut files {
            file.recompute_inline_highlights_with_limit(unit, max_len);
        }
        let dirty: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
        let dirty_refs: Vec<&str> = dirty.iter().map(String::as_str).collect();
        self.document.extend_files(files);
        if self.document.files().len() > 1 {
            self.show_file_headers = true;
        }
        self.document.sort_files_by_order(canonical_order);
        self.reproject_with_dirty(false, Some(&dirty_refs));
        cx.notify();
    }

    /// Reorders existing document files according to `canonical_order` while
    /// preserving the reader's scroll anchor.
    pub fn reorder_files(&mut self, canonical_order: &[String], cx: &mut Context<Self>) {
        if self.document.files().len() <= 1 {
            return;
        }
        self.document.sort_files_by_order(canonical_order);
        self.reproject_with_dirty(false, Some(&[]));
        cx.notify();
    }

    pub fn set_inline_unit(&mut self, unit: Option<DiffInlineUnit>, cx: &mut Context<Self>) {
        if self.inline_unit == unit {
            return;
        }
        self.inline_unit = unit;
        let max_len = self.inline_max_line_length;
        for file in self.document.files_mut() {
            file.recompute_inline_highlights_with_limit(unit, max_len);
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn set_inline_max_line_length(&mut self, length: usize, cx: &mut Context<Self>) {
        if self.inline_max_line_length == length {
            return;
        }
        self.inline_max_line_length = length;
        let unit = self.inline_unit;
        for file in self.document.files_mut() {
            file.recompute_inline_highlights_with_limit(unit, length);
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn set_expansion_lines(&mut self, lines: usize, cx: &mut Context<Self>) {
        let next = lines.max(1);
        if self.expansion_lines == next {
            return;
        }
        self.expansion_lines = next;
        cx.notify();
    }

    pub fn set_min_collapsed_lines(&mut self, lines: usize, cx: &mut Context<Self>) {
        let next = lines.max(1);
        if self.min_collapsed_lines == next {
            return;
        }
        self.min_collapsed_lines = next;
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn set_context_lines(&mut self, lines: Option<usize>, cx: &mut Context<Self>) {
        let want_full = lines.is_none();
        self.context_lines = lines;
        self.all_unchanged_expanded = want_full;
        self.full_context = want_full;
        for file in self.document.files_mut() {
            if want_full {
                file.expand_all_context();
            } else {
                file.collapse_all_context();
            }
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn expand_unchanged(&mut self, cx: &mut Context<Self>) {
        self.all_unchanged_expanded = true;
        self.full_context = true;
        for file in self.document.files_mut() {
            file.expand_all_context();
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn collapse_unchanged(&mut self, cx: &mut Context<Self>) {
        self.all_unchanged_expanded = false;
        self.full_context = self.context_lines.is_none();
        for file in self.document.files_mut() {
            file.collapse_all_context();
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn set_syntax_highlighter<F>(&mut self, highlighter: F, cx: &mut Context<Self>)
    where
        F: Fn(&str, &str) -> Vec<(Range<usize>, HighlightStyle)> + 'static,
    {
        self.custom_highlighter = Some(Rc::new(highlighter));
        self.custom_hl_cache.borrow_mut().clear();
        self.doc_revision = self.doc_revision.wrapping_add(1);
        cx.notify();
    }

    pub fn clear_syntax_highlighter(&mut self, cx: &mut Context<Self>) {
        if self.custom_highlighter.take().is_some() {
            self.custom_hl_cache.borrow_mut().clear();
            self.doc_revision = self.doc_revision.wrapping_add(1);
            cx.notify();
        }
    }

    pub fn toggle_file_viewed(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let next_viewed = self.document.file(path).is_some_and(|f| !f.viewed);
        if !self.document.set_file_viewed(path, next_viewed) {
            return false;
        }
        let scrolled_in_file = next_viewed && self.is_scrolled_inside_file(path);
        self.reproject_with_dirty(false, Some(&[path]));
        if scrolled_in_file {
            self.scroll_to_file_header_top(path);
        }
        cx.emit(NativeDiffEvent::FileViewedToggled {
            path: path.to_owned(),
            viewed: next_viewed,
        });
        cx.notify();
        true
    }

    fn is_scrolled_inside_file(&self, path: &str) -> bool {
        let top = self.list_state.logical_scroll_top().item_ix;
        self.projected
            .rows
            .get(top)
            .and_then(|r| self.document.files().get(r.file_ix))
            .is_some_and(|f| f.path == path)
    }

    fn scroll_to_file_header_top(&self, path: &str) {
        if let Some((hdr_ix, _)) = self
            .projected
            .file_header_rows
            .iter()
            .find(|(_, p)| p == path)
        {
            self.list_state.scroll_to(ListOffset {
                item_ix: *hdr_ix,
                offset_in_item: px(0.0),
            });
        }
    }

    pub fn toggle_file_collapsed(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let will_collapse = self.document.file(path).is_some_and(|f| !f.collapsed);
        let scrolled_in_file = will_collapse && self.is_scrolled_inside_file(path);
        if !self.document.toggle_file_collapsed(path) {
            return false;
        }
        self.reproject_with_dirty(false, Some(&[path]));
        if scrolled_in_file {
            self.scroll_to_file_header_top(path);
        }
        cx.notify();
        true
    }

    pub fn set_file_collapsed(
        &mut self,
        path: &str,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(file) = self
            .document
            .files_mut()
            .iter_mut()
            .find(|f| f.path == path)
        else {
            return false;
        };
        if file.collapsed == collapsed {
            return false;
        }
        let scrolled_in_file = collapsed && self.is_scrolled_inside_file(path);
        if let Some(f) = self
            .document
            .files_mut()
            .iter_mut()
            .find(|f| f.path == path)
        {
            f.collapsed = collapsed;
        }
        self.reproject_with_dirty(false, Some(&[path]));
        if scrolled_in_file {
            self.scroll_to_file_header_top(path);
        }
        cx.notify();
        true
    }

    pub fn set_all_files_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        let mut changed = false;
        for file in self.document.files_mut() {
            if file.collapsed != collapsed {
                file.collapsed = collapsed;
                changed = true;
            }
        }
        if changed {
            self.reproject_preserving_scroll(false);
            cx.notify();
        }
    }

    pub fn is_file_collapsed(&self, path: &str) -> bool {
        self.document.file(path).is_some_and(|f| f.collapsed)
    }

    pub fn expand_context(
        &mut self,
        file_ix: usize,
        gap_ix: usize,
        direction: ExpandDirection,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = self.document.files().get(file_ix).map(|f| f.path.clone()) else {
            return false;
        };
        if self.document.expand_context_gap(file_ix, gap_ix, direction) {
            self.reproject_with_dirty(false, Some(&[path.as_str()]));
            cx.emit(NativeDiffEvent::ExpandContext {
                path,
                gap_ix,
                direction,
            });
            cx.notify();
            return true;
        }
        cx.emit(NativeDiffEvent::ExpandContext {
            path,
            gap_ix,
            direction,
        });
        false
    }

    pub fn expand_in_hunk_fold(
        &mut self,
        file_ix: usize,
        hunk_ix: usize,
        fold_start: usize,
        total_foldable: usize,
        direction: ExpandDirection,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = self.document.files().get(file_ix).map(|f| f.path.clone()) else {
            return false;
        };
        if self.document.expand_in_hunk_fold(
            file_ix,
            hunk_ix,
            fold_start,
            total_foldable,
            direction,
        ) {
            self.reproject_with_dirty(false, Some(&[path.as_str()]));
            cx.notify();
            return true;
        }
        false
    }

    pub fn inject_expanded_gap(
        &mut self,
        file_ix: usize,
        gap_ix: usize,
        lines: Vec<DiffSourceLine>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = self.document.files().get(file_ix).map(|f| f.path.clone()) else {
            return false;
        };
        if !self.document.inject_expanded_gap(file_ix, gap_ix, lines) {
            return false;
        }
        self.reproject_with_dirty(false, Some(&[path.as_str()]));
        cx.notify();
        true
    }
}
