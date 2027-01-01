use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::document::DisplayRowKind;
use crate::labels::DiffLabels;
use crate::overlay::{DiffDecoration, DiffOverlayLayer, DiffSpanHighlight};
use crate::types::{DiffMode, DiffSide, InlineSlotLayout};
use crate::viewport::{
    LINE_NUMBER_PAD_X, line_number_column_width, unified_line_number_column_width,
};
use gpui_kit::base::{OngoingScrollExt as _, ScrollBounce};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Axis, Bounds, ClipboardItem, DispatchPhase, ElementId, ElementInputHandler, Empty, Entity,
    HitboxBehavior, MouseButton, Pixels, ScrollEvent, Window, canvas, div, list, px, relative,
};

use super::auto_scroll::selection_auto_scroll;
use super::h_scrollbar::linked_horizontal_metrics;
use super::line_render::{
    ExpandContextCallback, FileViewedCallback, GutterAddCommentCallback, HunkActionRenderFn,
    LineClickCallback, LineHoverCallback, SplitRatioChangeCallback, TextHoverCallback,
    render_split_line, render_unified_line,
};
use super::overview::render_overview_strip;
use super::row_chrome::{
    ListRowAutoscrollGuard, NativeDiffRowContext, SearchByLineMap, render_collapsed_context,
    render_file_header, render_hunk_header, render_inline_widget_row, render_notice_row,
};
use super::state::{EditableCaretMotion, NativeDiffState};

/// Stateless `RenderOnce` element backed by retained [`NativeDiffState`].
///
/// Renders single- or multi-file diffs using `gpui_kit::list` for native
/// variable-height virtualization so inline comment threads, suggestion blocks,
/// and composers flow naturally with stable scroll anchoring.
#[derive(IntoElement)]
pub struct NativeDiff {
    state: Entity<NativeDiffState>,
    overlay: Option<DiffOverlayLayer>,
    span_highlights: Vec<DiffSpanHighlight>,
    decorations: Vec<DiffDecoration>,
    font_size: Option<Pixels>,
    labels: DiffLabels,
    show_add_comment_gutter: bool,
    show_overview_strip: bool,
    inline_slot_layout: InlineSlotLayout,
    render_hunk_actions: Option<HunkActionRenderFn>,
    on_line_click: Option<LineClickCallback>,
    on_line_hover: Option<LineHoverCallback>,
    on_text_hover: Option<TextHoverCallback>,
    on_split_ratio_change: Option<SplitRatioChangeCallback>,
    on_expand_context: Option<ExpandContextCallback>,
    on_gutter_add_comment: Option<GutterAddCommentCallback>,
    on_file_viewed_toggle: Option<FileViewedCallback>,
}

impl NativeDiff {
    pub fn new(state: &Entity<NativeDiffState>) -> Self {
        Self {
            state: state.clone(),
            overlay: None,
            span_highlights: Vec::new(),
            decorations: Vec::new(),
            font_size: None,
            labels: DiffLabels::default(),
            show_add_comment_gutter: false,
            show_overview_strip: true,
            inline_slot_layout: InlineSlotLayout::default(),
            render_hunk_actions: None,
            on_line_click: None,
            on_line_hover: None,
            on_text_hover: None,
            on_split_ratio_change: None,
            on_expand_context: None,
            on_gutter_add_comment: None,
            on_file_viewed_toggle: None,
        }
    }

    pub fn overlay(mut self, overlay: Option<DiffOverlayLayer>) -> Self {
        self.overlay = overlay;
        self
    }

    pub fn span_highlights(mut self, highlights: Vec<DiffSpanHighlight>) -> Self {
        self.span_highlights = highlights;
        self
    }

    pub fn decorations(mut self, decorations: Vec<DiffDecoration>) -> Self {
        self.decorations = decorations;
        self
    }

    pub fn font_size(mut self, font_size: Pixels) -> Self {
        self.font_size = Some(font_size);
        self
    }

    pub fn labels(mut self, labels: DiffLabels) -> Self {
        self.labels = labels;
        self
    }

    pub fn show_add_comment_gutter(mut self, show: bool) -> Self {
        self.show_add_comment_gutter = show;
        self
    }

    pub fn show_overview_strip(mut self, show: bool) -> Self {
        self.show_overview_strip = show;
        self
    }

    pub fn inline_slot_layout(mut self, layout: InlineSlotLayout) -> Self {
        self.inline_slot_layout = layout;
        self
    }

    pub fn render_hunk_actions(mut self, renderer: HunkActionRenderFn) -> Self {
        self.render_hunk_actions = Some(renderer);
        self
    }

