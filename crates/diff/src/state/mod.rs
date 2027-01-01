mod accessors;
mod editing;
#[cfg(test)]
mod editing_tests;
mod folding;
mod interaction;
mod projection;

pub use editing::EditableCaretMotion;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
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
use self::projection::compute_list_item_count;

pub const DEFAULT_DIFF_SPLIT_RATIO: f32 = 0.5;
pub const DIFF_SPLIT_RATIO_MIN: f32 = 0.15;
pub const DIFF_SPLIT_RATIO_MAX: f32 = 0.85;
const DEFAULT_ESTIMATED_ROW_HEIGHT: Pixels = px(22.0);
const DEFAULT_INLINE_MAX_LINE_LENGTH: usize = 1024;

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

/// Snapshot of the diff viewer's top visible code line and scroll offsets so
/// callers can preserve the exact viewport position across view transitions
/// (such as switching between single-file and multi-file diff views).
#[derive(Clone, Debug)]
pub struct DiffViewportAnchor {
    pub(crate) at_top: bool,
    pub(crate) primary_line: Option<DiffLinePosition>,
    pub(crate) alt_line: Option<DiffLinePosition>,
    pub(crate) file_path: Option<String>,
    pub(crate) row_key: String,
    pub(crate) offset_in_item: Pixels,
    pub(crate) horizontal_scroll_x: Pixels,
}

impl DiffViewportAnchor {
    pub fn file_path(&self) -> Option<&str> {
        self.file_path.as_deref()
    }
}

