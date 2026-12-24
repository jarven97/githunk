use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{Disableable as _, ElementExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, ElementId, Entity, Focusable as _, FontWeight, MouseButton,
    MouseMoveEvent, MouseUpEvent, Pixels, SharedString, Window, canvas, div, px, rems,
};

use githunk_util::clamp_char_boundary;

use crate::autocomplete::{
    CommentComposerAutocomplete, ComposerAutocompleteState, attach_autocomplete_actions,
    detect_active_trigger, filter_autocomplete_candidates, insert_trigger_char,
    render_autocomplete_popup,
};
use crate::markdown::{
    CommentMarkdownCallbacks, CommentMarkdownLabels, CommentMarkdownProps, format_suggestion_fence,
    render_comment_markdown,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkdownFormatAction {
    Heading,
    Bold,
    Italic,
    Quote,
    Code,
    Link,
    BulletList,
    OrderedList,
    TaskList,
    Suggestion,
}

#[derive(Clone)]
pub struct CommentComposerLabels {
    pub write: SharedString,
    pub preview: SharedString,
    pub submit: SharedString,
    pub cancel: SharedString,
    pub heading: SharedString,
    pub bold: SharedString,
    pub italic: SharedString,
    pub quote: SharedString,
    pub code: SharedString,
    pub link: SharedString,
    pub bullet_list: SharedString,
    pub ordered_list: SharedString,
    pub task_list: SharedString,
    pub suggestion: SharedString,
    pub mention: SharedString,
    pub reference: SharedString,
    pub markdown: CommentMarkdownLabels,
}

impl Default for CommentComposerLabels {
    fn default() -> Self {
        Self {
            write: crate::t!("comment.write").into_owned().into(),
            preview: crate::t!("comment.preview").into_owned().into(),
            submit: crate::t!("comment.submit").into_owned().into(),
            cancel: crate::t!("comment.cancel").into_owned().into(),
            heading: crate::t!("comment.toolbar.heading").into_owned().into(),
            bold: crate::t!("comment.toolbar.bold").into_owned().into(),
            italic: crate::t!("comment.toolbar.italic").into_owned().into(),
            quote: crate::t!("comment.toolbar.quote").into_owned().into(),
            code: crate::t!("comment.toolbar.code").into_owned().into(),
            link: crate::t!("comment.toolbar.link").into_owned().into(),
            bullet_list: crate::t!("comment.toolbar.bullet_list").into_owned().into(),
            ordered_list: crate::t!("comment.toolbar.ordered_list")
                .into_owned()
                .into(),
            task_list: crate::t!("comment.toolbar.task_list").into_owned().into(),
            suggestion: crate::t!("comment.toolbar.suggestion").into_owned().into(),
            mention: crate::t!("comment.toolbar.mention").into_owned().into(),
            reference: crate::t!("comment.toolbar.reference").into_owned().into(),
            markdown: CommentMarkdownLabels::default(),
        }
    }
}

pub type ComposerActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type ComposerPreviewTransform = Rc<dyn Fn(&str) -> String>;

#[derive(Clone, Default)]
pub struct CommentComposerCallbacks {
    pub on_submit: Option<ComposerActionCallback>,
    pub on_cancel: Option<ComposerActionCallback>,
    pub preview_transform: Option<ComposerPreviewTransform>,
}

pub const DEFAULT_COMPOSER_MIN_ROWS: usize = 3;
pub const DEFAULT_COMPOSER_MAX_ROWS: usize = 12;
pub const MAX_MANUAL_COMPOSER_ROWS: usize = 24;

#[derive(Default)]
struct ComposerResizeState {
    manual_rows: Option<usize>,
    drag: Option<ComposerResizeDrag>,
    measured_height_px: Rc<Cell<f32>>,
    wrap_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

#[derive(Clone, Copy)]
struct ComposerResizeDrag {
    start_y: f32,
    start_rows: usize,
    line_height: f32,
}

pub struct CommentComposerProps<'a> {
    pub id_prefix: &'a str,
    pub input: &'a Entity<TextareaState>,
    pub suggestion_source: Option<&'a str>,
    pub original_lines: &'a [String],
    pub mono_font: &'a SharedString,
    pub colors: ThemeColor,
    pub labels: &'a CommentComposerLabels,
    pub submit_disabled: bool,
    pub min_rows: usize,
    pub max_rows: usize,
    pub embedded: bool,
    pub input_debug_selector: Option<&'a str>,
    pub submit_debug_selector: Option<&'a str>,
    pub cancel_debug_selector: Option<&'a str>,
    pub autocomplete: Option<&'a CommentComposerAutocomplete>,
}

fn wrap_selection(
    value: &str,
    start: usize,
    end: usize,
    prefix: &str,
    suffix: &str,
    placeholder: &str,
) -> (String, Range<usize>) {
    let selected = &value[start..end];
    let inner = if selected.is_empty() {
        placeholder
    } else {
        selected
    };
    let mut out = String::with_capacity(value.len() + prefix.len() + suffix.len() + inner.len());
    out.push_str(&value[..start]);
    out.push_str(prefix);
    let sel_start = out.len();
    out.push_str(inner);
    let sel_end = out.len();
    out.push_str(suffix);
    out.push_str(&value[end..]);
    (out, sel_start..sel_end)
}

fn prefix_selected_lines(
    value: &str,
    start: usize,
    end: usize,
    mut make_prefix: impl FnMut(usize) -> String,
) -> (String, Range<usize>) {
    let line_start = value[..start].rfind('\n').map_or(0, |pos| pos + 1);
    let line_end = value[end..].find('\n').map_or(value.len(), |pos| end + pos);
    let slice = &value[line_start..line_end];
    let mut replacement = String::with_capacity(slice.len() + 16);
    for (idx, line) in slice.split('\n').enumerate() {
        if idx > 0 {
            replacement.push('\n');
        }
        replacement.push_str(&make_prefix(idx));
        replacement.push_str(line);
    }
    let mut out = String::with_capacity(value.len() + replacement.len());
    out.push_str(&value[..line_start]);
    out.push_str(&replacement);
    let new_end = line_start + replacement.len();
    out.push_str(&value[line_end..]);
    (out, line_start..new_end)
}

/// Applies a Markdown toolbar formatting action to `value` over byte `range`,
/// returning the updated text and new selection range.
pub fn apply_markdown_format(
    value: &str,
    range: Range<usize>,
    action: MarkdownFormatAction,
    suggestion_source: Option<&str>,
) -> (String, Range<usize>) {
    let start = clamp_char_boundary(value, range.start.min(range.end));
    let end = clamp_char_boundary(value, range.start.max(range.end));
    match action {
        MarkdownFormatAction::Heading => {
            prefix_selected_lines(value, start, end, |_| "### ".into())
        }
        MarkdownFormatAction::Bold => wrap_selection(value, start, end, "**", "**", "bold"),
        MarkdownFormatAction::Italic => wrap_selection(value, start, end, "_", "_", "italic"),
        MarkdownFormatAction::Quote => prefix_selected_lines(value, start, end, |_| "> ".into()),
        MarkdownFormatAction::Code => {
            if value[start..end].contains('\n') {
                wrap_selection(value, start, end, "```\n", "\n```", "code")
            } else {
                wrap_selection(value, start, end, "`", "`", "code")
            }
        }
        MarkdownFormatAction::Link => {
            let selected = &value[start..end];
            if selected.is_empty() {
                let mut out = String::with_capacity(value.len() + 12);
                out.push_str(&value[..start]);
                out.push_str("[text](url)");
                let url_start = start + "[text](".len();
                let url_end = url_start + "url".len();
                out.push_str(&value[end..]);
                (out, url_start..url_end)
            } else {
                let mut out = String::with_capacity(value.len() + 8);
                out.push_str(&value[..start]);
                out.push('[');
                out.push_str(selected);
                out.push_str("](url)");
                let url_start = start + 1 + selected.len() + 2;
                let url_end = url_start + 3;
                out.push_str(&value[end..]);
                (out, url_start..url_end)
            }
        }
        MarkdownFormatAction::BulletList => {
            prefix_selected_lines(value, start, end, |_| "- ".into())
        }
        MarkdownFormatAction::OrderedList => {
            prefix_selected_lines(value, start, end, |i| format!("{}. ", i + 1))
        }
        MarkdownFormatAction::TaskList => {
            prefix_selected_lines(value, start, end, |_| "- [ ] ".into())
        }
        MarkdownFormatAction::Suggestion => {
            let source = suggestion_source.unwrap_or(&value[start..end]);
            let block = format_suggestion_fence(source);
            let needs_leading_nl = start > 0 && !value[..start].ends_with('\n');
            let needs_trailing_nl = end < value.len() && !value[end..].starts_with('\n');
            let mut out = String::with_capacity(value.len() + block.len() + 4);
            out.push_str(&value[..start]);
            if needs_leading_nl {
                out.push('\n');
            }
            let block_start = out.len();
            out.push_str(&block);
            let block_end = out.len();
            if needs_trailing_nl {
                out.push('\n');
            }
            out.push_str(&value[end..]);
            (out, block_start..block_end)
        }
    }
}

fn apply_action_to_textarea(
    input: &Entity<TextareaState>,
    action: MarkdownFormatAction,
    suggestion_source: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let (new_text, new_range) = {
        let state = input.read(cx);
        let value = state.value();
        let range = state.selected_range();
        apply_markdown_format(value.as_ref(), range, action, suggestion_source.as_deref())
    };
    input.update(cx, |state, cx| {
        state.set_value(new_text, window, cx);
        state.set_selected_range(new_range, cx);
        state.focus(window, cx);
    });
}

pub fn render_comment_composer(
    props: CommentComposerProps<'_>,
    callbacks: &CommentComposerCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let preview_state = window.use_keyed_state(
        ElementId::Name(format!("{}:preview-mode", props.id_prefix).into()),
        cx,
        |_, _| false,
    );
    let resize_state = window.use_keyed_state(
        ElementId::Name(format!("{}:resize-state", props.id_prefix).into()),
        cx,
        |_, _| ComposerResizeState::default(),
    );
    let ac_state = window.use_keyed_state(
        ElementId::Name(format!("{}:autocomplete", props.id_prefix).into()),
        cx,
        |_, _| ComposerAutocompleteState::default(),
    );
    let is_preview = *preview_state.read(cx);
    let is_dragging = resize_state.read(cx).drag.is_some();
    let measured_height_px = Rc::clone(&resize_state.read(cx).measured_height_px);
    let wrap_bounds_cell = Rc::clone(&resize_state.read(cx).wrap_bounds);
    let min_rows = props.min_rows.max(1);
    let max_rows = props.max_rows.max(min_rows);
    let max_manual_rows = MAX_MANUAL_COMPOSER_ROWS.max(max_rows);
    let colors = props.colors;

    let active_ac = if !is_preview
        && let Some(ac) = props.autocomplete
        && props.input.read(cx).focus_handle(cx).is_focused(window)
    {
        let input_ref = props.input.read(cx);
        let sel = input_ref.selected_range();
        if sel.start == sel.end {
            let value = input_ref.value();
            let trigger = detect_active_trigger(value.as_ref(), sel.end, ac.enable_bang_reference);
            trigger.and_then(|trig| {
                let query_key = (trig.replace_range.start, trig.query.clone());
                let st = ac_state.read(cx);
                if st.dismissed_key.as_ref() == Some(&query_key) {
                    return None;
                }
                let candidates = filter_autocomplete_candidates(ac, &trig);
                if candidates.is_empty() {
                    return None;
                }
                let selected_ix = if st.last_query_key.as_ref() == Some(&query_key) {
                    st.selected_ix.min(candidates.len() - 1)
                } else {
                    0
                };
                Some((trig, query_key, candidates, selected_ix))
            })
        } else {
            None
        }
    } else {
        None
    };

    let autocomplete_popup = active_ac
        .as_ref()
        .map(|(trig, _key, candidates, selected_ix)| {
            render_autocomplete_popup(
                props.id_prefix,
                trig.kind,
                trig.replace_range.clone(),
                candidates,
                *selected_ix,
                props.input,
                &ac_state,
                wrap_bounds_cell.get(),
                colors,
                window,
                cx,
            )
        });

    let set_write = preview_state.clone();
    let set_preview = preview_state.clone();

    let tab_bar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2()
        .pt_1p5()
        .bg(colors.muted.opacity(0.45))
        .border_b_1()
        .border_color(colors.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(render_mode_tab(
                    format!("{}:tab-write", props.id_prefix),
                    props.labels.write.clone(),
                    !is_preview,
                    colors,
                    move |_, _, cx| {
                        set_write.update(cx, |v, cx| {
                            *v = false;
                            cx.notify();
                        });
                    },
                ))
                .child(render_mode_tab(
                    format!("{}:tab-preview", props.id_prefix),
                    props.labels.preview.clone(),
                    is_preview,
                    colors,
                    move |_, _, cx| {
                        set_preview.update(cx, |v, cx| {
                            *v = true;
                            cx.notify();
                        });
                    },
                )),
        )
        .when(!is_preview, |d| {
            d.child(render_format_toolbar(
                props.id_prefix,
                props.input,
                props.suggestion_source,
                props.autocomplete,
                props.labels,
                colors,
            ))
        });

    let input_for_keys = props.input.clone();
    let on_submit_key = callbacks.on_submit.clone();
    let on_cancel_key = callbacks.on_cancel.clone();
    let ac_key_ctx = active_ac
        .as_ref()
        .map(|(trig, query_key, candidates, selected_ix)| {
            (
                trig.replace_range.clone(),
                query_key.clone(),
                candidates[*selected_ix].insert_text.clone(),
                *selected_ix,
                candidates.len(),
            )
        });

    let body = if is_preview {
        let raw_value = props.input.read(cx).value().to_string();
        let value = match callbacks.preview_transform.as_ref() {
            Some(transform) => transform(&raw_value),
            None => raw_value,
        };
        div()
            .id(ElementId::Name(
                format!("{}:preview-scroll", props.id_prefix).into(),
            ))
            .w_full()
            .min_h(rems(4.5))
            .max_h(rems(20.0))
            .overflow_y_scroll()
            .p_2p5()
            .bg(colors.background)
            .child(render_comment_markdown(
                CommentMarkdownProps {
                    id_prefix: &format!("{}:preview", props.id_prefix),
                    body: &value,
                    original_lines: props.original_lines,
                    mono_font: props.mono_font,
                    colors,
                    labels: &props.labels.markdown,
                    apply_disabled: true,
                },
                &CommentMarkdownCallbacks::default(),
                window,
                cx,
            ))
            .into_any_element()
    } else {
        let measured_for_prepaint = Rc::clone(&measured_height_px);
        let wrap_bounds_for_prepaint = Rc::clone(&wrap_bounds_cell);
        let mut wrap = div()
            .w_full()
            .when(!props.embedded, |d| d.p_1p5())
            .bg(colors.background)
            .on_prepaint(move |bounds, _, _| {
                measured_for_prepaint.set(f32::from(bounds.size.height));
                wrap_bounds_for_prepaint.set(Some(bounds));
            });
        if let Some(sel) = props.input_debug_selector {
            let sel = sel.to_owned();
            wrap = wrap.debug_selector(move || sel.clone());
        }
        let textarea = if props.embedded {
            Textarea::new(props.input)
                .w_full()
                .appearance(true)
                .bordered(false)
        } else {
            Textarea::new(props.input).w_full().appearance(true)
        };
        wrap.child(textarea).into_any_element()
    };

    let resize_handle = (!is_preview).then(|| {
        let resize_group: SharedString = format!("{}:resize-grip", props.id_prefix).into();
        let resize_state_down = resize_state.clone();
        let input_down = props.input.clone();
        let measured_down = Rc::clone(&measured_height_px);
        div()
            .id(ElementId::Name(
                format!("{}:resize", props.id_prefix).into(),
            ))
            .group(resize_group.clone())
            .w_full()
            .h(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_row_resize()
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                cx.stop_propagation();
                if event.click_count >= 2 {
                    resize_state_down.update(cx, |st, cx| {
                        st.manual_rows = None;
                        st.drag = None;
                        cx.notify();
                    });
                    input_down.update(cx, |s, cx| s.set_auto_grow(min_rows, max_rows, cx));
                    return;
                }
                let line_height = f32::from(window.line_height()).max(16.0);
                let start_y = f32::from(event.position.y);
                resize_state_down.update(cx, |st, cx| {
                    let start_rows = st.manual_rows.unwrap_or_else(|| {
                        ((measured_down.get() - 16.0).max(line_height) / line_height)
                            .round()
                            .clamp(min_rows as f32, max_manual_rows as f32)
                            as usize
                    });
                    st.drag = Some(ComposerResizeDrag {
                        start_y,
                        start_rows,
                        line_height,
                    });
                    cx.notify();
                });
            })
            .child(
                div()
                    .w_8()
                    .h(px(2.0))
                    .rounded_full()
                    .bg(if is_dragging {
                        colors.primary
                    } else {
                        colors.border
                    })
                    .group_hover(resize_group, |s| s.bg(colors.muted_foreground)),
            )
    });

    let drag_listener = is_dragging.then(|| {
        let resize_state_move = resize_state.clone();
        let resize_state_up = resize_state.clone();
        let input_move = props.input.clone();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let resize_state_move = resize_state_move.clone();
                let input_move = input_move.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        resize_state_move.update(cx, |st, cx| {
                            if st.drag.take().is_some() {
                                cx.notify();
                            }
                        });
                        return;
                    }
                    let Some(drag) = resize_state_move.read(cx).drag else {
                        return;
                    };
                    let delta_rows = ((f32::from(event.position.y) - drag.start_y)
                        / drag.line_height)
                        .round() as isize;
                    let next_rows = (drag.start_rows as isize + delta_rows)
                        .clamp(min_rows as isize, max_manual_rows as isize)
                        as usize;
                    if resize_state_move.read(cx).manual_rows != Some(next_rows) {
                        resize_state_move.update(cx, |st, cx| {
                            st.manual_rows = Some(next_rows);
                            cx.notify();
                        });
                        input_move.update(cx, |s, cx| s.set_auto_grow(next_rows, next_rows, cx));
                    }
                });
                let resize_state_up = resize_state_up.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, _, _, cx| {
                    if event.button == MouseButton::Left {
                        resize_state_up.update(cx, |st, cx| {
                            if st.drag.take().is_some() {
                                cx.notify();
                            }
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0()
    });

    let has_actions = callbacks.on_cancel.is_some() || callbacks.on_submit.is_some();
    let actions = has_actions.then(|| {
        let mut actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap_1p5()
            .px_2()
            .py_1p5()
            .border_t_1()
            .border_color(colors.border)
            .bg(colors.muted.opacity(0.25));

        if let Some(cancel_cb) = callbacks.on_cancel.clone() {
            let mut btn = Button::new(ElementId::Name(
                format!("{}:cancel", props.id_prefix).into(),
            ))
            .ghost()
            .label(props.labels.cancel.clone())
            .on_click(move |_, window, cx| cancel_cb(window, cx));
            if let Some(sel) = props.cancel_debug_selector {
                let sel = sel.to_owned();
                btn = btn.debug_selector(move || sel.clone());
            }
            actions = actions.child(btn);
        }
        if let Some(submit_cb) = callbacks.on_submit.clone() {
            let mut btn = Button::new(ElementId::Name(
                format!("{}:submit", props.id_prefix).into(),
            ))
            .primary()
            .disabled(props.submit_disabled)
            .label(props.labels.submit.clone())
            .on_click(move |_, window, cx| submit_cb(window, cx));
            if let Some(sel) = props.submit_debug_selector {
                let sel = sel.to_owned();
                btn = btn.debug_selector(move || sel.clone());
            }
            actions = actions.child(btn);
        }
        actions
    });

    let submit_disabled = props.submit_disabled;
    let ac_open = ac_key_ctx.is_some();
    let container = div()
        .id(ElementId::Name(
            format!("{}:composer", props.id_prefix).into(),
        ))
        .w_full()
        .when(!props.embedded, |d| {
            d.rounded_sm().border_1().border_color(colors.border)
        })
        .overflow_hidden()
        .flex()
        .flex_col();

    attach_autocomplete_actions(container, ac_key_ctx, &ac_state, props.input)
        .capture_key_down(move |ev, window, cx| {
            let key = ev.keystroke.key.as_str();
            let mods = ev.keystroke.modifiers;
            let primary = mods.platform || mods.control;
            if primary && (key.eq_ignore_ascii_case("enter") || key.eq_ignore_ascii_case("return"))
            {
                if !submit_disabled && let Some(cb) = on_submit_key.as_ref() {
                    cx.stop_propagation();
                    cb(window, cx);
                }
            } else if key == "escape" && !ac_open {
                if let Some(cb) = on_cancel_key.as_ref() {
                    cx.stop_propagation();
                    cb(window, cx);
                }
            } else if primary && key.eq_ignore_ascii_case("b") {
                cx.stop_propagation();
                apply_action_to_textarea(
                    &input_for_keys,
                    MarkdownFormatAction::Bold,
                    None,
                    window,
                    cx,
                );
            } else if primary && key.eq_ignore_ascii_case("i") {
                cx.stop_propagation();
                apply_action_to_textarea(
                    &input_for_keys,
                    MarkdownFormatAction::Italic,
                    None,
                    window,
                    cx,
                );
            } else if primary && key.eq_ignore_ascii_case("k") {
                cx.stop_propagation();
                apply_action_to_textarea(
                    &input_for_keys,
                    MarkdownFormatAction::Link,
                    None,
                    window,
                    cx,
                );
            }
        })
        .child(tab_bar)
        .child(body)
        .children(resize_handle)
        .children(actions)
        .children(drag_listener)
        .children(autocomplete_popup)
        .into_any_element()
}

fn render_mode_tab(
    id: String,
    label: SharedString,
    active: bool,
    colors: ThemeColor,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(ElementId::Name(id.into()))
        .px_3()
        .py_1p5()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            colors.foreground
        } else {
            colors.muted_foreground
        })
        .border_b_2()
        .border_color(if active {
            colors.primary
        } else {
            colors.background.opacity(0.0)
        })
        .hover(|s| s.text_color(colors.foreground))
        .on_click(on_click)
        .child(label)
        .into_any_element()
}