    pub fn on_line_click(mut self, callback: LineClickCallback) -> Self {
        self.on_line_click = Some(callback);
        self
    }

    pub fn on_line_hover(mut self, callback: LineHoverCallback) -> Self {
        self.on_line_hover = Some(callback);
        self
    }

    pub fn on_text_hover(mut self, callback: TextHoverCallback) -> Self {
        self.on_text_hover = Some(callback);
        self
    }

    pub fn on_split_ratio_change(mut self, callback: SplitRatioChangeCallback) -> Self {
        self.on_split_ratio_change = Some(callback);
        self
    }

    pub fn on_expand_context(mut self, callback: ExpandContextCallback) -> Self {
        self.on_expand_context = Some(callback);
        self
    }

    pub fn on_gutter_add_comment(mut self, callback: GutterAddCommentCallback) -> Self {
        self.on_gutter_add_comment = Some(callback);
        self
    }

    pub fn on_file_viewed_toggle(mut self, callback: FileViewedCallback) -> Self {
        self.on_file_viewed_toggle = Some(callback);
        self
    }
}

impl RenderOnce for NativeDiff {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let colors = theme.colors;
        let font_family = theme.mono_font_family.clone();
        let font_size = self
            .font_size
            .unwrap_or_else(|| window.rem_size() * (f32::from(theme.mono_font_size) / 16.0));
        let row_height = (font_size * 1.6).max(window.rem_size() * 1.125);
        let hl_theme_arc = theme.highlight_theme.clone();
        let space_width = self.state.read(cx).cached_space_width(
            &font_family,
            font_size,
            colors.foreground,
            window,
        );

        let anchors = self
            .overlay
            .as_ref()
            .map(|o| o.inline_anchors.as_slice())
            .unwrap_or(&[]);
        self.state.update(cx, |s, cx| {
            s.sync_inline_anchors(anchors);
            let list_size = s.list_state().viewport_bounds().size;
            s.sync_layout_metrics(row_height, list_size.width, list_size.height);
            s.ensure_focus_subscriptions(window, cx);
            let focused = s.focus_handle().is_focused(window);
            s.sync_caret_focus(focused);
        });

        let (
            projected,
            list_state,
            mode,
            split_ratio,
            show_file_headers,
            expansion_lines,
            horizontal_scroll_x,
            h_scroll,
            hovered_line,
            selection,
            text_caret,
            caret_blink_visible,
            cursor,
            focus_handle,
            highlighters,
            shaped_line_cache,
            ongoing_scroll,
            sticky_info,
            files_rc,
            last_list_width,
            last_list_height,
            has_bottom_spacer,
            non_spacer_count,
            bottom_spacer_height,
            bottom_spacer_slots,
        ) = {
            let s = self.state.read(cx);
            let files_arc = s.files_arc();
            let sticky_info = s
                .sticky_file_with_index()
                .and_then(|(row_ix, file_ix, path)| {
                    let f = files_arc.get(file_ix)?;
                    Some((
                        row_ix,
                        path,
                        f.old_path.clone(),
                        f.status,
                        f.added,
                        f.removed,
                        f.viewed,
                        f.collapsed,
                    ))
                });
            (
                s.projected().clone(),
                s.list_state().clone(),
                s.mode(),
                s.split_ratio(),
                s.show_file_headers(),
                s.expansion_lines(),
                s.horizontal_scroll_x(),
                s.horizontal_scroll_handle(),
                s.hovered_line().cloned(),
                s.selection().cloned(),
                s.text_caret().cloned(),
                s.is_caret_visible(),
                s.cursor().cloned(),
                s.focus_handle().clone(),
                s.prepared_highlighters(&hl_theme_arc),
                s.shaped_line_cache(),
                s.ongoing_scroll(),
                sticky_info,
                files_arc,
                s.last_list_width(),
                s.last_list_height(),
                s.has_bottom_spacer(),
                s.non_spacer_row_count(),
                s.bottom_spacer_height_px(),
                s.bottom_spacer_slot_count(),
            )
        };
        let caret_visible = focus_handle.is_focused(window) && caret_blink_visible;
        let is_editable = self.state.read(cx).is_editable();

