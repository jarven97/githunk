use super::*;
use crate::backend::{
    RenderedCell, TerminalCursorShape, TerminalRenderSnapshot, TerminalUnderlineStyle,
};
use crate::glyph_draw::{
    DrawQuad, emit_custom_underline, emit_geometric_glyph, is_geometric_glyph,
};

pub(super) struct TerminalElement {
    pub(super) view: Entity<TerminalView>,
    pub(super) focus_handle: FocusHandle,
}

pub(super) struct BgQuad {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) color: Hsla,
}

pub(super) struct CursorPaint {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) color: Hsla,
    pub(super) shape: TerminalCursorShape,
    pub(super) focused: bool,
}

pub(super) struct TextChunkPaint {
    pub(super) origin: Point<Pixels>,
    pub(super) shaped: gpui_kit::ShapedLine,
}

pub(super) struct MarkedTextPaint {
    pub(super) origin: Point<Pixels>,
    pub(super) shaped: gpui_kit::ShapedLine,
    pub(super) bg_bounds: Bounds<Pixels>,
    pub(super) bg_color: Hsla,
}

pub(super) struct ScrollbarPaint {
    pub(super) track_bounds: Bounds<Pixels>,
    pub(super) thumb_bounds: Bounds<Pixels>,
    pub(super) track_color: Option<Hsla>,
    pub(super) thumb_color: Hsla,
    pub(super) markers: Vec<(Pixels, Hsla)>,
}

pub(super) struct TerminalPrepaint {
    pub(super) bg_color: Hsla,
    pub(super) bg_quads: Vec<BgQuad>,
    pub(super) fg_quads: Vec<DrawQuad>,
    pub(super) text_chunks: Vec<TextChunkPaint>,
    pub(super) cursor: Option<CursorPaint>,
    pub(super) marked: Option<MarkedTextPaint>,
    pub(super) scrollbar: Option<ScrollbarPaint>,
    pub(super) bell_flash: Option<Hsla>,
    pub(super) line_height: Pixels,
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = TerminalPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = gpui_kit::relative(1.0).into();
        style.size.height = gpui_kit::relative(1.0).into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let font_family = theme.mono_font_family.clone();
        let (cfg, font_delta) = {
            let v = self.view.read(cx);
            (v.current_settings(), v.font_size_delta)
        };
        let base_px = if cfg.font_size > 0.0 {
            cfg.font_size
        } else {
            f32::from(theme.mono_font_size)
        };
        let effective_px = (base_px + font_delta).clamp(9.0, 32.0);
        let font_size = window.rem_size() * (effective_px / 16.0);
        let cell_size =
            measure_cell_size_with_ratio(&font_family, font_size, cfg.line_height, window);
        let line_height = cell_size.height;

        let (cols, rows) = grid_size_for_bounds(bounds.size, cell_size);
        let (snapshot, marked_text, focused, scrollbar_active, bell_flashing, mut row_cache) =
            self.view.update(cx, |view, _| {
                view.last_bounds = Some(bounds);
                view.last_cell_size = Some(cell_size);
                let snapshot = view.render_snapshot(cols, rows, cell_size, colors);
                let cache = std::mem::take(&mut view.row_shape_cache);
                let bell_flashing = view
                    .bell_flash_until
                    .is_some_and(|until| web_time::Instant::now() < until);
                (
                    snapshot,
                    view.marked_text.clone(),
                    view.focus_handle.is_focused(window),
                    view.scrollbar_drag.is_some() || view.scrollbar_hovered,
                    bell_flashing,
                    cache,
                )
            });

        let Some(TerminalRenderSnapshot {
            screen_lines,
            screen_cols,
            history_size,
            grid_rows,
            cursor: cursor_info,
            display_offset,
        }) = snapshot
        else {
            self.view.update(cx, |view, _| {
                view.row_shape_cache = row_cache;
            });
            return TerminalPrepaint {
                bg_color: colors.background,
                bg_quads: Vec::new(),
                fg_quads: Vec::new(),
                text_chunks: Vec::new(),
                cursor: None,
                marked: None,
                scrollbar: None,
                bell_flash: None,
                line_height,
            };
        };