type ScrollAnchor = DiffViewportAnchor;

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
    BuffersChanged {
        side: DiffSide,
        left_text: String,
        right_text: String,
    },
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
    active_hunk_nav_row: Option<usize>,
    hovered_line: Option<DiffLinePosition>,
    gutter_drag: Option<(DiffLinePosition, DiffLinePosition)>,
    line_number_drag: Option<(DiffLinePosition, DiffLinePosition)>,
    text_drag: Option<TextDragMode>,
    split_divider_dragging: bool,
    custom_highlighter: Option<CustomSyntaxHighlighterFn>,
    custom_highlighter_key: Option<usize>,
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
    space_width_cache: RefCell<Option<(gpui_kit::SharedString, u32, Pixels)>>,
    shaped_line_cache: Rc<RefCell<crate::code_cell::ShapedLineCache>>,
    selected_text_cache: RefCell<Option<(u64, DiffSelection, String)>>,
    search_by_line_cache: RefCell<Option<(u64, u64, Rc<crate::row_chrome::SearchByLineMap>)>>,
    ongoing_scroll: Rc<RefCell<OngoingScroll>>,
    inline_anchors_key: Vec<DiffInlineSlotAnchor>,
    focus_handle: FocusHandle,
    pub(crate) caret_blink: DiffCaretBlink,
    pub(crate) focus_sub_window: Option<WindowId>,
    pub(crate) focus_subscriptions: Vec<Subscription>,
    pub(crate) window_active_override: bool,
    pub(crate) editable: Option<editing::EditableDiffState>,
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
        let initial_item_count =
            compute_list_item_count(&projected, px(0.0), DEFAULT_ESTIMATED_ROW_HEIGHT);
        let list_state = ListState::new(initial_item_count, ListAlignment::Top, px(240.0))
            .with_uniform_item_height(DEFAULT_ESTIMATED_ROW_HEIGHT);
        let weak = cx.entity().downgrade();
        list_state.set_scroll_handler(move |_, _, cx| {
            let weak = weak.clone();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |s, cx| {
                    s.on_scroll_activity(cx);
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
            active_hunk_nav_row: None,
            hovered_line: None,
            gutter_drag: None,
            line_number_drag: None,
            text_drag: None,
            split_divider_dragging: false,
            custom_highlighter: None,
            custom_highlighter_key: None,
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
            space_width_cache: RefCell::new(None),
            shaped_line_cache: Rc::new(RefCell::new(crate::code_cell::ShapedLineCache::default())),
            selected_text_cache: RefCell::new(None),
            search_by_line_cache: RefCell::new(None),
            ongoing_scroll: Rc::new(RefCell::new(OngoingScroll::default())),
            inline_anchors_key: Vec::new(),
            focus_handle: cx.focus_handle(),
            caret_blink,
            focus_sub_window: None,
            focus_subscriptions: Vec::new(),
            window_active_override: true,
            editable: None,
            _blink_policy_sub: blink_policy_sub,
        }
    }

    pub(crate) fn cached_search_by_line(
        &self,
        span_highlights: &[crate::overlay::DiffSpanHighlight],
    ) -> Rc<crate::row_chrome::SearchByLineMap> {
        use std::hash::{Hash as _, Hasher as _};
        if span_highlights.is_empty() {
            let mut cache = self.search_by_line_cache.borrow_mut();
            if let Some((rev, fp, map)) = cache.as_ref()
                && *rev == self.doc_revision
                && *fp == 0
            {
                return Rc::clone(map);
            }
            let empty = Rc::new(HashMap::new());
            *cache = Some((self.doc_revision, 0, Rc::clone(&empty)));
            return empty;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        span_highlights.len().hash(&mut hasher);
        for h in span_highlights {
            let pos = h.position();
            pos.path().hash(&mut hasher);
            pos.side().hash(&mut hasher);
            pos.line().hash(&mut hasher);
            h.span().start.hash(&mut hasher);
            h.span().end.hash(&mut hasher);
            h.is_active().hash(&mut hasher);
            if let Some(bg) = h.background() {
                bg.h.to_bits().hash(&mut hasher);
                bg.s.to_bits().hash(&mut hasher);
                bg.l.to_bits().hash(&mut hasher);
                bg.a.to_bits().hash(&mut hasher);
            }
        }
        let fp = hasher.finish().max(1);
        if let Some((rev, cached_fp, map)) = self.search_by_line_cache.borrow().as_ref()
            && *rev == self.doc_revision
            && *cached_fp == fp
        {
            return Rc::clone(map);
        }
        let file_ix_by_path: HashMap<&str, usize> = self
            .files_snapshot
            .iter()
            .enumerate()
            .map(|(ix, f)| (f.path.as_str(), ix))
            .collect();
        let mut map: crate::row_chrome::SearchByLineMap = HashMap::new();
        for h in span_highlights {
            let pos = h.position();
            if let Some(&file_ix) = file_ix_by_path.get(pos.path()) {
                map.entry((file_ix, pos.side(), pos.line()))
                    .or_default()
                    .push((h.span().clone(), h.background(), h.is_active()));
            }
        }
        let rc = Rc::new(map);
        *self.search_by_line_cache.borrow_mut() = Some((self.doc_revision, fp, Rc::clone(&rc)));
        rc
    }

    pub(crate) fn on_scroll_activity(&mut self, cx: &mut Context<Self>) {
        self.active_hunk_nav_row = None;
        let next_sticky = self.sticky_file().map(|(_, p)| p);
        let sticky_changed = next_sticky != self.last_sticky_path;
        if sticky_changed {
            self.last_sticky_path = next_sticky;
        }
        cx.emit(NativeDiffEvent::Scrolled);
        if sticky_changed {
            cx.notify();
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

    pub fn set_show_file_headers(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_file_headers == show {
            return;
        }
        self.show_file_headers = show;
        self.reproject_preserving_scroll(false);
        cx.notify();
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

    /// Synchronizes variable-height inline widget anchors without resetting
    /// scroll or mutating `ListState` when the anchor set has not changed.
    pub fn sync_inline_anchors(&mut self, anchors: &[DiffInlineSlotAnchor]) -> bool {
        if anchors.is_empty() && self.inline_anchors_key.is_empty() {
            return false;
        }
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

    /// Replaces the displayed files and updates mode, inline-diff unit, and
    /// context-folding options in a single projection pass, resetting scroll to top.
    pub fn replace_files_with_options(
        &mut self,
        files: Vec<DiffDocumentFile>,
        mode: DiffMode,
        inline_unit: Option<DiffInlineUnit>,
        context_lines: Option<usize>,
        expand_all: bool,
        cx: &mut Context<Self>,
    ) {
        self.replace_files_inner(
            files,
            mode,
            inline_unit,
            context_lines,
            expand_all,
            false,
            cx,
        );
    }

    /// Replaces the displayed files in-place (for background worktree refreshes
    /// where content changed) while preserving the reader's vertical & horizontal
    /// scroll anchor as well as per-file `collapsed` / `viewed` states.
    pub fn replace_files_preserving_scroll_with_options(
        &mut self,
        files: Vec<DiffDocumentFile>,
        mode: DiffMode,
        inline_unit: Option<DiffInlineUnit>,
        context_lines: Option<usize>,
        expand_all: bool,
        cx: &mut Context<Self>,
    ) {
        self.replace_files_inner(
            files,
            mode,
            inline_unit,
            context_lines,
            expand_all,
            true,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn replace_files_inner(
        &mut self,
        mut files: Vec<DiffDocumentFile>,
        mode: DiffMode,
        inline_unit: Option<DiffInlineUnit>,
        context_lines: Option<usize>,
        expand_all: bool,
        preserve_scroll: bool,
        cx: &mut Context<Self>,
    ) {
        let collapsed_paths: std::collections::HashSet<String> = self
            .document
            .files()
            .iter()
            .filter(|f| f.collapsed)
            .map(|f| f.path.clone())
            .collect();
        let viewed_paths: std::collections::HashSet<String> = self
            .document
            .files()
            .iter()
            .filter(|f| f.viewed)
            .map(|f| f.path.clone())
            .collect();
        let max_len = self.inline_max_line_length;
        for file in &mut files {
            if collapsed_paths.contains(&file.path) {
                file.collapsed = true;
            }
            if viewed_paths.contains(&file.path) {
                file.viewed = true;
            }
            file.recompute_inline_highlights_with_limit(inline_unit, max_len);
            if expand_all {
                file.expand_all_context();
            } else {
                file.collapse_all_context();
            }
        }
        let next_show_file_headers = files.len() > 1;
        let options_changed = self.mode != mode
            || self.inline_unit != inline_unit
            || self.context_lines != context_lines
            || self.all_unchanged_expanded != expand_all
            || self.show_file_headers != next_show_file_headers;
        let unchanged_paths: HashSet<String> = if preserve_scroll {
            let old_by_path: HashMap<&str, &DiffDocumentFile> = self
                .document
                .files()
                .iter()
                .map(|f| (f.path.as_str(), f))
                .collect();
            files
                .iter()
                .filter(|file| {
                    old_by_path.get(file.path.as_str()).is_some_and(|prev| {
                        prev.has_same_diff_content(file)
                            && prev.collapsed == file.collapsed
                            && prev.viewed == file.viewed
                    })
                })
                .map(|file| file.path.clone())
                .collect()
        } else {
            HashSet::new()
        };
        let dirty_paths: Option<Vec<String>> = if preserve_scroll && !options_changed {
            Some(
                files
                    .iter()
                    .filter(|file| !unchanged_paths.contains(&file.path))
                    .map(|file| file.path.clone())
                    .collect(),
            )
        } else {
            None
        };
        let keep_selection = self
            .selection
            .as_ref()
            .is_some_and(|sel| unchanged_paths.contains(sel.path()));
        let keep_caret = self
            .text_caret
            .as_ref()
            .is_some_and(|caret| unchanged_paths.contains(&caret.path));
        self.mode = mode;
        self.inline_unit = inline_unit;
        self.context_lines = context_lines;
        self.all_unchanged_expanded = expand_all;
        self.full_context = expand_all || context_lines.is_none();
        self.show_file_headers = next_show_file_headers;
        self.document = DiffDocument::new(files);
        if !preserve_scroll {
            self.h_scroll.reset();
        }
        if !keep_selection {
            self.selection = None;
        }
        if !keep_caret {
            self.text_caret = None;
            self.caret_blink.stop(cx);
        }
        self.active_hunk_nav_row = None;
        self.gutter_drag = None;
        self.line_number_drag = None;
        self.text_drag = None;
        if let Some(dirty) = dirty_paths.as_deref() {
            let dirty_refs: Vec<&str> = dirty.iter().map(String::as_str).collect();
            self.reproject_with_dirty(false, Some(&dirty_refs));
        } else {
            self.reproject_preserving_scroll(!preserve_scroll);
        }
        cx.notify();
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
        let has_expanded = self
            .document
            .files()
            .iter()
            .any(|f| !f.expanded_gaps.is_empty() || !f.expanded_hunk_folds.is_empty());
        if self.context_lines == lines
            && self.all_unchanged_expanded == want_full
            && self.full_context == want_full
            && (want_full || !has_expanded)
        {
            return;
        }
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
}