        let mut decorations = self.decorations;
        let mut marker_set = HashSet::new();
        let mut render_gutter_marker = None;
        let mut gutter_lanes = Vec::new();
        let mut render_inline_widget = None;
        let mut render_file_header_action = None;
        let mut render_line_trailing = None;
        let mut overlay_gutter_add = None;
        if let Some(overlay) = self.overlay {
            decorations.extend(overlay.decorations);
            marker_set.extend(overlay.marker_positions);
            render_gutter_marker = Some(overlay.render_gutter_marker);
            gutter_lanes = overlay.gutter_lanes;
            render_inline_widget = overlay.render_inline_widget;
            render_file_header_action = overlay.render_file_header_action;
            render_line_trailing = overlay.render_line_trailing;
            overlay_gutter_add = overlay.on_gutter_add_comment;
        }
        let effective_gutter_add = self.on_gutter_add_comment.or(overlay_gutter_add);
        let show_add_comment_gutter =
            self.show_add_comment_gutter || effective_gutter_add.is_some();

        let mut search_by_line: SearchByLineMap = HashMap::new();
        if !self.span_highlights.is_empty() {
            let file_ix_by_path: HashMap<&str, usize> = files_rc
                .iter()
                .enumerate()
                .map(|(ix, f)| (f.path.as_str(), ix))
                .collect();
            for h in &self.span_highlights {
                let pos = h.position();
                if let Some(&file_ix) = file_ix_by_path.get(pos.path()) {
                    search_by_line
                        .entry((file_ix, pos.side(), pos.line()))
                        .or_default()
                        .push((h.span().clone(), h.background(), h.is_active()));
                }
            }
        }

        let active_guide_block = cursor.as_ref().and_then(|c| {
            if projected.side_indents.is_empty() {
                return None;
            }
            let file_ix = projected
                .row_for_line(c)
                .and_then(|ix| projected.rows.get(ix))
                .map(|row| row.file_ix)
                .or_else(|| files_rc.iter().position(|f| f.path == c.path()))?;
            let meta = projected.side_indents.get(&(file_ix, c.side()))?;
            let (level, range) = meta.active_block_for_line(c.line())?;
            Some((file_ix, c.side(), level, range))
        });

        let max_line = projected.max_line_number.max(1);
        let line_num_w = line_number_column_width(max_line, font_size);
        let unified_line_num_w = unified_line_number_column_width(max_line, font_size);
        let (is_gutter_dragging, is_text_dragging) = {
            let s = self.state.read(cx);
            (s.is_gutter_dragging(), s.is_text_dragging())
        };
        let extra_lanes_w: Pixels = gutter_lanes
            .iter()
            .fold(px(0.0), |acc, lane| acc + lane.width);
        let annotation_gutter_w = if show_add_comment_gutter || !marker_set.is_empty() {
            super::row_chrome::ANNOTATION_GUTTER_WIDTH
        } else {
            px(0.0)
        };
        let gutter_unified_w =
            extra_lanes_w + annotation_gutter_w + unified_line_num_w * 2.0 + px(14.0);
        let gutter_split_w = extra_lanes_w + annotation_gutter_w + line_num_w + px(14.0);
        let total_w_for_bar = list_state.viewport_bounds().size.width;

        let row_ctx = Rc::new(NativeDiffRowContext {
            state: self.state.clone(),
            row_height,
            font_family,
            font_size,
            space_width,
            labels: self.labels,
            colors,
            mode,
            horizontal_scroll_x,
            split_ratio,
            line_num_w,
            unified_line_num_w,
            annotation_gutter_w,
            line_num_pad_x: LINE_NUMBER_PAD_X,
            is_gutter_dragging,
            is_text_dragging,
            inline_slot_layout: self.inline_slot_layout,
            viewport_width: total_w_for_bar,
            expansion_lines,
            show_add_comment_gutter,
            hovered_line,
            selection,
            text_caret,
            caret_visible,
            cursor,
            marker_set: Rc::new(marker_set),
            render_gutter_marker,
            gutter_lanes: Rc::new(gutter_lanes),
            render_inline_widget,
            render_file_header_action,
            render_line_trailing,
            render_hunk_actions: self.render_hunk_actions,
            on_expand_context: self.on_expand_context,
            on_file_viewed_toggle: self.on_file_viewed_toggle,
            on_line_click: self.on_line_click,
            on_line_hover: self.on_line_hover.clone(),
            on_text_hover: self.on_text_hover,
            decorations: Rc::new(decorations),
            search_by_line: Rc::new(search_by_line),
            highlighters,
            shaped_line_cache,
            projected: projected.clone(),
            active_guide_block,
        });

        let sticky_header_el = sticky_info.map(
            |(_hdr_row, path, old_path, status, added, removed, viewed, collapsed)| {
                render_file_header(
                    &format!("sticky:{path}"),
                    &path,
                    old_path.as_deref(),
                    status,
                    added,
                    removed,
                    viewed,
                    collapsed,
                    false,
                    &row_ctx,
                    window,
                    cx,
                )
            },
        );