        let origin_x = bounds.left() + px(TERMINAL_PADDING_X);
        let origin_y = bounds.top() + px(TERMINAL_PADDING_Y);
        let mut bg_quads = Vec::new();
        let mut fg_quads = Vec::new();
        let mut text_chunks = Vec::new();
        row_cache.truncate(grid_rows.len());

        for (row_idx, row) in grid_rows.iter().enumerate() {
            let y = origin_y + cell_size.height * row_idx as f32;

            let mut col = 0;
            while col < screen_cols {
                if let Some(bg) = row[col].bg {
                    let start = col;
                    while col < screen_cols && row[col].bg == Some(bg) {
                        col += 1;
                    }
                    bg_quads.push(BgQuad {
                        bounds: Bounds::new(
                            point(origin_x + cell_size.width * start as f32, y),
                            size(cell_size.width * (col - start) as f32, cell_size.height),
                        ),
                        color: bg,
                    });
                } else {
                    col += 1;
                }
            }

            for (col_idx, cell) in row.iter().enumerate().take(screen_cols) {
                if cell.spacer {
                    continue;
                }
                let cell_w = if cell.wide {
                    cell_size.width * 2.0
                } else {
                    cell_size.width
                };
                let cell_bounds = Bounds::new(
                    point(origin_x + cell_size.width * col_idx as f32, y),
                    size(cell_w, cell_size.height),
                );
                if is_geometric_glyph(cell.c) {
                    emit_geometric_glyph(cell.c, cell_bounds, cell.fg, &mut fg_quads);
                }
                if matches!(
                    cell.underline_style,
                    TerminalUnderlineStyle::Double
                        | TerminalUnderlineStyle::Dotted
                        | TerminalUnderlineStyle::Dashed
                ) {
                    let ul_color = cell.underline_color.unwrap_or(cell.fg);
                    emit_custom_underline(
                        cell.underline_style,
                        cell_bounds,
                        ul_color,
                        &mut fg_quads,
                    );
                }
            }

            let cache_hit = row_cache.get(row_idx).is_some_and(|cached| {
                cached.font_family == font_family
                    && cached.font_size == font_size
                    && cached.cells.as_slice() == row.as_slice()
            });
            if cache_hit {
                for (start_col, shaped) in &row_cache[row_idx].chunks {
                    text_chunks.push(TextChunkPaint {
                        origin: point(origin_x + cell_size.width * *start_col as f32, y),
                        shaped: shaped.clone(),
                    });
                }
                continue;
            }

            let mut shaped_row_chunks = Vec::new();
            let mut col = 0;
            while col < screen_cols {
                let cell = &row[col];
                if cell.spacer || is_geometric_glyph(cell.c) {
                    col += 1;
                    continue;
                }
                let is_blank_space = (cell.c == ' ' || cell.c == '\0')
                    && cell.zerowidth.is_none()
                    && !cell.has_underline()
                    && !cell.strikeout;
                if is_blank_space {
                    col += 1;
                    continue;
                }

                let start_col = col;
                let mut text = String::new();
                let mut runs = Vec::<TextRun>::new();

                if cell.wide {
                    let before_len = text.len();
                    text.push(if cell.c == '\0' { ' ' } else { cell.c });
                    if let Some(zw) = &cell.zerowidth {
                        for &zc in zw.iter() {
                            text.push(zc);
                        }
                    }
                    runs.push(text_run_for_cell(
                        &font_family,
                        text.len() - before_len,
                        cell,
                    ));
                    col += 1;
                } else {
                    while col < screen_cols {
                        let next = &row[col];
                        let next_blank = (next.c == ' ' || next.c == '\0')
                            && next.zerowidth.is_none()
                            && !next.has_underline()
                            && !next.strikeout;
                        if next.spacer || next.wide || next_blank || is_geometric_glyph(next.c) {
                            break;
                        }
                        let before_len = text.len();
                        text.push(if next.c == '\0' { ' ' } else { next.c });
                        if let Some(zw) = &next.zerowidth {
                            for &zc in zw.iter() {
                                text.push(zc);
                            }
                        }
                        let run = text_run_for_cell(&font_family, text.len() - before_len, next);
                        if let Some(last) = runs.last_mut()
                            && last.font == run.font
                            && last.color == run.color
                            && last.underline == run.underline
                            && last.strikethrough == run.strikethrough
                        {
                            last.len += run.len;
                        } else {
                            runs.push(run);
                        }
                        col += 1;
                    }
                }

                if !text.is_empty() {
                    let shaped =
                        window
                            .text_system()
                            .shape_line(text.into(), font_size, &runs, None);
                    text_chunks.push(TextChunkPaint {
                        origin: point(origin_x + cell_size.width * start_col as f32, y),
                        shaped: shaped.clone(),
                    });
                    shaped_row_chunks.push((start_col, shaped));
                }
            }
            if row_idx < row_cache.len() {
                let cached = &mut row_cache[row_idx];
                cached.cells.clear();
                cached.cells.extend_from_slice(row);
                cached.font_family = font_family.clone();
                cached.font_size = font_size;
                cached.chunks = shaped_row_chunks;
            } else {
                row_cache.push(CachedShapedRow {
                    cells: row.clone(),
                    font_family: font_family.clone(),
                    font_size,
                    chunks: shaped_row_chunks,
                });
            }
        }
        self.view.update(cx, |view, _| {
            view.row_shape_cache = row_cache;
            view.backend_mut().recycle_grid_rows(grid_rows);
        });