fn render_format_toolbar(
    id_prefix: &str,
    input: &Entity<TextareaState>,
    suggestion_source: Option<&str>,
    autocomplete: Option<&CommentComposerAutocomplete>,
    labels: &CommentComposerLabels,
    colors: ThemeColor,
) -> AnyElement {
    let items: [(AssetIconName, &SharedString, MarkdownFormatAction, &str); 9] = [
        (
            AssetIconName::Heading,
            &labels.heading,
            MarkdownFormatAction::Heading,
            "h",
        ),
        (
            AssetIconName::Bold,
            &labels.bold,
            MarkdownFormatAction::Bold,
            "b",
        ),
        (
            AssetIconName::Italic,
            &labels.italic,
            MarkdownFormatAction::Italic,
            "i",
        ),
        (
            AssetIconName::TextQuote,
            &labels.quote,
            MarkdownFormatAction::Quote,
            "q",
        ),
        (
            AssetIconName::Code,
            &labels.code,
            MarkdownFormatAction::Code,
            "c",
        ),
        (
            AssetIconName::Link,
            &labels.link,
            MarkdownFormatAction::Link,
            "k",
        ),
        (
            AssetIconName::List,
            &labels.bullet_list,
            MarkdownFormatAction::BulletList,
            "ul",
        ),
        (
            AssetIconName::ListOrdered,
            &labels.ordered_list,
            MarkdownFormatAction::OrderedList,
            "ol",
        ),
        (
            AssetIconName::ListTodo,
            &labels.task_list,
            MarkdownFormatAction::TaskList,
            "tl",
        ),
    ];

    let mut bar = div().flex().flex_wrap().items_center().gap_0p5().pb_1();
    for (icon, tooltip, action, suffix) in items {
        let input_clone = input.clone();
        bar = bar.child(
            Button::new(ElementId::Name(format!("{id_prefix}:fmt:{suffix}").into()))
                .ghost()
                .tooltip(tooltip.clone())
                .icon(Icon::new(icon).text_color(colors.muted_foreground))
                .on_click(move |_, window, cx| {
                    apply_action_to_textarea(&input_clone, action, None, window, cx);
                }),
        );
    }
    if let Some(ac) = autocomplete {
        if !ac.mentions.is_empty() {
            let input_clone = input.clone();
            bar = bar.child(
                Button::new(ElementId::Name(format!("{id_prefix}:fmt:mention").into()))
                    .ghost()
                    .tooltip(labels.mention.clone())
                    .icon(Icon::new(AssetIconName::AtSign).text_color(colors.muted_foreground))
                    .on_click(move |_, window, cx| {
                        insert_trigger_char(&input_clone, '@', window, cx);
                    }),
            );
        }
        if !ac.references.is_empty() {
            let input_clone = input.clone();
            bar = bar.child(
                Button::new(ElementId::Name(format!("{id_prefix}:fmt:ref").into()))
                    .ghost()
                    .tooltip(labels.reference.clone())
                    .icon(Icon::new(AssetIconName::Hash).text_color(colors.muted_foreground))
                    .on_click(move |_, window, cx| {
                        insert_trigger_char(&input_clone, '#', window, cx);
                    }),
            );
        }
    }
    if let Some(src) = suggestion_source {
        let input_clone = input.clone();
        let src_owned = src.to_owned();
        bar = bar.child(
            Button::new(ElementId::Name(format!("{id_prefix}:fmt:sug").into()))
                .ghost()
                .tooltip(labels.suggestion.clone())
                .icon(Icon::new(AssetIconName::FileDiff).text_color(colors.primary))
                .on_click(move |_, window, cx| {
                    apply_action_to_textarea(
                        &input_clone,
                        MarkdownFormatAction::Suggestion,
                        Some(src_owned.clone()),
                        window,
                        cx,
                    );
                }),
        );
    }
    bar.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_markdown_format_wraps_and_prefixes() {
        let (out, sel) =
            apply_markdown_format("hello world", 6..11, MarkdownFormatAction::Bold, None);
        assert_eq!(out, "hello **world**");
        assert_eq!(&out[sel], "world");

        let (out, sel) = apply_markdown_format("abc", 0..3, MarkdownFormatAction::Italic, None);
        assert_eq!(out, "_abc_");
        assert_eq!(&out[sel], "abc");

        let (out, sel) = apply_markdown_format("click", 0..5, MarkdownFormatAction::Link, None);
        assert_eq!(out, "[click](url)");
        assert_eq!(&out[sel], "url");

        let (out, _) =
            apply_markdown_format("one\ntwo", 0..7, MarkdownFormatAction::OrderedList, None);
        assert_eq!(out, "1. one\n2. two");

        let (out, _) = apply_markdown_format("a\nb", 0..3, MarkdownFormatAction::TaskList, None);
        assert_eq!(out, "- [ ] a\n- [ ] b");

        let (out, _) = apply_markdown_format(
            "line",
            4..4,
            MarkdownFormatAction::Suggestion,
            Some("x = 1"),
        );
        assert_eq!(out, "line\n```suggestion\nx = 1\n```");
    }
}
