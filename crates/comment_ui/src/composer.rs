use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, FontWeight, SharedString, Window, div, px};

use githunk_util::clamp_char_boundary;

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
            markdown: CommentMarkdownLabels::default(),
        }
    }
}

pub type ComposerActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Default)]
pub struct CommentComposerCallbacks {
    pub on_submit: Option<ComposerActionCallback>,
    pub on_cancel: Option<ComposerActionCallback>,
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
    pub min_height_px: f32,
    pub input_debug_selector: Option<&'a str>,
    pub submit_debug_selector: Option<&'a str>,
    pub cancel_debug_selector: Option<&'a str>,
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
    let is_preview = *preview_state.read(cx);
    let colors = props.colors;

    let set_write = preview_state.clone();
    let set_preview = preview_state.clone();

    let tab_bar = div()
        .flex()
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
                props.labels,
                colors,
            ))
        });

    let input_for_keys = props.input.clone();
    let on_submit_key = callbacks.on_submit.clone();
    let on_cancel_key = callbacks.on_cancel.clone();

    let body = if is_preview {
        let value = props.input.read(cx).value().to_string();
        div()
            .w_full()
            .min_h(px(props.min_height_px))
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
        let mut wrap = div()
            .w_full()
            .min_h(px(props.min_height_px))
            .p_1p5()
            .bg(colors.background);
        if let Some(sel) = props.input_debug_selector {
            let sel = sel.to_owned();
            wrap = wrap.debug_selector(move || sel.clone());
        }
        wrap.child(
            Textarea::new(props.input)
                .h(px(props.min_height_px))
                .w_full()
                .appearance(true),
        )
        .into_any_element()
    };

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
        .xsmall()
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
        .xsmall()
        .disabled(props.submit_disabled)
        .label(props.labels.submit.clone())
        .on_click(move |_, window, cx| submit_cb(window, cx));
        if let Some(sel) = props.submit_debug_selector {
            let sel = sel.to_owned();
            btn = btn.debug_selector(move || sel.clone());
        }
        actions = actions.child(btn);
    }

    let submit_disabled = props.submit_disabled;
    div()
        .id(ElementId::Name(
            format!("{}:composer", props.id_prefix).into(),
        ))
        .w_full()
        .rounded_sm()
        .border_1()
        .border_color(colors.border)
        .overflow_hidden()
        .flex()
        .flex_col()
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
            } else if key == "escape" {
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
        .child(actions)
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
        .px_2p5()
        .py_1()
        .text_xs()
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
        .cursor_pointer()
        .hover(|s| s.text_color(colors.foreground))
        .on_click(on_click)
        .child(label)
        .into_any_element()
}

fn render_format_toolbar(
    id_prefix: &str,
    input: &Entity<TextareaState>,
    suggestion_source: Option<&str>,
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

    let mut bar = div().flex().items_center().gap_0p5().pb_1();
    for (icon, tooltip, action, suffix) in items {
        let input_clone = input.clone();
        bar = bar.child(
            Button::new(ElementId::Name(format!("{id_prefix}:fmt:{suffix}").into()))
                .ghost()
                .xsmall()
                .tooltip(tooltip.clone())
                .icon(
                    Icon::new(icon)
                        .size_3p5()
                        .text_color(colors.muted_foreground),
                )
                .on_click(move |_, window, cx| {
                    apply_action_to_textarea(&input_clone, action, None, window, cx);
                }),
        );
    }
    if let Some(src) = suggestion_source {
        let input_clone = input.clone();
        let src_owned = src.to_owned();
        bar = bar.child(
            Button::new(ElementId::Name(format!("{id_prefix}:fmt:sug").into()))
                .ghost()
                .xsmall()
                .tooltip(labels.suggestion.clone())
                .icon(
                    Icon::new(AssetIconName::FileDiff)
                        .size_3p5()
                        .text_color(colors.primary),
                )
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
