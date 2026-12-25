use std::cell::Cell;
use std::rc::Rc;

use crate::document::{DiffTextAnchor, word_range};
use crate::indent_guides::RowGuides;
use crate::types::{DiffLinePosition, DiffTextPosition};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ElementId, Font, Hsla, MouseButton, Pixels, ShapedLine, SharedString,
    StyledText, TextRun, Window, canvas, div, px,
};

use super::row_chrome::NativeDiffRowContext;

fn shape_code_line(
    text: &SharedString,
    font_family: &SharedString,
    font_size: Pixels,
    color: Hsla,
    window: &Window,
) -> ShapedLine {
    window.text_system().shape_line(
        text.clone(),
        font_size,
        &[TextRun {
            len: text.len(),
            font: Font {
                family: font_family.clone(),
                ..Default::default()
            },
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        }],
        None,
    )
}

fn with_shaped_line<R>(
    cache: &Rc<std::cell::RefCell<Option<ShapedLine>>>,
    text: &SharedString,
    font_family: &SharedString,
    font_size: Pixels,
    color: Hsla,
    window: &Window,
    f: impl FnOnce(&ShapedLine) -> R,
) -> R {
    let mut slot = cache.borrow_mut();
    let shaped =
        slot.get_or_insert_with(|| shape_code_line(text, font_family, font_size, color, window));
    f(shaped)
}

fn compute_hover_byte_offset_cached(
    cache: &Rc<std::cell::RefCell<Option<ShapedLine>>>,
    text: &SharedString,
    local_x: Pixels,
    font_family: &SharedString,
    font_size: Pixels,
    color: Hsla,
    window: &Window,
) -> Option<usize> {
    if text.is_empty() || local_x < px(0.0) {
        return None;
    }
    with_shaped_line(
        cache,
        text,
        font_family,
        font_size,
        color,
        window,
        |shaped| {
            if local_x > shaped.width {
                return None;
            }
            Some(
                shaped
                    .index_for_x(local_x)
                    .unwrap_or_else(|| shaped.closest_index_for_x(local_x)),
            )
        },
    )
}

