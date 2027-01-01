use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use githunk_diff::{DiffLinePosition, DiffSide};
use githunk_plugin_api::{DiffDecoration, DiffGutterLane, DiffSpanHighlight};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, MouseButton, SharedString, div, px};

pub use super::blame_cache::clear_blame_render_cache;
use super::blame_cache::{blame_row_highlights, cached_blame_render};
use super::types::{BlameViewLayer, DiffOverlayLayer};
use githunk_diff::{bottom_spacer_rows_for, render_viewport_height_observer};

fn active_blame_highlight_oid(blame: &BlameViewLayer) -> Option<[u8; 20]> {
    let pos = blame.expanded_line.as_ref()?;
    let source = blame.file_blame.as_deref()?;
    source.line(pos.line())?.oid
}

pub fn render_blame_annotation(
    line: &githunk_core::BlameLine,
    blame: &BlameViewLayer,
    colors: ThemeColor,
    mono_font_family: SharedString,
) -> AnyElement {
    let on_open_commit = blame.on_open_commit.clone();
    let on_annotate_previous = blame.on_annotate_previous.clone();
    let on_close = blame.on_close_detail.clone();
    let date = format_blame_date(line.author_time);
    let full_oid = line.oid.map(|oid| githunk_core::oid_hex(&oid));
    let prev_target = line
        .previous_oid
        .clone()
        .zip(line.previous_filename.clone());
    div()
        .debug_selector(|| "blame-detail-card".into())
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .font_family(mono_font_family)
                .text_color(colors.muted_foreground)
                .child(format!("L{}", line.line)),
        )
        .child(if let Some(oid) = line.oid {
            let short = line.short_oid.clone();
            Button::new("blame-open-commit")
                .debug_selector(|| "blame-open-commit".into())
                .label(short)
                .secondary()
                .compact()
                .tooltip(crate::t!("blame.open_commit").to_string())
                .on_click(move |_, window, cx| on_open_commit(oid, window, cx))
                .into_any_element()
        } else {
            Tag::new()
                .text_color(colors.warning)
                .child(crate::t!("blame.uncommitted").to_string())
                .into_any_element()
        })
        .when_some(full_oid, |row, hex| {
            row.child(
                Button::new("blame-copy-sha")
                    .icon(Icon::new(AssetIconName::Copy))
                    .ghost()
                    .compact()
                    .tooltip(crate::t!("commit_menu.copy_sha").to_string())
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(hex.clone()));
                    }),
            )
        })
        .when_some(prev_target, |row, (prev_oid, prev_path)| {
            row.child(
                Button::new("blame-annotate-previous")
                    .debug_selector(|| "blame-annotate-previous".into())
                    .label(crate::t!("blame.annotate_previous").to_string())
                    .secondary()
                    .compact()
                    .on_click(move |_, window, cx| {
                        on_annotate_previous(prev_path.clone(), prev_oid.clone(), window, cx)
                    }),
            )
        })
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .text_color(colors.foreground)
                .child(line.author.clone()),
        )
        .when(!date.is_empty(), |row| {
            row.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(date),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(colors.foreground)
                .child(if line.oid.is_some() {
                    line.summary.clone()
                } else {
                    crate::t!("blame.uncommitted").to_string()
                }),
        )
        .child(
            Button::new("blame-close-detail")
                .icon(Icon::new(AssetIconName::X))
                .ghost()
                .compact()
                .on_click(move |_, window, cx| on_close(window, cx)),
        )
        .into_any_element()
}

/// Renders the full IDEA-style Blame container, handling loading, error/empty,
/// and loaded states while always keeping search overlays mounted on top.
#[allow(clippy::too_many_arguments)]
pub fn render_idea_blame_container(
    path: Option<&Path>,
    blame: &BlameViewLayer,
    annotation_layer: Option<&DiffOverlayLayer>,
    span_highlights: &[DiffSpanHighlight],
    _decorations: &[DiffDecoration],
    search_overlays: Vec<AnyElement>,
    on_request_redraw: Option<super::super::RedrawCallback>,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    if let (Some(path), Some(file_blame)) = (path, blame.file_blame.as_ref())
        && !file_blame.is_empty()
    {
        return render_idea_blame_view(
            path,
            file_blame,
            blame,
            annotation_layer,
            span_highlights,
            search_overlays,
            on_request_redraw,
            colors,
            cx,
        );
    }

    let message = if blame.loading {
        crate::t!("blame.loading").to_string()
    } else if let Some(err) = blame.error.as_deref() {
        format!("{} ({err})", crate::t!("blame.unavailable"))
    } else {
        crate::t!("blame.unavailable").to_string()
    };
    div()
        .debug_selector(|| "idea-blame-status".into())
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .bg(colors.background)
        .p_6()
        .text_sm()
        .text_color(colors.muted_foreground)
        .child(message)
        .children(search_overlays)
        .into_any_element()
}