        let search_highlights = self
            .view
            .read(cx)
            .search
            .viewport_highlights(display_offset, screen_lines);
        for hl in search_highlights {
            let y = origin_y + cell_size.height * hl.row as f32;
            let x = origin_x + cell_size.width * hl.start_col as f32;
            let span = (hl.end_col.saturating_sub(hl.start_col) + 1) as f32;
            let color = if hl.is_active {
                colors.primary.opacity(0.55)
            } else {
                colors.yellow.opacity(0.32)
            };
            bg_quads.push(BgQuad {
                bounds: Bounds::new(point(x, y), size(cell_size.width * span, cell_size.height)),
                color,
            });
        }

        if let Some(link) = self.view.read(cx).hovered_link.clone()
            && link.row < screen_lines
        {
            let y = origin_y + cell_size.height * (link.row as f32 + 1.0) - px(2.0);
            let x = origin_x + cell_size.width * link.start_col as f32;
            let span = (link.end_col.saturating_sub(link.start_col) + 1) as f32;
            bg_quads.push(BgQuad {
                bounds: Bounds::new(point(x, y), size(cell_size.width * span, px(1.5))),
                color: colors.primary,
            });
        }

        let cursor = cursor_info.and_then(|info| {
            if info.shape == TerminalCursorShape::Hidden
                || info.row < 0
                || (info.row as usize) >= screen_lines
            {
                return None;
            }
            let shape = cfg.cursor_shape.unwrap_or(info.shape);
            let cursor_x = origin_x + cell_size.width * info.col as f32;
            let cursor_y = origin_y + cell_size.height * info.row as f32;
            let cursor_bounds = match shape {
                TerminalCursorShape::Underline => Bounds::new(
                    point(cursor_x, cursor_y + cell_size.height - px(2.0)),
                    size(cell_size.width, px(2.0)),
                ),
                TerminalCursorShape::Beam => {
                    Bounds::new(point(cursor_x, cursor_y), size(px(2.0), cell_size.height))
                }
                TerminalCursorShape::Block
                | TerminalCursorShape::HollowBlock
                | TerminalCursorShape::Hidden => Bounds::new(point(cursor_x, cursor_y), cell_size),
            };
            Some(CursorPaint {
                bounds: cursor_bounds,
                color: colors.primary,
                shape,
                focused,
            })
        });

