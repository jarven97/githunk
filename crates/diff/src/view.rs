use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use crate::document::DisplayRowKind;
use crate::labels::DiffLabels;
use crate::overlay::{DiffDecoration, DiffOverlayLayer, DiffSpanHighlight};
use crate::types::{DiffMode, DiffSide, InlineSlotLayout};
use gpui_kit::base::ScrollBounce;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, ClipboardItem, DispatchPhase, ElementId, Entity, MouseButton, Pixels, ScrollDelta,
    ScrollEvent, Window, canvas, div, list, px, relative, rems,
};

use super::auto_scroll::selection_auto_scroll;
use super::h_scrollbar::{linked_horizontal_metrics, render_horizontal_scrollbar};
use super::highlight::file_line_syntax_spans;
use super::hover_popover::render_hover_popover;
use super::line_render::{
    ExpandContextCallback, FileViewedCallback, GutterAddCommentCallback, HunkActionRenderFn,
    LineClickCallback, LineHoverCallback, NativeDiffRowContext, SearchByLineMap,
    SplitRatioChangeCallback, SyntaxByLineMap, TextHoverCallback, render_collapsed_context,
    render_file_header, render_hunk_header, render_inline_widget_row, render_notice_row,
    render_split_line, render_unified_line,
};
use super::overview::render_overview_strip;
use super::state::NativeDiffState;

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
        let anchors = self
            .overlay
            .as_ref()
            .map(|o| o.inline_anchors.as_slice())
            .unwrap_or(&[]);
        self.state.update(cx, |s, _| {
            s.sync_inline_anchors(anchors);
        });

        let theme = cx.theme();
        let colors = theme.colors;
        let font_family = theme.mono_font_family.clone();
        let font_size = self.font_size.unwrap_or(theme.mono_font_size);
        let row_height = (font_size * 1.6).max(px(18.0));
        let hl_theme_arc = theme.highlight_theme.clone();

        let (
            projected,
            list_state,
            mode,
            split_ratio,
            expansion_lines,
            horizontal_scroll_x,
            hovered_line,
            selection,
            text_caret,
            cursor,
            focus_handle,
            custom_highlighter,
            hover_popover,
            sticky_info,
            files_snapshot,
        ) = {
            let s = self.state.read(cx);
            let sticky_info = s.sticky_file().and_then(|(row_ix, path)| {
                let f = s.document().file(&path)?;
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
                s.expansion_lines(),
                s.horizontal_scroll_x(),
                s.hovered_line().cloned(),
                s.selection().cloned(),
                s.text_caret().cloned(),
                s.cursor().cloned(),
                s.focus_handle().clone(),
                s.custom_highlighter().cloned(),
                s.hover_popover().cloned(),
                sticky_info,
                s.files().to_vec(),
            )
        };

        let mut decorations = self.decorations;
        let mut marker_set = HashSet::new();
        let mut render_gutter_marker = None;
        let mut gutter_lanes = Vec::new();
        let mut render_inline_widget = None;
        let mut render_file_header_action = None;
        let mut overlay_gutter_add = None;
        if let Some(overlay) = self.overlay {
            decorations.extend(overlay.decorations);
            marker_set.extend(overlay.marker_positions);
            render_gutter_marker = Some(overlay.render_gutter_marker);
            gutter_lanes = overlay.gutter_lanes;
            render_inline_widget = overlay.render_inline_widget;
            render_file_header_action = overlay.render_file_header_action;
            overlay_gutter_add = overlay.on_gutter_add_comment;
        }
        let effective_gutter_add = self.on_gutter_add_comment.or(overlay_gutter_add);
        let show_add_comment_gutter =
            self.show_add_comment_gutter || effective_gutter_add.is_some();

        let mut search_by_line: SearchByLineMap = HashMap::new();
        for h in &self.span_highlights {
            let pos = h.position();
            search_by_line
                .entry((pos.path().to_owned(), pos.side(), pos.line()))
                .or_default()
                .push((h.span().clone(), h.background(), h.is_active()));
        }

        let mut syntax_by_file_line: SyntaxByLineMap = HashMap::new();
        for file in &files_snapshot {
            if file.is_binary || file.is_large || file.collapsed {
                continue;
            }
            for side in [DiffSide::Original, DiffSide::Modified] {
                let side_lines = file.side_source_lines(side);
                if side_lines.is_empty() {
                    continue;
                }
                let texts: Vec<&str> = side_lines.iter().map(|(_, t)| *t).collect();
                let spans = if let Some(custom) = custom_highlighter.as_ref() {
                    let lang = file
                        .language
                        .clone()
                        .or_else(|| crate::language::detect_language(Path::new(&file.path)))
                        .unwrap_or_default();
                    let mut full = String::new();
                    let mut ranges = Vec::with_capacity(texts.len());
                    for t in &texts {
                        let s = full.len();
                        full.push_str(t);
                        ranges.push(s..full.len());
                        full.push('\n');
                    }
                    let raw = custom(&lang, &full);
                    ranges
                        .into_iter()
                        .zip(texts.iter())
                        .map(|(r, t)| {
                            let start = r.start;
                            let len = t.len();
                            raw.iter()
                                .filter_map(|(sr, st)| {
                                    let lo = sr.start.saturating_sub(start);
                                    let hi = sr.end.saturating_sub(start);
                                    (sr.start < r.end && sr.end > start && lo < hi && hi <= len)
                                        .then_some((lo..hi, *st))
                                })
                                .collect()
                        })
                        .collect()
                } else {
                    let cache_key = format!("{}:{}", file.path, side.as_str());
                    file_line_syntax_spans(&cache_key, Path::new(&file.path), &texts, &hl_theme_arc)
                };
                for ((line_no, _), line_spans) in side_lines.into_iter().zip(spans) {
                    if !line_spans.is_empty() {
                        syntax_by_file_line.insert((file.path.clone(), side, line_no), line_spans);
                    }
                }
            }
        }

        let mut seq_indices: Vec<usize> = vec![0; projected.rows.len()];
        let mut next_seq = 0usize;
        for (ix, row) in projected.rows.iter().enumerate() {
            if matches!(
                row.kind,
                DisplayRowKind::UnifiedLine { .. } | DisplayRowKind::SplitLine { .. }
            ) {
                seq_indices[ix] = next_seq;
                next_seq += 1;
            }
        }
        let seq_indices = Rc::new(seq_indices);

        let max_line = files_snapshot
            .iter()
            .map(crate::document::DiffDocumentFile::max_line_number)
            .max()
            .unwrap_or(1);
        let digits = ((max_line as f32).log10().floor() as usize + 1).max(2);
        let line_num_w = font_size * 0.62 * digits as f32 + px(10.0);
        let show_marker_lane = show_add_comment_gutter || !marker_set.is_empty();
        let extra_lanes_w: Pixels = gutter_lanes
            .iter()
            .fold(px(0.0), |acc, lane| acc + lane.width);
        let marker_lane_w = if show_marker_lane {
            row_height
        } else {
            px(0.0)
        };
        let gutter_unified_w = extra_lanes_w + marker_lane_w + line_num_w * 2.0 + px(14.0);
        let gutter_split_w = extra_lanes_w + marker_lane_w + line_num_w + px(14.0);
        let total_w_for_bar = list_state.viewport_bounds().size.width;

        let row_ctx = Rc::new(NativeDiffRowContext {
            state: self.state.clone(),
            row_height,
            font_family,
            font_size,
            labels: self.labels,
            colors,
            mode,
            horizontal_scroll_x,
            split_ratio,
            line_num_w,
            show_marker_lane,
            inline_slot_layout: self.inline_slot_layout,
            viewport_width: total_w_for_bar,
            expansion_lines,
            show_add_comment_gutter,
            hovered_line,
            selection,
            text_caret,
            cursor,
            marker_set: Rc::new(marker_set),
            render_gutter_marker,
            gutter_lanes: Rc::new(gutter_lanes),
            render_inline_widget,
            render_file_header_action,
            render_hunk_actions: self.render_hunk_actions,
            on_expand_context: self.on_expand_context,
            on_file_viewed_toggle: self.on_file_viewed_toggle,
            on_line_click: self.on_line_click,
            on_line_hover: self.on_line_hover.clone(),
            on_text_hover: self.on_text_hover,
            decorations: Rc::new(decorations),
            search_by_line: Rc::new(search_by_line),
            syntax_by_file_line: Rc::new(syntax_by_file_line),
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
                    &row_ctx,
                    window,
                    cx,
                )
            },
        );

        let approx_char_w = (f32::from(font_size) * 0.62).max(6.0);
        let content_unified_w = px(projected.max_code_chars as f32 * approx_char_w + 16.0);
        let content_left_w = px(projected.max_left_chars as f32 * approx_char_w + 16.0);
        let content_right_w = px(projected.max_right_chars as f32 * approx_char_w + 16.0);
        let (max_scroll_bar, eff_viewport_w) = linked_horizontal_metrics(
            content_unified_w,
            content_left_w,
            content_right_w,
            total_w_for_bar,
            gutter_unified_w,
            gutter_split_w,
            mode,
            split_ratio,
        );
        let h_scrollbar_el = render_horizontal_scrollbar(
            horizontal_scroll_x,
            max_scroll_bar,
            eff_viewport_w,
            &self.state,
            colors,
        );

        let files_rc = Rc::new(files_snapshot);
        let row_ctx_for_list = Rc::clone(&row_ctx);
        let projected_for_list = projected.clone();
        let files_for_list = Rc::clone(&files_rc);
        let list_el = list(list_state.clone(), move |ix, window, cx| {
            let Some(row) = projected_for_list.rows.get(ix) else {
                return div().into_any_element();
            };
            let Some(file) = files_for_list.get(row.file_ix) else {
                return div().into_any_element();
            };
            let seq_ix = seq_indices[ix];
            match &row.kind {
                DisplayRowKind::FileHeader {
                    path,
                    old_path,
                    status,
                    added,
                    removed,
                    viewed,
                    collapsed,
                } => render_file_header(
                    &row.key,
                    path,
                    old_path.as_deref(),
                    *status,
                    *added,
                    *removed,
                    *viewed,
                    *collapsed,
                    &row_ctx_for_list,
                    window,
                    cx,
                ),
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
                    .h(rems(16.0))
                    .into_any_element(),
            }
        })
        .size_full();

        let split_bounds = Rc::new(Cell::new(Bounds::default()));
        let split_bounds_canvas = Rc::clone(&split_bounds);
        let split_bounds_move = Rc::clone(&split_bounds);
        let split_bounds_up = Rc::clone(&split_bounds);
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

        let hover_popover_el = hover_popover.as_ref().map(|popover| {
            let root_bounds = list_state.viewport_bounds();
            render_hover_popover(popover, root_bounds, colors)
        });
        let has_bottom_spacer = matches!(
            projected.rows.last().map(|r| &r.kind),
            Some(DisplayRowKind::BottomSpacer)
        );
        let bottom_spacer_rows = if has_bottom_spacer && row_height > px(0.0) {
            (16.0 * f32::from(window.rem_size()) / f32::from(row_height)).max(0.0)
        } else {
            0.0
        };
        let overview_strip_el = self
            .show_overview_strip
            .then(|| {
                render_overview_strip(
                    &projected,
                    &files_rc,
                    &self.state,
                    bottom_spacer_rows,
                    colors,
                )
            })
            .flatten();

        let state_bounce = self.state.clone();
        let bounce_el =
            ScrollBounce::new("nd-scroll-bounce", &list_state, list_el).on_scroll(move |_, cx| {
                state_bounce.update(cx, |s, cx| {
                    if s.dismiss_hover_popover_silent() {
                        cx.notify();
                    }
                    cx.emit(super::state::NativeDiffEvent::Scrolled);
                });
            });

        let state_wheel = self.state.clone();
        let state_up = self.state.clone();
        let state_root_move = self.state.clone();
        let state_key = self.state.clone();
        let on_gutter_add = effective_gutter_add;
        let state_divider = self.state.clone();
        let on_split_change = self.on_split_ratio_change.clone();
        let on_split_move = self.on_split_ratio_change.clone();
        let on_split_up = self.on_split_ratio_change;
        let on_hover_exit = self.on_line_hover;
        let state_hover_exit = self.state.clone();

        div()
            .id("native-diff-root")
            .key_context("Diff")
            .track_focus(&focus_handle)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(colors.background)
            .text_color(colors.foreground)
            .on_key_down(move |event, _, cx| {
                let mods = event.keystroke.modifiers;
                let key = event.keystroke.key.as_str();
                if (mods.platform || mods.control) && !mods.alt && key.eq_ignore_ascii_case("c") {
                    let text = state_key.read(cx).selected_text();
                    if !text.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        cx.stop_propagation();
                    }
                    return;
                }
                if (mods.platform || mods.control) && !mods.alt && key.eq_ignore_ascii_case("a") {
                    state_key.update(cx, |s, cx| s.select_all_active_side(cx));
                    cx.stop_propagation();
                    return;
                }
                if key.eq_ignore_ascii_case("escape") {
                    state_key.update(cx, |s, cx| s.dismiss_hover_popover(cx));
                }
            })
            .on_hover(move |hovered, window, cx| {
                if !*hovered {
                    state_hover_exit.update(cx, |s, cx| {
                        s.set_hovered_line(None, cx);
                        s.dismiss_hover_popover(cx);
                    });
                    if let Some(cb) = on_hover_exit.as_ref() {
                        cb(None, window, cx);
                    }
                }
            })
            .on_mouse_move(move |event, window, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    let handled_hscroll = state_root_move
                        .update(cx, |s, cx| s.update_h_scrollbar_drag(event.position.x, cx));
                    if handled_hscroll {
                        return;
                    }
                    if mode == DiffMode::Split
                        && state_root_move.read(cx).is_split_divider_dragging()
                        && let Some(next) =
                            ratio_from_bounds(event.position.x, split_bounds_move.get())
                    {
                        state_root_move.update(cx, |s, cx| {
                            s.set_split_ratio(next, cx);
                        });
                        if let Some(cb) = on_split_move.as_ref() {
                            cb(next, false, window, cx);
                        }
                    }
                }
            })
            .on_mouse_up(MouseButton::Left, move |event, window, cx| {
                let (finished, was_splitting, ratio) = state_up.update(cx, |s, cx| {
                    s.finish_h_scrollbar_drag();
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
            .children(sticky_header_el)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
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
                                .bg(colors.border),
                        )
                    })
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                split_bounds_canvas.set(bounds);
                            },
                            move |bounds, _, window, _| {
                                let state_wheel = state_wheel.clone();
                                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                                    if phase != DispatchPhase::Capture
                                        || !bounds.contains(&event.position)
                                    {
                                        return;
                                    }
                                    let delta = match event.delta {
                                        ScrollDelta::Pixels(p) => p,
                                        ScrollDelta::Lines(l) => {
                                            gpui_kit::point(l.x * px(24.0), l.y * px(24.0))
                                        }
                                    };
                                    let shift_wheel =
                                        event.modifiers.shift && delta.x.abs() < px(0.5);
                                    let dx = if shift_wheel { -delta.y } else { -delta.x };
                                    if dx.abs() >= px(0.5) {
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
                                        state_wheel.update(cx, |s, cx| {
                                            s.scroll_horizontal_by(dx, max_x, cx);
                                        });
                                        if shift_wheel {
                                            cx.stop_propagation();
                                        }
                                    }
                                });
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(bounce_el)
                    .child(selection_auto_scroll(mode == DiffMode::Split, split_ratio))
                    .child(Scrollbar::vertical(&list_state))
                    .children(overview_strip_el)
                    .when(mode == DiffMode::Split, |container| {
                        container.child(
                            div()
                                .id("native-diff-split-divider")
                                .debug_selector(|| "diff-split-divider".into())
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(relative(split_ratio))
                                .ml(px(-4.0))
                                .w(px(8.0))
                                .cursor_col_resize()
                                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                                    cx.stop_propagation();
                                    if event.click_count >= 2 {
                                        let default_ratio = crate::state::DEFAULT_DIFF_SPLIT_RATIO;
                                        state_divider.update(cx, |s, cx| {
                                            s.set_split_divider_dragging(false);
                                            s.set_split_ratio(default_ratio, cx);
                                        });
                                        if let Some(cb) = on_split_change.as_ref() {
                                            cb(default_ratio, true, window, cx);
                                        }
                                    } else {
                                        state_divider.update(cx, |s, _| {
                                            s.set_split_divider_dragging(true);
                                        });
                                    }
                                }),
                        )
                    })
                    .children(hover_popover_el),
            )
            .children(h_scrollbar_el)
    }
}