/// Renders IntelliJ IDEA-style full-file Blame view with a dedicated left
/// Blame gutter column (Date + Author + Short SHA with consecutive same-commit
/// coalescing, commit-age heatmap, revision time-travel breadcrumb, Tree-sitter
/// syntax highlighting, vertical scrollbar, and search overlays).
#[allow(clippy::too_many_arguments)]
pub fn render_idea_blame_view(
    path: &Path,
    file_blame: &Arc<githunk_core::FileBlame>,
    blame: &BlameViewLayer,
    annotation_layer: Option<&DiffOverlayLayer>,
    span_highlights: &[DiffSpanHighlight],
    search_overlays: Vec<AnyElement>,
    on_request_redraw: Option<super::super::RedrawCallback>,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let path_str = SharedString::from(path.display().to_string());
    let line_count = file_blame.lines.len();
    let overlay_render_fn = annotation_layer.map(|layer| Rc::clone(&layer.render_gutter_marker));
    let overlay_marker_lines: Option<Rc<HashSet<usize>>> = annotation_layer.map(|layer| {
        Rc::new(
            layer
                .marker_positions
                .iter()
                .filter(|pos| {
                    pos.path() == path_str.as_ref()
                        && pos.side() == githunk_diff::DiffSide::Modified
                })
                .map(|pos| pos.line())
                .collect(),
        )
    });
    let highlight_oid = active_blame_highlight_oid(blame);
    let selected_line = blame
        .expanded_line
        .as_ref()
        .and_then(|pos| file_blame.line(pos.line()).cloned());
    type BlameLineSpans = Vec<(std::ops::Range<usize>, Option<gpui_kit::Hsla>)>;
    let mut spans_by_line: HashMap<usize, BlameLineSpans> = HashMap::new();
    for h in span_highlights {
        spans_by_line
            .entry(h.position().line())
            .or_default()
            .push((h.span().clone(), h.background()));
    }
    let matched_spans = Arc::new(spans_by_line);
    let rev_controls = blame.rev_override.as_ref().map(|(_, rev)| {
        let short_rev: String = rev.chars().take(7).collect();
        let on_back = blame.on_blame_back.clone();
        let on_reset = blame.on_blame_reset.clone();
        let can_go_back = blame.can_go_back;
        div()
            .debug_selector(|| "blame-revision-bar".into())
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1p5()
            .pr_2()
            .border_r_1()
            .border_color(colors.border)
            .text_xs()
            .child(
                div()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(colors.info)
                    .child(crate::t!("blame.revision_label", rev = short_rev).to_string()),
            )
            .when(can_go_back, |bar| {
                bar.child(
                    Button::new("blame-rev-back")
                        .debug_selector(|| "blame-rev-back".into())
                        .label(crate::t!("blame.back").to_string())
                        .secondary()
                        .compact()
                        .on_click(move |_, window, cx| on_back(window, cx)),
                )
            })
            .child(
                Button::new("blame-rev-reset")
                    .debug_selector(|| "blame-rev-reset".into())
                    .label(crate::t!("blame.reset_current").to_string())
                    .ghost()
                    .compact()
                    .on_click(move |_, window, cx| on_reset(window, cx)),
            )
    });

    // Always reserve a constant fixed-height header bar so clicking a line or
    // time-traveling revisions never shifts the code list vertically (zero jitter).
    let top_bar = div()
        .debug_selector(|| "blame-top-bar".into())
        .h_9()
        .flex_shrink_0()
        .px_3()
        .border_b_1()
        .border_color(colors.border)
        .bg(if blame.rev_override.is_some() {
            colors.info.opacity(0.08)
        } else {
            colors.sidebar.opacity(0.65)
        })
        .flex()
        .items_center()
        .gap_2()
        .overflow_hidden()
        .children(rev_controls)
        .child(if let Some(line) = selected_line.as_ref() {
            render_blame_annotation(line, blame, colors, cx.theme().mono_font_family.clone())
        } else {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(crate::t!("blame.hover_hint").to_string())
                .into_any_element()
        });

    let (prepared_rows, blame_highlighter) =
        cached_blame_render(path, file_blame, on_request_redraw.clone(), cx);
    let lines_arc = Arc::clone(file_blame);
    let on_toggle_line = blame.on_toggle_line.clone();
    let on_click_code_line = blame
        .on_click_code_line
        .clone()
        .unwrap_or_else(|| blame.on_toggle_line.clone());
    let expanded_line_no = blame.expanded_line.as_ref().map(|p| p.line());
    let cursor_line_no = blame.cursor_line;
    let scroll_handle = blame.scroll_handle.clone();
    let on_row_context_menu = blame.on_row_context_menu.clone();
    let blame_gutter_width = crate::types::current_code_diff_font_size(cx) * 19.5;
    let overlay_render_for_rows = overlay_render_fn;
    let overlay_lines_for_rows = overlay_marker_lines;

    let inline_slot_el: Option<AnyElement> = annotation_layer.and_then(|layer| {
        let renderer = layer.render_inline_widget.clone()?;
        let anchor = layer
            .inline_anchors
            .iter()
            .find(|a| a.path() == path_str.as_ref())?
            .clone();
        #[derive(IntoElement)]
        struct BlameInlineSlot {
            anchor: githunk_diff::DiffInlineSlotAnchor,
            renderer: githunk_plugin_api::InlineWidgetRenderFn,
        }
        impl RenderOnce for BlameInlineSlot {
            fn render(self, window: &mut gpui_kit::Window, cx: &mut App) -> impl IntoElement {
                (self.renderer)(&self.anchor, window, cx)
                    .unwrap_or_else(|| div().into_any_element())
            }
        }
        Some(
            div()
                .flex_shrink_0()
                .w_full()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(colors.border)
                .bg(colors.background)
                .child(BlameInlineSlot { anchor, renderer })
                .into_any_element(),
        )
    });

    div()
        .debug_selector(|| "idea-blame-view".into())
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .bg(colors.background)
        .when_some(blame.focus_handle.as_ref(), |el, handle| {
            el.track_focus(handle).key_context("CodeCursorView")
        })
        .child(top_bar)
        .children(inline_slot_el)
        .child(
            div()
                .debug_selector(|| "idea-blame-list-container".into())
                .flex_1()
                .min_h_0()
                .min_w_0()
                .relative()
                .overflow_hidden()
                .child(
                    // Full-height left Blame sidebar backdrop so short files
                    // still keep the gutter column and divider aligned down to
                    // the bottom edge, matching Diff's full-height frame.
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(blame_gutter_width)
                        .bg(colors.sidebar.opacity(0.35))
                        .border_r_1()
                        .border_color(colors.border),
                )
                .child(render_viewport_height_observer("blame", on_request_redraw))
                .child(
                    gpui_kit::uniform_list(
                        "idea-blame-rows",
                        line_count + bottom_spacer_rows_for("blame"),
                        move |range, window, cx| {
                            let theme = cx.theme();
                            let colors = theme.colors;
                            let rem = window.rem_size();
                            let font_size = rem * (f32::from(theme.mono_font_size) / 16.);
                            let font_family = theme.mono_font_family.clone();
                            let row_height = font_size * 1.6;
                            let line_number_width =
                                githunk_diff::line_number_column_width(line_count, font_size);
                            let date_width = font_size * 6.4;
                            range
                                .map(|ix| {
                                    if ix >= line_count {
                                        return div()
                                            .id(("idea-blame-spacer", ix))
                                            .h(row_height)
                                            .w_full()
                                            .into_any_element();
                                    }
                                    let entry = &lines_arc.lines[ix];
                                    let row = &prepared_rows[ix];
                                    let is_selected = expanded_line_no == Some(entry.line);
                                    let is_cursor = cursor_line_no == Some(entry.line);
                                    let line_search_spans = matched_spans.get(&entry.line);
                                    let same_commit = entry.oid.is_some()
                                        && highlight_oid.is_some()
                                        && entry.oid == highlight_oid;
                                    let gutter_bg = if entry.oid.is_none() {
                                        colors.warning.opacity(if same_commit || is_selected {
                                            0.24
                                        } else {
                                            0.12
                                        })
                                    } else if same_commit || is_selected {
                                        colors.primary.opacity(0.24)
                                    } else {
                                        colors.primary.opacity(0.04 + 0.14 * row.recency)
                                    };
                                    let bar_color = if entry.oid.is_none() {
                                        colors.warning
                                    } else {
                                        colors.primary.opacity(if same_commit || is_selected {
                                            1.0
                                        } else {
                                            0.25 + 0.65 * row.recency
                                        })
                                    };
                                    let code_bg = if is_selected {
                                        colors.primary.opacity(0.14)
                                    } else if same_commit {
                                        colors.primary.opacity(0.08)
                                    } else if line_search_spans.is_some() {
                                        colors.warning.opacity(0.08)
                                    } else {
                                        colors.background
                                    };
                                    let cursor_border_color = colors.foreground.opacity(0.11);
                                    let pos = DiffLinePosition::new(
                                        path_str.clone(),
                                        DiffSide::Modified,
                                        entry.line,
                                    );
                                    let pos_for_code = pos.clone();
                                    let pos_for_marker = pos.clone();
                                    let line_no_for_menu = entry.line;
                                    let on_row_menu = on_row_context_menu.clone();
                                    let on_toggle = on_toggle_line.clone();
                                    let on_click_code = on_click_code_line.clone();
                                    let tooltip = row.tooltip.clone();

                                    // Compute Tree-sitter highlights on demand for visible rows
                                    // only, then append dynamic search span highlights.
                                    let content_len = row.content.len();
                                    let mut highlights = blame_row_highlights(
                                        row,
                                        blame_highlighter.as_deref(),
                                        &theme.highlight_theme,
                                    );
                                    if let Some(spans) = line_search_spans {
                                        for (span, bg) in spans {
                                            let start = span.start.min(content_len);
                                            let end = span.end.min(content_len);
                                            if start < end
                                                && row.content.is_char_boundary(start)
                                                && row.content.is_char_boundary(end)
                                            {
                                                highlights.push((
                                                    start..end,
                                                    gpui_kit::HighlightStyle {
                                                        background_color: Some(bg.unwrap_or_else(
                                                            || colors.warning.opacity(0.45),
                                                        )),
                                                        ..Default::default()
                                                    },
                                                ));
                                            }
                                        }
                                    }
                                    let code_el: AnyElement = if highlights.is_empty() {
                                        row.content.clone().into_any_element()
                                    } else {
                                        gpui_kit::StyledText::new(row.content.clone())
                                            .with_highlights(highlights)
                                            .into_any_element()
                                    };

                                    let line_no = entry.line;
                                    div()
                                        .id(("idea-blame-row", line_no))
                                        .relative()
                                        .h(row_height)
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .bg(code_bg)
                                        .when(is_cursor, |d| {
                                            d.child(
                                                div()
                                                    .absolute()
                                                    .inset_0()
                                                    .border_t_1()
                                                    .border_b_1()
                                                    .border_color(cursor_border_color),
                                            )
                                        })
                                        .font_family(font_family.clone())
                                        .text_size(font_size)
                                        .line_height(row_height)
                                        .child(
                                            div()
                                                .id(("idea-blame-gutter", line_no))
                                                .w(blame_gutter_width)
                                                .h_full()
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .pr_2()
                                                .bg(gutter_bg)
                                                .hover(|g| g.bg(colors.primary.opacity(0.18)))
                                                .border_r_1()
                                                .border_color(colors.border)
                                                .when(!row.prev_same && ix > 0, |g| {
                                                    g.border_t_1()
                                                        .border_color(colors.border.opacity(0.5))
                                                })
                                                .hoverable_tooltip(move |window, cx| {
                                                    gpui_kit::component::tooltip::Tooltip::new(
                                                        tooltip.clone(),
                                                    )
                                                    .build(window, cx)
                                                })
                                                .on_click(move |_, window, cx| {
                                                    on_toggle(pos.clone(), window, cx);
                                                })
                                                .child(
                                                    div()
                                                        .w(px(3.0))
                                                        .h_full()
                                                        .flex_shrink_0()
                                                        .bg(bar_color),
                                                )
                                                .when(!row.prev_same, |g| {
                                                    g.child(
                                                        div()
                                                            .w(date_width)
                                                            .flex_shrink_0()
                                                            .text_color(colors.muted_foreground)
                                                            .child(row.date.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_color(if entry.oid.is_some() {
                                                                colors.foreground
                                                            } else {
                                                                colors.warning
                                                            })
                                                            .child(row.author.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .text_color(colors.muted_foreground)
                                                            .child(row.short_oid.clone()),
                                                    )
                                                }),
                                        )
                                        .child({
                                            let code_cell = div()
                                                .id(("idea-blame-code", line_no))
                                                .test_support()
                                                .when(is_cursor, |el| {
                                                    el.debug_selector(|| "blame-cursor-row".into())
                                                })
                                                .flex_1()
                                                .min_w_0()
                                                .h_full()
                                                .flex()
                                                .items_center()
                                                .on_click(move |_, window, cx| {
                                                    on_click_code(pos_for_code.clone(), window, cx);
                                                })
                                                .when_some(
                                                    overlay_render_for_rows.as_ref(),
                                                    |el, render_marker| {
                                                        let has_marker = overlay_lines_for_rows
                                                            .as_ref()
                                                            .is_some_and(|lines| {
                                                                lines.contains(&entry.line)
                                                            });
                                                        el.child(
                                                            div()
                                                                .id((
                                                                    "blame-annotation-marker-slot",
                                                                    line_no,
                                                                ))
                                                                .w(row_height)
                                                                .h_full()
                                                                .flex_shrink_0()
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    |_, _, cx| {
                                                                        cx.stop_propagation()
                                                                    },
                                                                )
                                                                .when(has_marker, |slot| {
                                                                    slot.children((render_marker)(
                                                                        &pos_for_marker,
                                                                        row_height,
                                                                        cx,
                                                                    ))
                                                                }),
                                                        )
                                                    },
                                                )
                                                .child(
                                                    div()
                                                        .w(line_number_width)
                                                        .flex_shrink_0()
                                                        .px(githunk_diff::LINE_NUMBER_PAD_X)
                                                        .text_right()
                                                        .text_color(if is_cursor {
                                                            colors.foreground
                                                        } else {
                                                            colors.muted_foreground
                                                        })
                                                        .child(row.line_label.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .debug_selector(move || {
                                                            format!("idea-blame-code-{ix}")
                                                        })
                                                        .flex_1()
                                                        .min_w_0()
                                                        .px_2()
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .cursor_text()
                                                        .text_color(colors.foreground)
                                                        .child(code_el),
                                                );
                                            if let Some(build_menu) = on_row_menu {
                                                use gpui_kit::component::menu::ContextMenuExt as _;
                                                code_cell
                                                    .context_menu(move |menu, window, cx| {
                                                        build_menu(
                                                            line_no_for_menu,
                                                            menu,
                                                            window,
                                                            cx,
                                                        )
                                                    })
                                                    .occlude(true)
                                                    .into_any_element()
                                            } else {
                                                code_cell.into_any_element()
                                            }
                                        })
                                        .into_any_element()
                                })
                                .collect()
                        },
                    )
                    .size_full()
                    .py(githunk_diff::CODE_VIEW_PADDING_Y)
                    .track_scroll(&scroll_handle),
                )
                .vertical_scrollbar(&scroll_handle),
        )
        .children(search_overlays)
        .into_any_element()
}

/// Builds a reusable leading [`DiffGutterLane`] displaying Git blame author,
/// date, and short commit SHA alongside any line in `NativeDiff`.
pub fn build_blame_gutter_lane(
    file_blame: Arc<githunk_core::FileBlame>,
    blame: BlameViewLayer,
    colors: ThemeColor,
) -> DiffGutterLane {
    let on_toggle_line = blame.on_toggle_line.clone();
    DiffGutterLane {
        id: SharedString::from("blame"),
        width: px(164.0),
        render_cell: Rc::new(move |pos, row_height, _window, cx| {
            let entry = file_blame.line(pos.line())?;
            let short = if entry.oid.is_some() {
                entry.short_oid.as_str()
            } else {
                "local"
            };
            let date = if entry.oid.is_some() {
                format_blame_date(entry.author_time)
            } else {
                "—".to_owned()
            };
            let on_click = on_toggle_line.clone();
            let pos_click = pos.clone();
            Some(
                div()
                    .h(row_height)
                    .w_full()
                    .px_1p5()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(colors.muted_foreground)
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_click(pos_click.clone(), window, cx);
                    })
                    .child(
                        div()
                            .w(px(52.0))
                            .flex_shrink_0()
                            .truncate()
                            .child(short.to_owned()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(entry.author.clone()),
                    )
                    .child(div().flex_shrink_0().child(date))
                    .into_any_element(),
            )
        }),
    }
}

pub(super) fn format_blame_date(unix_secs: i64) -> String {
    if unix_secs <= 0 {
        return String::new();
    }
    let days = unix_secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}")
}
