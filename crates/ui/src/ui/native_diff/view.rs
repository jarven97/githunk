use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use githunk_core::{DiffLinePosition, DiffMode, DiffSpanHighlight, DisplayRowKind};
use githunk_plugin_api::{DiffDecoration, DiffOverlayLayer};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::*;
use gpui_kit::{
    App, ElementId, Entity, MouseButton, ScrollDelta, Window, div, list, px, relative, rems,
};

use super::highlight::file_line_syntax_spans;
use super::line_render::{
    ExpandContextCallback, FileViewedCallback, GutterAddCommentCallback, HunkActionRenderFn,
    LineClickCallback, NativeDiffRowContext, SearchByLineMap, SyntaxByLineMap,
    render_collapsed_context, render_file_header, render_hunk_header, render_inline_widget_row,
    render_notice_row, render_split_line, render_unified_line,
};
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
    show_add_comment_gutter: bool,
    render_hunk_actions: Option<HunkActionRenderFn>,
    on_line_click: Option<LineClickCallback>,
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
            show_add_comment_gutter: false,
            render_hunk_actions: None,
            on_line_click: None,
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

    pub fn show_add_comment_gutter(mut self, show: bool) -> Self {
        self.show_add_comment_gutter = show;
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
        // Sync inline anchors only when changed (no unconditional notify/reset).
        self.state.update(cx, |s, _| {
            s.sync_inline_anchors(anchors);
        });

        let theme = cx.theme();
        let colors = theme.colors;
        let font_family = theme.mono_font_family.clone();
        let font_size = crate::app::current_code_diff_font_size(cx);
        let row_height = (font_size * 1.6).max(px(18.0));
        let hl_theme_arc = theme.highlight_theme.clone();

        let (
            projected,
            list_state,
            mode,
            split_ratio,
            horizontal_scroll_x,
            split_right_scroll_x,
            hovered_line,
            selection,
            cursor,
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
                s.horizontal_scroll_x(),
                s.split_right_scroll_x(),
                s.hovered_line().cloned(),
                s.selection().cloned(),
                s.cursor().cloned(),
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
        if let Some(overlay) = self.overlay {
            decorations.extend(overlay.decorations);
            marker_set.extend(overlay.marker_positions);
            render_gutter_marker = Some(overlay.render_gutter_marker);
            gutter_lanes = overlay.gutter_lanes;
            render_inline_widget = overlay.render_inline_widget;
            render_file_header_action = overlay.render_file_header_action;
        }

        let mut search_by_line: SearchByLineMap = HashMap::new();
        for h in &self.span_highlights {
            search_by_line
                .entry((h.path().to_owned(), h.side(), h.line()))
                .or_default()
                .push((h.byte_range().clone(), h.is_active()));
        }

        let mut syntax_by_file_line: SyntaxByLineMap = HashMap::new();
        for file in &files_snapshot {
            if file.is_binary || file.is_large || file.collapsed {
                continue;
            }
            let src = file.source_lines();
            if src.is_empty() {
                continue;
            }
            let texts: Vec<&str> = src.iter().map(|(_, t)| *t).collect();
            let spans =
                file_line_syntax_spans(&file.path, Path::new(&file.path), &texts, &hl_theme_arc);
            for ((pos, _), line_spans) in src.into_iter().zip(spans) {
                if !line_spans.is_empty() {
                    syntax_by_file_line
                        .insert((file.path.clone(), pos.side(), pos.line()), line_spans);
                }
            }
        }

        let row_ctx = Rc::new(NativeDiffRowContext {
            state: self.state.clone(),
            row_height,
            font_family,
            font_size,
            colors,
            horizontal_scroll_x,
            split_right_scroll_x,
            split_ratio,
            show_add_comment_gutter: self.show_add_comment_gutter,
            hovered_line,
            selection,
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

        let max_code_chars = projected.max_code_chars;
        let max_left_chars = projected.max_left_chars;
        let max_right_chars = projected.max_right_chars;
        let approx_char_w = (f32::from(font_size) * 0.62).max(6.0);
        let max_unified_x = px(max_code_chars as f32 * approx_char_w);
        let max_left_x = px(max_left_chars as f32 * approx_char_w);
        let max_right_x = px(max_right_chars as f32 * approx_char_w);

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
                    hidden_lines,
                    can_expand_up,
                    can_expand_down,
                    ..
                } => render_collapsed_context(
                    &row.key,
                    row.file_ix,
                    *gap_ix,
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

        let state_wheel = self.state.clone();
        let state_up = self.state.clone();
        let on_gutter_add = self.on_gutter_add_comment;
        let state_divider = self.state.clone();
        let state_divider_flag = self.state.clone();

        div()
            .id("native-diff-root")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(colors.background)
            .text_color(colors.foreground)
            .on_scroll(move |event, _, cx| {
                let delta = match event.delta {
                    ScrollDelta::Pixels(p) => p,
                    ScrollDelta::Lines(l) => gpui_kit::point(l.x * px(24.0), l.y * px(24.0)),
                };
                let dx = if event.modifiers.shift && delta.x.abs() < px(0.5) {
                    -delta.y
                } else {
                    -delta.x
                };
                if dx.abs() >= px(0.5) {
                    let is_right = mode == DiffMode::Split && event.position.x > px(0.0);
                    let max_x = match (mode, is_right) {
                        (DiffMode::Unified, _) => max_unified_x,
                        (DiffMode::Split, false) => max_left_x,
                        (DiffMode::Split, true) => max_right_x,
                    };
                    state_wheel.update(cx, |s, cx| {
                        s.scroll_horizontal_by(is_right, dx, max_x, cx);
                    });
                }
            })
            .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                let finished = state_up.update(cx, |s, cx| {
                    let gutter = s.finish_gutter_drag(cx);
                    s.finish_text_drag(cx);
                    gutter
                });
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
                    .child(list_el)
                    .child(Scrollbar::vertical(&list_state))
                    .when(mode == DiffMode::Split, |container| {
                        container.child(
                            div()
                                .id("native-diff-split-divider")
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(relative(split_ratio))
                                .ml(px(-4.0))
                                .w(px(8.0))
                                .cursor_col_resize()
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    cx.stop_propagation();
                                    let _ = state_divider_flag;
                                })
                                .on_mouse_move(move |event, window, cx| {
                                    if event.pressed_button == Some(MouseButton::Left) {
                                        let width = f32::from(window.bounds().size.width).max(1.0);
                                        let next = f32::from(event.position.x) / width;
                                        state_divider.update(cx, |s, cx| {
                                            s.set_split_ratio(next, cx);
                                        });
                                    }
                                }),
                        )
                    }),
            )
    }
}

#[allow(dead_code)]
fn _unused_pos_check(_: &DiffLinePosition) {}