        let has_sticky_header = sticky_header_el.is_some();

        let approx_char_w = (f32::from(font_size) * 0.62).max(6.0);
        let content_unified_w = px(projected.max_code_chars as f32 * approx_char_w + 16.0);
        let content_left_w = px(projected.max_left_chars as f32 * approx_char_w + 16.0);
        let content_right_w = px(projected.max_right_chars as f32 * approx_char_w + 16.0);
        let (max_scroll_bar, _) = linked_horizontal_metrics(
            content_unified_w,
            content_left_w,
            content_right_w,
            total_w_for_bar,
            gutter_unified_w,
            gutter_split_w,
            mode,
            split_ratio,
        );
        h_scroll.sync_metrics(list_state.viewport_bounds(), max_scroll_bar);

        let row_ctx_for_list = Rc::clone(&row_ctx);
        let projected_for_list = projected.clone();
        let files_for_list = files_rc;
        let list_state_for_guard = list_state.clone();
        let state_for_guard = self.state.downgrade();
        // Capture scroll top before entering `list(...)`: GPUI holds a mutable
        // `RefCell` borrow on `ListState` while invoking item render closures.
        let scroll_top = list_state.logical_scroll_top();
        let list_el = list(list_state.clone(), move |ix, window, cx| {
            if has_bottom_spacer && ix >= non_spacer_count {
                let slot_ix = ix - non_spacer_count;
                let slot_h = if slot_ix + 1 < bottom_spacer_slots {
                    row_height
                } else {
                    (bottom_spacer_height - row_height * slot_ix as f32).max(px(0.0))
                };
                return div()
                    .id(("nd-bottom-spacer", slot_ix))
                    .w_full()
                    .h(slot_h)
                    .into_any_element();
            }
            let Some(row) = projected_for_list.rows.get(ix) else {
                return div().into_any_element();
            };
            let Some(file) = files_for_list.get(row.file_ix) else {
                return div().into_any_element();
            };
            let seq_ix = projected_for_list.seq_indices.get(ix).copied().unwrap_or(0);
            let row_el = match &row.kind {
                DisplayRowKind::FileHeader {
                    path,
                    old_path,
                    status,
                    added,
                    removed,
                    viewed,
                    collapsed,
                } => {
                    let flush_with_toolbar = ix == 0
                        || (scroll_top.item_ix == ix && scroll_top.offset_in_item <= px(0.5));
                    render_file_header(
                        &row.key,
                        path,
                        old_path.as_deref(),
                        *status,
                        *added,
                        *removed,
                        *viewed,
                        *collapsed,
                        !flush_with_toolbar,
                        &row_ctx_for_list,
                        window,
                        cx,
                    )
                }
                DisplayRowKind::HunkHeader {
                    hunk_ix, header, ..
                } => render_hunk_header(
                    &row.key,
                    row.file_ix,
                    *hunk_ix,
                    header,
                    &row_ctx_for_list,
                    window,
                    cx,
                ),
                DisplayRowKind::CollapsedContext {
                    gap_ix,
                    hunk_fold,
                    hidden_lines,
                    can_expand_up,
                    can_expand_down,
                    ..
                } => render_collapsed_context(
                    &row.key,
                    row.file_ix,
                    *gap_ix,
                    *hunk_fold,
                    *hidden_lines,
                    *can_expand_up,
                    *can_expand_down,
                    &row_ctx_for_list,
                ),
                DisplayRowKind::UnifiedLine {
                    kind,
                    old_line,
                    new_line,
                    text,
                    word_highlights,
                    ..
                } => render_unified_line(
                    &row.key,
                    row.file_ix,
                    seq_ix,
                    file,
                    *kind,
                    *old_line,
                    *new_line,
                    text.as_ref(),
                    word_highlights,
                    &row_ctx_for_list,
                    window,
                    cx,
                ),
                DisplayRowKind::SplitLine { left, right, .. } => render_split_line(
                    &row.key,
                    row.file_ix,
                    file,
                    left.as_ref(),
                    right.as_ref(),
                    &row_ctx_for_list,
                    window,
                    cx,
                ),
                DisplayRowKind::InlineWidget { anchor } => {
                    render_inline_widget_row(&row.key, anchor, &row_ctx_for_list, window, cx)
                }
                DisplayRowKind::Notice {
                    is_binary,
                    is_large,
                    ..
                } => render_notice_row(&row.key, *is_binary, *is_large, &row_ctx_for_list),
                DisplayRowKind::BottomSpacer => div()
                    .id(ElementId::Name("nd-bottom-spacer".into()))
                    .w_full()
                    .h(bottom_spacer_height)
                    .into_any_element(),
            };
            ListRowAutoscrollGuard::new(
                row_el,
                list_state_for_guard.clone(),
                state_for_guard.clone(),
            )
            .into_any_element()
        })
        .size_full()
        .when(!show_file_headers, |el| {
            el.pt(crate::viewport::CODE_VIEW_PADDING_Y)
        });