        let marked = marked_text
            .as_deref()
            .filter(|text| !text.is_empty())
            .map(|text| {
                let (row, col) = cursor_info
                    .map(|info| {
                        (
                            (info.row.max(0) as usize).min(screen_lines.saturating_sub(1)),
                            info.col,
                        )
                    })
                    .unwrap_or((0, 0));
                let run = TextRun {
                    len: text.len(),
                    font: mono_font(&font_family, false, false),
                    color: colors.foreground,
                    underline: Some(UnderlineStyle {
                        thickness: px(1.0),
                        color: Some(colors.primary),
                        wavy: false,
                    }),
                    ..Default::default()
                };
                let shaped = window.text_system().shape_line(
                    text.to_owned().into(),
                    font_size,
                    std::slice::from_ref(&run),
                    None,
                );
                let bg_width = shaped.width.max(cell_size.width);
                let max_x = (bounds.right() - px(TERMINAL_PADDING_X) - bg_width).max(origin_x);
                let raw_x = origin_x + cell_size.width * col as f32;
                let origin = point(
                    raw_x.clamp(origin_x, max_x),
                    origin_y + cell_size.height * row as f32,
                );
                let bg_bounds = Bounds::new(origin, size(bg_width, cell_size.height));
                MarkedTextPaint {
                    origin,
                    shaped,
                    bg_bounds,
                    bg_color: colors.muted,
                }
            });

        let command_marks = self.view.read(cx).backend().command_marks();
        let scrollbar =
            compute_scrollbar_geometry(bounds, history_size, screen_lines, display_offset).map(
                |geom| {
                    let total = (history_size + screen_lines).max(1) as f32;
                    let track_top = f32::from(geom.track_bounds.top());
                    let track_h = f32::from(geom.track_bounds.size.height);
                    let markers = command_marks
                        .iter()
                        .map(|mark| {
                            let pos = (mark.line + history_size as i32).max(0) as f32;
                            let ratio = (pos / total).clamp(0.0, 1.0);
                            let y = px(track_top + ratio * track_h);
                            let color = match mark.exit_code {
                                Some(0) => colors.green,
                                Some(_) => colors.red,
                                None => colors.muted_foreground,
                            };
                            (y, color)
                        })
                        .collect();
                    ScrollbarPaint {
                        track_bounds: geom.track_bounds,
                        thumb_bounds: geom.thumb_bounds,
                        track_color: scrollbar_active.then_some(colors.border.opacity(0.25)),
                        thumb_color: if scrollbar_active {
                            colors.muted_foreground.opacity(0.72)
                        } else {
                            colors.muted_foreground.opacity(0.35)
                        },
                        markers,
                    }
                },
            );