fn compute_caret_x(
    text: &str,
    mut byte_offset: usize,
    font_family: &SharedString,
    font_size: Pixels,
    color: Hsla,
    window: &Window,
) -> Pixels {
    if text.is_empty() || byte_offset == 0 {
        return px(0.0);
    }
    byte_offset = byte_offset.min(text.len());
    while byte_offset > 0 && !text.is_char_boundary(byte_offset) {
        byte_offset -= 1;
    }
    if byte_offset == 0 {
        return px(0.0);
    }
    let shared = SharedString::from(text.to_owned());
    shape_code_line(&shared, font_family, font_size, color, window).x_for_index(byte_offset)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_code_viewport(
    text: &str,
    styled: StyledText,
    pos: DiffLinePosition,
    scroll_x: Pixels,
    has_selection_on_line: bool,
    is_cursor: bool,
    guides: RowGuides,
    tab_size: usize,
    ctx: &NativeDiffRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let cell_origin_x = Rc::new(Cell::new(px(0.0)));
    let origin_for_canvas = Rc::clone(&cell_origin_x);
    let origin_for_down = Rc::clone(&cell_origin_x);
    let origin_for_move = Rc::clone(&cell_origin_x);
    let shared_text = SharedString::from(text.to_owned());
    let shaped_cache: Rc<std::cell::RefCell<Option<ShapedLine>>> =
        Rc::new(std::cell::RefCell::new(None));
    let shaped_for_down = Rc::clone(&shaped_cache);
    let shaped_for_move = Rc::clone(&shaped_cache);
    let text_for_down = shared_text.clone();
    let text_for_move = shared_text;
    let font_down = ctx.font_family.clone();
    let font_move = ctx.font_family.clone();
    let font_size = ctx.font_size;
    let fg = ctx.colors.foreground;
    let state_down = ctx.state.clone();
    let state_move = ctx.state.clone();
    let pos_down = pos.clone();
    let pos_move = pos.clone();
    let on_line_click = ctx.on_line_click.clone();
    let on_text_hover = ctx.on_text_hover.clone();
    let on_text_hover_move = ctx.on_text_hover.clone();
    let on_line_hover = ctx.on_line_hover.clone();

    let caret_el = if ctx.caret_visible
        && !has_selection_on_line
        && let Some(caret) = ctx.text_caret.as_ref()
        && caret.path == pos.path()
        && caret.side == pos.side()
        && caret.line == pos.line()
    {
        let caret_x = compute_caret_x(
            text,
            caret.byte_offset,
            &ctx.font_family,
            font_size,
            fg,
            window,
        ) - scroll_x;
        (caret_x >= px(-1.0)).then(|| {
            div()
                .id(ElementId::Name(
                    format!(
                        "nd-caret:{}:{}:{}",
                        pos.path(),
                        pos.side().as_str(),
                        pos.line()
                    )
                    .into(),
                ))
                .debug_selector(|| "diff-text-caret".into())
                .absolute()
                .left(caret_x.max(px(0.0)))
                .top(px(1.0))
                .bottom(px(1.0))
                .w(px(1.0))
                .bg(ctx.colors.foreground)
        })
    } else {
        None
    };

    let indent_step = ctx.space_width * tab_size as f32;
    let guide_els: Vec<AnyElement> = if indent_step > px(0.0) {
        (0..guides.count)
            .filter_map(|level| {
                let x = indent_step * level as f32 - scroll_x;
                if x < px(-1.0) {
                    return None;
                }
                let is_active = guides.active == Some(level);
                let color = if is_active {
                    ctx.colors.muted_foreground.opacity(0.6)
                } else {
                    ctx.colors.border.opacity(0.85)
                };
                let selector = if is_active {
                    "diff-indent-guide-active"
                } else {
                    "diff-indent-guide"
                };
                Some(
                    div()
                        .debug_selector(move || selector.into())
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(x)
                        .w(px(1.0))
                        .bg(color)
                        .into_any_element(),
                )
            })
            .collect()
    } else {
        Vec::new()
    };

    div()
        .id("source")
        .test_support()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .flex()
        .items_center()
        .cursor_text()
        .children(guide_els)
        .child(
            canvas(
                move |bounds, _, _| {
                    origin_for_canvas.set(bounds.left());
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            let local_x = (event.position.x - origin_for_down.get() + scroll_x).max(px(0.0));
            let byte_ix = if text_for_down.is_empty() || local_x <= px(0.0) {
                0
            } else {
                with_shaped_line(
                    &shaped_for_down,
                    &text_for_down,
                    &font_down,
                    font_size,
                    fg,
                    window,
                    |shaped| shaped.closest_index_for_x(local_x),
                )
            };
            let anchor = DiffTextAnchor {
                path: pos_down.path().to_owned(),
                side: pos_down.side(),
                line: pos_down.line(),
                byte_offset: byte_ix,
            };
            let fh = state_down.read(cx).focus_handle().clone();
            fh.focus(window, cx);
            if event.click_count >= 3 {
                state_down.update(cx, |s, cx| {
                    s.begin_line_text_drag(
                        pos_down.path().to_owned(),
                        pos_down.side(),
                        pos_down.line(),
                        text_for_down.len(),
                        cx,
                    );
                    s.set_cursor(Some(pos_down.clone()), cx);
                });
                cx.stop_propagation();
                return;
            }
            if event.click_count == 2 {
                let range = word_range(&text_for_down, byte_ix).unwrap_or(0..text_for_down.len());
                state_down.update(cx, |s, cx| {
                    s.begin_word_drag(
                        pos_down.path().to_owned(),
                        pos_down.side(),
                        pos_down.line(),
                        range,
                        cx,
                    );
                    s.set_cursor(Some(pos_down.clone()), cx);
                });
                cx.stop_propagation();
                return;
            }
            if event.modifiers.shift {
                state_down.update(cx, |s, cx| {
                    s.begin_text_drag(anchor, true, cx);
                    s.set_cursor(Some(pos_down.clone()), cx);
                });
                cx.stop_propagation();
                return;
            }
            state_down.update(cx, |s, cx| {
                s.begin_text_drag(anchor, false, cx);
                s.set_cursor(Some(pos_down.clone()), cx);
            });
            if let Some(cb) = on_text_hover.as_ref() {
                cb(
                    Some(&DiffTextPosition::new(pos_down.clone(), byte_ix)),
                    window,
                    cx,
                );
            }
            if let Some(cb) = on_line_click.as_ref() {
                cb(&pos_down, window, cx);
            }
        })
        .on_mouse_move(move |event, window, cx| {
            let local_x = event.position.x - origin_for_move.get() + scroll_x;
            if event.pressed_button == Some(MouseButton::Left) {
                let clamped_x = local_x.max(px(0.0));
                let byte_ix = if text_for_move.is_empty() || clamped_x <= px(0.0) {
                    0
                } else {
                    with_shaped_line(
                        &shaped_for_move,
                        &text_for_move,
                        &font_move,
                        font_size,
                        fg,
                        window,
                        |shaped| shaped.closest_index_for_x(clamped_x),
                    )
                };
                state_move.update(cx, |s, cx| {
                    if !s.is_line_number_dragging()
                        && !s.is_gutter_dragging()
                        && !s.is_h_scrollbar_dragging()
                    {
                        s.update_text_drag(
                            DiffTextAnchor {
                                path: pos_move.path().to_owned(),
                                side: pos_move.side(),
                                line: pos_move.line(),
                                byte_offset: byte_ix,
                            },
                            &text_for_move,
                            cx,
                        );
                    }
                });
                return;
            }
            if let Some(cb) = on_line_hover.as_ref() {
                cb(Some(&pos_move), window, cx);
            }
            let hover_offset = compute_hover_byte_offset_cached(
                &shaped_for_move,
                &text_for_move,
                local_x,
                &font_move,
                font_size,
                fg,
                window,
            );
            if let Some(off) = hover_offset {
                let text_pos = DiffTextPosition::new(pos_move.clone(), off);
                if let Some(cb) = on_text_hover_move.as_ref() {
                    cb(Some(&text_pos), window, cx);
                }
            } else if let Some(cb) = on_text_hover_move.as_ref() {
                cb(None, window, cx);
            }
        })
        .child({
            let trailing_el = if is_cursor && let Some(renderer) = ctx.render_line_trailing.as_ref()
            {
                renderer(&pos, ctx.row_height, window, cx)
            } else {
                None
            };
            div()
                .ml(-scroll_x)
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_size(ctx.font_size)
                        .font_family(ctx.font_family.clone())
                        .text_color(ctx.colors.foreground)
                        .child(styled),
                )
                .when_some(trailing_el, |row, el| {
                    row.child(div().pl_8().flex_shrink_0().child(el))
                })
        })
        .children(caret_el)
        .into_any_element()
}