        let split_bounds = Rc::new(Cell::new(Bounds::default()));
        let split_bounds_canvas = Rc::clone(&split_bounds);
        let split_bounds_move = Rc::clone(&split_bounds);
        let split_bounds_up = Rc::clone(&split_bounds);
        let split_bounds_divider_up = Rc::clone(&split_bounds);
        let ratio_from_bounds = |x: Pixels, bounds: Bounds<Pixels>| {
            let width = f32::from(bounds.size.width);
            if width <= 1.0 {
                None
            } else {
                Some(super::state::sanitize_split_ratio(
                    f32::from(x - bounds.left()) / width,
                ))
            }
        };

        let bottom_spacer_rows = if has_bottom_spacer && row_height > px(0.0) {
            (f32::from(bottom_spacer_height) / f32::from(row_height)).max(0.0)
        } else {
            0.0
        };
        let overview_strip_el = self
            .show_overview_strip
            .then(|| {
                render_overview_strip(
                    &projected,
                    &self.state,
                    &list_state,
                    row_height,
                    bottom_spacer_rows,
                    colors,
                )
            })
            .flatten();

        let state_bounce = self.state.clone();
        let bounce_el = ScrollBounce::new("nd-scroll-bounce", &list_state, list_el)
            // Let `gpui::list` handle vertical wheel events in the bubble phase
            // so sibling `Scrollbar::vertical` observes user scroll activity and
            // `Shift+Wheel` reaches the horizontal scroll listener below.
            .scroll_wheel(false)
            .on_scroll(move |_, cx| {
                state_bounce.update(cx, |s, cx| {
                    s.on_scroll_activity(cx);
                });
            });

        let state_wheel = self.state.clone();
        let state_for_input = self.state.clone();
        let focus_handle_for_input = focus_handle.clone();
        let h_scroll_for_canvas = h_scroll.clone();
        let state_up = self.state.clone();
        let state_root_down = self.state.clone();
        let split_bounds_root_down = Rc::clone(&split_bounds);
        let state_root_move = self.state.clone();
        let state_key = self.state.clone();
        let on_gutter_add = effective_gutter_add;
        let state_divider = self.state.clone();
        let state_divider_up = self.state.clone();
        let on_split_change = self.on_split_ratio_change.clone();
        let on_split_move = self.on_split_ratio_change.clone();
        let on_split_up = self.on_split_ratio_change.clone();
        let on_split_divider_up = self.on_split_ratio_change;
        let on_hover_exit = self.on_line_hover;
        let state_hover_exit = self.state.clone();

        let state_up_out = state_up.clone();
        let split_bounds_up_out = split_bounds_up.clone();
        let on_split_up_out = on_split_up.clone();
        let on_gutter_add_out = on_gutter_add.clone();