        TerminalPrepaint {
            bg_color: colors.background,
            bg_quads,
            fg_quads,
            text_chunks,
            cursor,
            marked,
            scrollbar,
            bell_flash: bell_flashing.then_some(colors.primary.opacity(0.14)),
            line_height,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.handle_input(
            &self.focus_handle,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        window.paint_quad(fill(bounds, prepaint.bg_color));
        for quad_item in &prepaint.bg_quads {
            window.paint_quad(fill(quad_item.bounds, quad_item.color));
        }

        if let Some(cursor) = &prepaint.cursor
            && cursor.focused
            && matches!(cursor.shape, TerminalCursorShape::Block)
        {
            window.paint_quad(fill(cursor.bounds, cursor.color.opacity(0.45)));
        }

        for chunk in &prepaint.text_chunks {
            let _ = chunk.shaped.paint(
                chunk.origin,
                prepaint.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        for quad_item in &prepaint.fg_quads {
            window.paint_quad(fill(quad_item.bounds, quad_item.color));
        }

        if let Some(cursor) = &prepaint.cursor
            && (!cursor.focused || !matches!(cursor.shape, TerminalCursorShape::Block))
        {
            match cursor.shape {
                TerminalCursorShape::HollowBlock | TerminalCursorShape::Block => {
                    window.paint_quad(quad(
                        cursor.bounds,
                        Corners::default(),
                        prepaint.bg_color.opacity(0.0),
                        Edges::all(px(1.0)),
                        cursor.color,
                        gpui_kit::BorderStyle::default(),
                    ));
                }
                TerminalCursorShape::Underline | TerminalCursorShape::Beam => {
                    window.paint_quad(fill(cursor.bounds, cursor.color));
                }
                TerminalCursorShape::Hidden => {}
            }
        }

        if let Some(marked) = &prepaint.marked {
            window.paint_quad(fill(marked.bg_bounds, marked.bg_color));
            let _ = marked.shaped.paint(
                marked.origin,
                prepaint.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        if let Some(flash) = prepaint.bell_flash {
            window.paint_quad(fill(bounds, flash));
        }

        if let Some(scrollbar) = &prepaint.scrollbar {
            if let Some(track_color) = scrollbar.track_color {
                window.paint_quad(fill(scrollbar.track_bounds, track_color));
            }
            for &(marker_y, marker_color) in &scrollbar.markers {
                let marker_bounds = Bounds::new(
                    point(scrollbar.track_bounds.left() + px(1.0), marker_y),
                    size(scrollbar.track_bounds.size.width - px(2.0), px(2.0)),
                );
                window.paint_quad(fill(marker_bounds, marker_color.opacity(0.85)));
            }
            window.paint_quad(quad(
                scrollbar.thumb_bounds,
                Corners::all(px(SCROLLBAR_THUMB_WIDTH * 0.5)),
                scrollbar.thumb_color,
                Edges::default(),
                scrollbar.thumb_color,
                gpui_kit::BorderStyle::default(),
            ));
        }
    }
}

pub(super) fn mono_font(family: &SharedString, bold: bool, italic: bool) -> Font {
    Font {
        family: family.clone(),
        weight: if bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        },
        style: if italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
        ..Default::default()
    }
}

pub(super) fn text_run_for_cell(family: &SharedString, len: usize, cell: &RenderedCell) -> TextRun {
    let underline = match cell.underline_style {
        TerminalUnderlineStyle::Single => Some(UnderlineStyle {
            thickness: px(1.0),
            color: Some(cell.underline_color.unwrap_or(cell.fg)),
            wavy: false,
        }),
        TerminalUnderlineStyle::Curly => Some(UnderlineStyle {
            thickness: px(1.0),
            color: Some(cell.underline_color.unwrap_or(cell.fg)),
            wavy: true,
        }),
        _ => None,
    };
    TextRun {
        len,
        font: mono_font(family, cell.bold, cell.italic),
        color: cell.fg,
        background_color: None,
        underline,
        strikethrough: cell.strikeout.then_some(StrikethroughStyle {
            thickness: px(1.0),
            color: Some(cell.fg),
        }),
    }
}

pub(super) fn measure_cell_size_with_ratio(
    family: &SharedString,
    font_size: Pixels,
    line_height_ratio: f32,
    window: &Window,
) -> Size<Pixels> {
    let run = TextRun {
        len: 1,
        font: mono_font(family, false, false),
        ..Default::default()
    };
    let shaped =
        window
            .text_system()
            .shape_line("M".into(), font_size, std::slice::from_ref(&run), None);
    let width = shaped.width.max(px(6.0));
    let ratio = line_height_ratio.clamp(1.0, 2.0);
    let height = (font_size * ratio).ceil().max(px(12.0));
    size(width, height)
}

pub(super) fn grid_size_for_bounds(
    bounds_size: Size<Pixels>,
    cell_size: Size<Pixels>,
) -> (u16, u16) {
    let usable_w = (f32::from(bounds_size.width) - TERMINAL_PADDING_X * 2.0).max(0.0);
    let usable_h = (f32::from(bounds_size.height) - TERMINAL_PADDING_Y * 2.0).max(0.0);
    let cell_w = f32::from(cell_size.width).max(1.0);
    let cell_h = f32::from(cell_size.height).max(1.0);
    let cols = ((usable_w / cell_w).floor() as u16).max(MIN_COLUMNS);
    let rows = ((usable_h / cell_h).floor() as u16).max(MIN_ROWS);
    (cols, rows)
}
