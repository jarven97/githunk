use super::*;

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
    pub(super) shape: CursorShape,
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
}

pub(super) struct TerminalPrepaint {
    pub(super) bg_color: Hsla,
    pub(super) bg_quads: Vec<BgQuad>,
    pub(super) text_chunks: Vec<TextChunkPaint>,
    pub(super) cursor: Option<CursorPaint>,
    pub(super) marked: Option<MarkedTextPaint>,
    pub(super) scrollbar: Option<ScrollbarPaint>,
    pub(super) line_height: Pixels,
}

#[derive(Clone, Copy)]
pub(super) struct RenderedCell {
    pub(super) c: char,
    pub(super) fg: Hsla,
    pub(super) bg: Option<Hsla>,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) underline: bool,
    pub(super) strikeout: bool,
    pub(super) wide: bool,
    pub(super) spacer: bool,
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
        let font_size = theme.mono_font_size;
        let cell_size = measure_cell_size(&font_family, font_size, window);
        let line_height = cell_size.height;

        let (cols, rows) = grid_size_for_bounds(bounds.size, cell_size);
        let (session_term, marked_text, focused, scrollbar_active) =
            self.view.update(cx, |view, _| {
                view.last_bounds = Some(bounds);
                view.last_cell_size = Some(cell_size);
                if view.last_grid_size != (cols, rows) {
                    view.last_grid_size = (cols, rows);
                    if let Some(session) = &view.session {
                        session.resize(cols, rows, cell_size);
                    }
                }
                (
                    view.session.as_ref().map(|session| session.term.clone()),
                    view.marked_text.clone(),
                    view.focus_handle.is_focused(window),
                    view.scrollbar_drag.is_some() || view.scrollbar_hovered,
                )
            });

        let Some(term_arc) = session_term else {
            return TerminalPrepaint {
                bg_color: colors.background,
                bg_quads: Vec::new(),
                text_chunks: Vec::new(),
                cursor: None,
                marked: None,
                scrollbar: None,
                line_height,
            };
        };

        let (screen_lines, screen_cols, history_size, grid_rows, cursor_info, display_offset) = {
            let term = term_arc.lock();
            let content = term.renderable_content();
            let screen_lines = term.screen_lines();
            let screen_cols = term.columns();
            let history_size = term.grid().history_size();
            let default_cell = RenderedCell {
                c: ' ',
                fg: colors.foreground,
                bg: None,
                bold: false,
                italic: false,
                underline: false,
                strikeout: false,
                wide: false,
                spacer: false,
            };
            let mut grid_rows = vec![vec![default_cell; screen_cols]; screen_lines];

            for indexed in content.display_iter {
                let row = indexed.point.line.0 + content.display_offset as i32;
                let col = indexed.point.column.0;
                if row < 0 || row as usize >= screen_lines || col >= screen_cols {
                    continue;
                }
                let flags = indexed.cell.flags;
                let selected = content.selection.is_some_and(|selection| {
                    selection.contains_cell(&indexed, content.cursor.point, content.cursor.shape)
                });
                let mut fg = ansi_color_to_hsla(
                    indexed.cell.fg,
                    content.colors,
                    colors,
                    flags.contains(Flags::BOLD),
                    flags.contains(Flags::DIM),
                );
                let mut bg = match indexed.cell.bg {
                    Color::Named(NamedColor::Background) => None,
                    other => Some(ansi_color_to_hsla(
                        other,
                        content.colors,
                        colors,
                        false,
                        false,
                    )),
                };
                if flags.contains(Flags::INVERSE) {
                    let prev_fg = fg;
                    fg = bg.unwrap_or(colors.background);
                    bg = Some(prev_fg);
                }
                if selected {
                    bg = Some(colors.primary.opacity(0.28));
                }
                if flags.contains(Flags::HIDDEN) {
                    fg = bg.unwrap_or(colors.background);
                }
                grid_rows[row as usize][col] = RenderedCell {
                    c: indexed.cell.c,
                    fg,
                    bg,
                    bold: flags.contains(Flags::BOLD),
                    italic: flags.contains(Flags::ITALIC),
                    underline: flags.intersects(Flags::ALL_UNDERLINES),
                    strikeout: flags.contains(Flags::STRIKEOUT),
                    wide: flags.contains(Flags::WIDE_CHAR),
                    spacer: flags
                        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
                };
            }

            (
                screen_lines,
                screen_cols,
                history_size,
                grid_rows,
                content.cursor,
                content.display_offset,
            )
        };

        let origin_x = bounds.left() + px(TERMINAL_PADDING_X);
        let origin_y = bounds.top() + px(TERMINAL_PADDING_Y);
        let mut bg_quads = Vec::new();
        let mut text_chunks = Vec::new();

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

            let mut col = 0;
            while col < screen_cols {
                let cell = row[col];
                if cell.spacer {
                    col += 1;
                    continue;
                }
                let is_blank_space =
                    (cell.c == ' ' || cell.c == '\0') && !cell.underline && !cell.strikeout;
                if is_blank_space {
                    col += 1;
                    continue;
                }

                let start_col = col;
                let mut text = String::new();
                let mut runs = Vec::<TextRun>::new();

                if cell.wide {
                    let ch = if cell.c == '\0' { ' ' } else { cell.c };
                    let mut buf = [0u8; 4];
                    let s = ch.encode_utf8(&mut buf);
                    text.push_str(s);
                    runs.push(text_run_for_cell(&font_family, s.len(), cell));
                    col += 1;
                } else {
                    while col < screen_cols {
                        let next = row[col];
                        let next_blank =
                            (next.c == ' ' || next.c == '\0') && !next.underline && !next.strikeout;
                        if next.spacer || next.wide || next_blank {
                            break;
                        }
                        let ch = next.c;
                        let mut buf = [0u8; 4];
                        let s = ch.encode_utf8(&mut buf);
                        text.push_str(s);
                        let run = text_run_for_cell(&font_family, s.len(), next);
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
                        shaped,
                    });
                }
            }
        }

        let cursor_row = cursor_info.point.line.0 + display_offset as i32;
        let cursor = if cursor_info.shape != CursorShape::Hidden
            && cursor_row >= 0
            && (cursor_row as usize) < screen_lines
        {
            let cursor_x = origin_x + cell_size.width * cursor_info.point.column.0 as f32;
            let cursor_y = origin_y + cell_size.height * cursor_row as f32;
            let cursor_bounds = match cursor_info.shape {
                CursorShape::Underline => Bounds::new(
                    point(cursor_x, cursor_y + cell_size.height - px(2.0)),
                    size(cell_size.width, px(2.0)),
                ),
                CursorShape::Beam => {
                    Bounds::new(point(cursor_x, cursor_y), size(px(2.0), cell_size.height))
                }
                CursorShape::Block | CursorShape::HollowBlock | CursorShape::Hidden => {
                    Bounds::new(point(cursor_x, cursor_y), cell_size)
                }
            };
            Some(CursorPaint {
                bounds: cursor_bounds,
                color: colors.primary,
                shape: cursor_info.shape,
                focused,
            })
        } else {
            None
        };

        let marked = marked_text
            .as_deref()
            .filter(|text| !text.is_empty())
            .map(|text| {
                let row = (cursor_row.max(0) as usize).min(screen_lines.saturating_sub(1));
                let col = cursor_info.point.column.0;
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

        let scrollbar =
            compute_scrollbar_geometry(bounds, history_size, screen_lines, display_offset).map(
                |geom| ScrollbarPaint {
                    track_bounds: geom.track_bounds,
                    thumb_bounds: geom.thumb_bounds,
                    track_color: scrollbar_active.then_some(colors.border.opacity(0.25)),
                    thumb_color: if scrollbar_active {
                        colors.muted_foreground.opacity(0.72)
                    } else {
                        colors.muted_foreground.opacity(0.35)
                    },
                },
            );

        TerminalPrepaint {
            bg_color: colors.background,
            bg_quads,
            text_chunks,
            cursor,
            marked,
            scrollbar,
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
            && matches!(cursor.shape, CursorShape::Block)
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

        if let Some(cursor) = &prepaint.cursor
            && (!cursor.focused || !matches!(cursor.shape, CursorShape::Block))
        {
            match cursor.shape {
                CursorShape::HollowBlock | CursorShape::Block => {
                    window.paint_quad(quad(
                        cursor.bounds,
                        Corners::default(),
                        prepaint.bg_color.opacity(0.0),
                        Edges::all(px(1.0)),
                        cursor.color,
                        gpui_kit::BorderStyle::default(),
                    ));
                }
                CursorShape::Underline | CursorShape::Beam => {
                    window.paint_quad(fill(cursor.bounds, cursor.color));
                }
                CursorShape::Hidden => {}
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

        if let Some(scrollbar) = &prepaint.scrollbar {
            if let Some(track_color) = scrollbar.track_color {
                window.paint_quad(fill(scrollbar.track_bounds, track_color));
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

pub(super) fn text_run_for_cell(family: &SharedString, len: usize, cell: RenderedCell) -> TextRun {
    TextRun {
        len,
        font: mono_font(family, cell.bold, cell.italic),
        color: cell.fg,
        background_color: None,
        underline: cell.underline.then_some(UnderlineStyle {
            thickness: px(1.0),
            color: Some(cell.fg),
            wavy: false,
        }),
        strikethrough: cell.strikeout.then_some(StrikethroughStyle {
            thickness: px(1.0),
            color: Some(cell.fg),
        }),
    }
}

pub(super) fn measure_cell_size(
    family: &SharedString,
    font_size: Pixels,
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
    let height = (font_size * LINE_HEIGHT_RATIO).ceil().max(px(12.0));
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