        div()
            .id("native-diff-root")
            .key_context(if is_editable { "Diff EditableDiff" } else { "Diff" })
            .track_focus(&focus_handle)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(colors.background)
            .text_color(colors.foreground)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                if !is_editable {
                    return;
                }
                let side = if mode == DiffMode::Split {
                    let bounds = split_bounds_root_down.get();
                    let divider_x = bounds.left() + bounds.size.width * split_ratio;
                    if event.position.x <= divider_x {
                        DiffSide::Original
                    } else {
                        DiffSide::Modified
                    }
                } else {
                    DiffSide::Modified
                };
                state_root_down.update(cx, |s, cx| {
                    s.focus_editable_side(side, None, None, cx);
                });
                let fh = state_root_down.read(cx).focus_handle().clone();
                fh.focus(window, cx);
            })
            .on_key_down(move |event, _, cx| {
                let mods = event.keystroke.modifiers;
                let key = event.keystroke.key.as_str();
                let primary_mod = mods.platform || mods.control;
                if key == "escape" && state_key.update(cx, |s, cx| s.cancel_gutter_drag(cx)) {
                    cx.stop_propagation();
                    return;
                }
                if primary_mod && !mods.alt && key.eq_ignore_ascii_case("c") {
                    let text = state_key.read(cx).selected_text();
                    if !text.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        cx.stop_propagation();
                    }
                    return;
                }
                if primary_mod && !mods.alt && key.eq_ignore_ascii_case("a") {
                    state_key.update(cx, |s, cx| s.select_all_active_side(cx));
                    cx.stop_propagation();
                    return;
                }
                if !is_editable {
                    return;
                }
                if primary_mod && !mods.alt {
                    if key.eq_ignore_ascii_case("v") {
                        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                            state_key.update(cx, |s, cx| {
                                s.editable_insert_text(&text, cx);
                            });
                            cx.stop_propagation();
                        }
                        return;
                    }
                    if key.eq_ignore_ascii_case("x") {
                        let cut = state_key.update(cx, |s, cx| s.editable_cut(cx));
                        if let Some(text) = cut {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            cx.stop_propagation();
                        }
                        return;
                    }
                    if key.eq_ignore_ascii_case("z") {
                        state_key.update(cx, |s, cx| {
                            if mods.shift {
                                s.editable_redo(cx);
                            } else {
                                s.editable_undo(cx);
                            }
                        });
                        cx.stop_propagation();
                        return;
                    }
                    if key.eq_ignore_ascii_case("y") {
                        state_key.update(cx, |s, cx| { s.editable_redo(cx); });
                        cx.stop_propagation();
                        return;
                    }
                }
                match key {
                    "backspace" => {
                        let word = mods.alt || mods.control;
                        state_key.update(cx, |s, cx| {
                            s.editable_delete_backward(word, cx);
                        });
                        cx.stop_propagation();
                    }
                    "delete" => {
                        let word = mods.alt || mods.control;
                        state_key.update(cx, |s, cx| {
                            s.editable_delete_forward(word, cx);
                        });
                        cx.stop_propagation();
                    }
                    "enter" => {
                        state_key.update(cx, |s, cx| { s.editable_insert_text("\n", cx); });
                        cx.stop_propagation();
                    }
                    "tab" if !mods.shift && !primary_mod && !mods.alt => {
                        state_key.update(cx, |s, cx| { s.editable_insert_text("  ", cx); });
                        cx.stop_propagation();
                    }
                    "left" => {
                        let motion = if mods.platform {
                            EditableCaretMotion::LineStart
                        } else if mods.alt || mods.control {
                            EditableCaretMotion::WordLeft
                        } else {
                            EditableCaretMotion::Left
                        };
                        state_key.update(cx, |s, cx| {
                            s.editable_move_caret(motion, mods.shift, cx);
                        });
                        cx.stop_propagation();
                    }
                    "right" => {
                        let motion = if mods.platform {
                            EditableCaretMotion::LineEnd
                        } else if mods.alt || mods.control {
                            EditableCaretMotion::WordRight
                        } else {
                            EditableCaretMotion::Right
                        };
                        state_key.update(cx, |s, cx| {
                            s.editable_move_caret(motion, mods.shift, cx);
                        });
                        cx.stop_propagation();
                    }
                    "up" => {
                        let motion = if mods.platform {
                            EditableCaretMotion::DocumentStart
                        } else {
                            EditableCaretMotion::Up
                        };
                        state_key.update(cx, |s, cx| {
                            s.editable_move_caret(motion, mods.shift, cx);
                        });
                        cx.stop_propagation();
                    }
                    "down" => {
                        let motion = if mods.platform {
                            EditableCaretMotion::DocumentEnd
                        } else {
                            EditableCaretMotion::Down
                        };
                        state_key.update(cx, |s, cx| {
                            s.editable_move_caret(motion, mods.shift, cx);
                        });
                        cx.stop_propagation();
                    }
                    "home" => {
                        let motion = if primary_mod {
                            EditableCaretMotion::DocumentStart
                        } else {
                            EditableCaretMotion::LineStart
                        };
                        state_key.update(cx, |s, cx| {
                            s.editable_move_caret(motion, mods.shift, cx);
                        });
                        cx.stop_propagation();
                    }
                    "end" => {
                        let motion = if primary_mod {
                            EditableCaretMotion::DocumentEnd
                        } else {
                            EditableCaretMotion::LineEnd
                        };
                        state_key.update(cx, |s, cx| {
                            s.editable_move_caret(motion, mods.shift, cx);
                        });
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            })
            .on_hover(move |hovered, window, cx| {
                if !*hovered {
                    state_hover_exit.update(cx, |s, cx| {
                        s.set_hovered_line_quiet(None, show_add_comment_gutter, cx);
                    });
                    if let Some(cb) = on_hover_exit.as_ref() {
                        cb(None, window, cx);
                    }
                }
            })
            .on_mouse_move(move |event, window, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && mode == DiffMode::Split
                    && state_root_move.read(cx).is_split_divider_dragging()
                    && let Some(next) = ratio_from_bounds(event.position.x, split_bounds_move.get())
                {
                    state_root_move.update(cx, |s, cx| {
                        s.set_split_ratio(next, cx);
                    });
                    if let Some(cb) = on_split_move.as_ref() {
                        cb(next, false, window, cx);
                    }
                }
            })
            .on_mouse_up(MouseButton::Left, move |event, window, cx| {
                let (finished, was_splitting, ratio) = state_up.update(cx, |s, cx| {
                    let was_splitting = s.is_split_divider_dragging();
                    s.set_split_divider_dragging(false);
                    let ratio = if was_splitting {
                        if let Some(next) =
                            ratio_from_bounds(event.position.x, split_bounds_up.get())
                        {
                            s.set_split_ratio(next, cx);
                            next
                        } else {
                            s.split_ratio()
                        }
                    } else {
                        s.split_ratio()
                    };
                    let gutter = s.finish_gutter_drag(cx);
                    s.finish_line_number_drag(cx);
                    s.finish_text_drag(cx);
                    (gutter, was_splitting, ratio)
                });
                if was_splitting && let Some(cb) = on_split_up.as_ref() {
                    cb(ratio, true, window, cx);
                }
                if let (Some(range), Some(cb)) = (finished, on_gutter_add.as_ref()) {
                    cb(range, window, cx);
                }
            })
            .on_mouse_up_out(MouseButton::Left, move |event, window, cx| {
                let (finished, was_splitting, ratio) = state_up_out.update(cx, |s, cx| {
                    let was_splitting = s.is_split_divider_dragging();
                    s.set_split_divider_dragging(false);
                    let ratio = if was_splitting {
                        if let Some(next) =
                            ratio_from_bounds(event.position.x, split_bounds_up_out.get())
                        {
                            s.set_split_ratio(next, cx);
                            next
                        } else {
                            s.split_ratio()
                        }
                    } else {
                        s.split_ratio()
                    };
                    let gutter = s.finish_gutter_drag(cx);
                    s.finish_line_number_drag(cx);
                    s.finish_text_drag(cx);
                    (gutter, was_splitting, ratio)
                });
                if was_splitting && let Some(cb) = on_split_up_out.as_ref() {
                    cb(ratio, true, window, cx);
                }
                if let (Some(range), Some(cb)) = (finished, on_gutter_add_out.as_ref()) {
                    cb(range, window, cx);
                }
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(bounce_el)
                    .when_some(sticky_header_el, |container, header| {
                        container.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .child(header),
                        )
                    })
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                split_bounds_canvas.set(bounds);
                                window.insert_hitbox(bounds, HitboxBehavior::Normal)
                            },
                            move |bounds, hitbox, window, cx| {
                                if is_editable {
                                    window.handle_input(
                                        &focus_handle_for_input,
                                        ElementInputHandler::new(bounds, state_for_input.clone()),
                                        cx,
                                    );
                                }
                                let width_changed = bounds.size.width > px(0.0)
                                    && (last_list_width - bounds.size.width).abs() > px(0.5);
                                let height_changed = bounds.size.height > px(0.0)
                                    && (last_list_height - bounds.size.height).abs() > px(0.5);
                                if width_changed || height_changed {
                                    let state_metrics = state_wheel.clone();
                                    cx.defer(move |cx| {
                                        state_metrics.update(cx, |s, cx| {
                                            let list_size =
                                                s.list_state().viewport_bounds().size;
                                            if s.sync_layout_metrics(
                                                row_height,
                                                list_size.width,
                                                list_size.height,
                                            ) {
                                                cx.notify();
                                            }
                                        });
                                    });
                                }
                                let (max_x, _) = linked_horizontal_metrics(
                                    content_unified_w,
                                    content_left_w,
                                    content_right_w,
                                    bounds.size.width,
                                    gutter_unified_w,
                                    gutter_split_w,
                                    mode,
                                    split_ratio,
                                );
                                h_scroll_for_canvas.sync_metrics(bounds, max_x);
                                let state_wheel = state_wheel.clone();
                                let ongoing_scroll = Rc::clone(&ongoing_scroll);
                                let hitbox_id = hitbox.id;
                                let view_id = window.current_view();
                                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                                    // Handle in the bubble phase so `Scrollbar::horizontal` (painted
                                    // after this canvas, hence running earlier in bubble) marks the
                                    // scroll as user-initiated before we stop propagation ahead of
                                    // `gpui::list`.
                                    if phase != DispatchPhase::Bubble
                                        || !hitbox_id.should_handle_scroll(window)
                                    {
                                        return;
                                    }
                                    let mut delta = event.delta.pixel_delta(row_height);
                                    if event.modifiers.shift
                                        && delta.x == px(0.0)
                                        && delta.y != px(0.0)
                                    {
                                        delta = gpui_kit::point(delta.y, px(0.0));
                                    }
                                    if event.delta.precise() {
                                        ongoing_scroll
                                            .borrow_mut()
                                            .lock_axis(&mut delta, event.touch_phase);
                                    }
                                    let abs_x = f32::from(delta.x).abs();
                                    let abs_y = f32::from(delta.y).abs();
                                    if abs_x > abs_y {
                                        let (max_x, _) = linked_horizontal_metrics(
                                            content_unified_w,
                                            content_left_w,
                                            content_right_w,
                                            bounds.size.width,
                                            gutter_unified_w,
                                            gutter_split_w,
                                            mode,
                                            split_ratio,
                                        );
                                        if max_x > px(0.5) {
                                            let moved = state_wheel.update(cx, |s, cx| {
                                                let before = s.horizontal_scroll_x();
                                                s.scroll_horizontal_by(-delta.x, max_x, cx);
                                                s.horizontal_scroll_x() != before
                                            });
                                            if moved {
                                                cx.notify(view_id);
                                            }
                                        }
                                        // Always consume horizontal-dominant swipes so `gpui::list`
                                        // never converts residual `delta.y` into vertical scrolling.
                                        cx.stop_propagation();
                                    }
                                });
                            },
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(selection_auto_scroll(
                        self.state.clone(),
                        mode == DiffMode::Split,
                        split_ratio,
                        max_scroll_bar,
                        if has_sticky_header {
                            crate::viewport::FILE_HEADER_ROW_HEIGHT
                        } else {
                            px(0.0)
                        },
                    ))
                    .children(overview_strip_el)
                    .child(Scrollbar::vertical(&list_state))
                    .child(Scrollbar::horizontal(&h_scroll))
                    .when(mode == DiffMode::Split, |container| {
                        container.child(
                            div()
                                .id("nd-split-seam")
                                .debug_selector(|| "diff-split-seam".into())
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(relative(split_ratio))
                                .w(px(1.0))
                                .child(
                                    div()
                                        .debug_selector(|| "diff-split-divider".into())
                                        .absolute()
                                        .top_0()
                                        .bottom_0()
                                        .left(px(-4.0))
                                        .w(px(9.0))
                                        .child(
                                            div().relative().size_full().left(px(4.0)).child(
                                                resize_handle::<(), Empty>(
                                                    "native-diff-split-divider",
                                                    Axis::Horizontal,
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |event, window, cx| {
                                                        if event.click_count >= 2 {
                                                            let default_ratio =
                                                                crate::state::DEFAULT_DIFF_SPLIT_RATIO;
                                                            state_divider.update(cx, |s, cx| {
                                                                s.set_split_divider_dragging(false);
                                                                s.set_split_ratio(
                                                                    default_ratio,
                                                                    cx,
                                                                );
                                                            });
                                                            if let Some(cb) =
                                                                on_split_change.as_ref()
                                                            {
                                                                cb(default_ratio, true, window, cx);
                                                            }
                                                        } else {
                                                            state_divider.update(cx, |s, _| {
                                                                s.set_split_divider_dragging(true);
                                                            });
                                                        }
                                                    },
                                                )
                                                .on_mouse_up(
                                                    MouseButton::Left,
                                                    move |event, window, cx| {
                                                        let (was_splitting, ratio) =
                                                            state_divider_up.update(cx, |s, cx| {
                                                                let was_splitting =
                                                                    s.is_split_divider_dragging();
                                                                s.set_split_divider_dragging(false);
                                                                let ratio = if was_splitting {
                                                                    if let Some(next) =
                                                                        ratio_from_bounds(
                                                                            event.position.x,
                                                                            split_bounds_divider_up
                                                                                .get(),
                                                                        )
                                                                    {
                                                                        s.set_split_ratio(next, cx);
                                                                        next
                                                                    } else {
                                                                        s.split_ratio()
                                                                    }
                                                                } else {
                                                                    s.split_ratio()
                                                                };
                                                                (was_splitting, ratio)
                                                            });
                                                        if was_splitting
                                                            && let Some(cb) =
                                                                on_split_divider_up.as_ref()
                                                        {
                                                            cb(ratio, true, window, cx);
                                                        }
                                                    },
                                                ),
                                            ),
                                        ),
                                ),
                        )
                    }),
            )
    }
}
