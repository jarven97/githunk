mod parser;

pub use parser::{CommentAlertKind, CommentBlock, format_suggestion_fence, parse_comment_markdown};

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClipboardItem, ElementId, FontWeight, HighlightStyle, SharedString,
    StyledText, Window, div, px,
};
use similar::{ChangeTag, TextDiff};

#[derive(Clone)]
pub struct CommentMarkdownLabels {
    pub suggested_change: SharedString,
    pub copy_suggestion: SharedString,
    pub copied_suggestion: SharedString,
    pub apply_suggestion: SharedString,
    pub empty_preview: SharedString,
    pub alert_note: SharedString,
    pub alert_tip: SharedString,
    pub alert_important: SharedString,
    pub alert_warning: SharedString,
    pub alert_caution: SharedString,
}

impl Default for CommentMarkdownLabels {
    fn default() -> Self {
        Self {
            suggested_change: crate::t!("comment.suggested_change").into_owned().into(),
            copy_suggestion: crate::t!("comment.copy_suggestion").into_owned().into(),
            copied_suggestion: crate::t!("comment.copied_suggestion").into_owned().into(),
            apply_suggestion: crate::t!("comment.apply_suggestion").into_owned().into(),
            empty_preview: crate::t!("comment.empty_preview").into_owned().into(),
            alert_note: crate::t!("comment.alert.note").into_owned().into(),
            alert_tip: crate::t!("comment.alert.tip").into_owned().into(),
            alert_important: crate::t!("comment.alert.important").into_owned().into(),
            alert_warning: crate::t!("comment.alert.warning").into_owned().into(),
            alert_caution: crate::t!("comment.alert.caution").into_owned().into(),
        }
    }
}

pub type SuggestionActionCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;

#[derive(Clone, Default)]
pub struct CommentMarkdownCallbacks {
    pub on_copy_suggestion: Option<SuggestionActionCallback>,
    pub on_apply_suggestion: Option<SuggestionActionCallback>,
}

pub struct CommentMarkdownProps<'a> {
    pub id_prefix: &'a str,
    pub body: &'a str,
    pub original_lines: &'a [String],
    pub mono_font: &'a SharedString,
    pub colors: ThemeColor,
    pub labels: &'a CommentMarkdownLabels,
    pub apply_disabled: bool,
}

pub fn render_comment_markdown(
    props: CommentMarkdownProps<'_>,
    callbacks: &CommentMarkdownCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_comment_markdown_depth(props, callbacks, 0, window, cx)
}

fn render_comment_markdown_depth(
    props: CommentMarkdownProps<'_>,
    callbacks: &CommentMarkdownCallbacks,
    depth: usize,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if depth > 4 {
        return div()
            .text_color(props.colors.foreground)
            .whitespace_normal()
            .child(props.body.to_owned())
            .into_any_element();
    }
    let blocks = parse_comment_markdown(props.body);
    if blocks.is_empty() {
        return div()
            .italic()
            .text_color(props.colors.muted_foreground)
            .child(props.labels.empty_preview.clone())
            .into_any_element();
    }

    let mut children = Vec::with_capacity(blocks.len());
    for (ix, block) in blocks.into_iter().enumerate() {
        let el = match block {
            CommentBlock::Markdown(text) => div()
                .w_full()
                .min_w_0()
                .child(
                    TextView::markdown(
                        ElementId::Name(format!("{}:md:{ix}", props.id_prefix).into()),
                        SharedString::from(text),
                    )
                    .selectable(true),
                )
                .into_any_element(),
            CommentBlock::Suggestion { content, index } => render_suggestion_card(
                &format!("{}:sug:{index}", props.id_prefix),
                props.original_lines,
                &content,
                props.mono_font,
                props.colors,
                props.labels,
                props.apply_disabled,
                callbacks,
                window,
                cx,
            ),
            CommentBlock::Alert { kind, body } => {
                let accent = kind.color(&props.colors);
                let inner = render_comment_markdown_depth(
                    CommentMarkdownProps {
                        id_prefix: &format!("{}:alert:{ix}", props.id_prefix),
                        body: &body,
                        original_lines: props.original_lines,
                        mono_font: props.mono_font,
                        colors: props.colors,
                        labels: props.labels,
                        apply_disabled: props.apply_disabled,
                    },
                    callbacks,
                    depth + 1,
                    window,
                    cx,
                );
                div()
                    .w_full()
                    .flex()
                    .items_stretch()
                    .rounded_sm()
                    .overflow_hidden()
                    .bg(accent.opacity(0.08))
                    .border_1()
                    .border_color(accent.opacity(0.25))
                    .child(div().w(px(3.0)).flex_shrink_0().bg(accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2p5()
                            .py_1p5()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(accent)
                                    .child(Icon::new(kind.icon()).text_color(accent))
                                    .child(kind.label(props.labels).clone()),
                            )
                            .child(inner),
                    )
                    .into_any_element()
            }
            CommentBlock::Details {
                summary,
                body,
                index,
            } => {
                let open_state = window.use_keyed_state(
                    ElementId::Name(format!("{}:details:{index}", props.id_prefix).into()),
                    cx,
                    |_, _| false,
                );
                let is_open = *open_state.read(cx);
                let open_state_click = open_state.clone();
                let mut container = div()
                    .w_full()
                    .rounded_sm()
                    .border_1()
                    .border_color(props.colors.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(ElementId::Name(
                                format!("{}:details-btn:{index}", props.id_prefix).into(),
                            ))
                            .px_2()
                            .py_1()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .bg(props.colors.muted.opacity(0.45))
                            .hover(|s| s.bg(props.colors.muted.opacity(0.75)))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(props.colors.foreground)
                            .on_click(move |_, _, cx| {
                                open_state_click.update(cx, |open, cx| {
                                    *open = !*open;
                                    cx.notify();
                                });
                            })
                            .child(
                                Icon::new(if is_open {
                                    AssetIconName::ChevronDown
                                } else {
                                    AssetIconName::ChevronRight
                                })
                                .text_color(props.colors.muted_foreground),
                            )
                            .child(summary),
                    );
                if is_open {
                    let inner = render_comment_markdown_depth(
                        CommentMarkdownProps {
                            id_prefix: &format!("{}:details-body:{index}", props.id_prefix),
                            body: &body,
                            original_lines: props.original_lines,
                            mono_font: props.mono_font,
                            colors: props.colors,
                            labels: props.labels,
                            apply_disabled: props.apply_disabled,
                        },
                        callbacks,
                        depth + 1,
                        window,
                        cx,
                    );
                    container = container.child(
                        div()
                            .p_2()
                            .border_t_1()
                            .border_color(props.colors.border)
                            .child(inner),
                    );
                }
                container.into_any_element()
            }
        };
        children.push(el);
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1p5()
        .children(children)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_suggestion_card(
    id: &str,
    original_lines: &[String],
    suggested: &str,
    mono_font: &SharedString,
    colors: ThemeColor,
    labels: &CommentMarkdownLabels,
    apply_disabled: bool,
    callbacks: &CommentMarkdownCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let copied_state = window.use_keyed_state(
        ElementId::Name(format!("{id}:copied").into()),
        cx,
        |_, _| false,
    );
    let is_copied = *copied_state.read(cx);
    let copied_state_btn = copied_state.clone();
    let copy_cb = callbacks.on_copy_suggestion.clone();
    let copy_payload = suggested.to_owned();

    let mut header_actions = div().flex().items_center().gap_1().child(
        Button::new(ElementId::Name(format!("{id}:copy").into()))
            .ghost()
            .icon(Icon::new(if is_copied {
                AssetIconName::Check
            } else {
                AssetIconName::Copy
            }))
            .label(if is_copied {
                labels.copied_suggestion.clone()
            } else {
                labels.copy_suggestion.clone()
            })
            .on_click(move |_, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy_payload.clone()));
                copied_state_btn.update(cx, |v, cx| {
                    *v = true;
                    cx.notify();
                });
                if let Some(cb) = copy_cb.as_ref() {
                    cb(copy_payload.clone(), window, cx);
                }
            }),
    );

    if let Some(apply_cb) = callbacks.on_apply_suggestion.clone() {
        let apply_payload = suggested.to_owned();
        header_actions = header_actions.child(
            Button::new(ElementId::Name(format!("{id}:apply").into()))
                .primary()
                .disabled(apply_disabled)
                .label(labels.apply_suggestion.clone())
                .on_click(move |_, window, cx| {
                    apply_cb(apply_payload.clone(), window, cx);
                }),
        );
    }

    let diff_rows = cached_suggestion_diff_rows(original_lines, suggested);
    let mut card = div()
        .w_full()
        .rounded_sm()
        .border_1()
        .border_color(colors.border)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .px_2()
                .py_1()
                .bg(colors.muted.opacity(0.55))
                .border_b_1()
                .border_color(colors.border)
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.muted_foreground)
                        .child(Icon::new(AssetIconName::FileDiff))
                        .child(labels.suggested_change.clone()),
                )
                .child(header_actions),
        );

    for row in diff_rows.iter() {
        let (prefix, bg, text_color, word_bg) = match row.tag {
            ChangeTag::Delete => (
                "- ",
                colors.danger.opacity(0.12),
                colors.danger,
                colors.danger.opacity(0.28),
            ),
            ChangeTag::Insert => (
                "+ ",
                colors.success.opacity(0.12),
                colors.success,
                colors.success.opacity(0.28),
            ),
            ChangeTag::Equal => (
                "  ",
                colors.background.opacity(0.0),
                colors.foreground,
                colors.background.opacity(0.0),
            ),
        };
        let display = format!("{prefix}{}", row.text);
        let content: AnyElement = if row.word_highlights.is_empty() {
            div().child(display).into_any_element()
        } else {
            let prefix_len = prefix.len();
            let highlights: Vec<(Range<usize>, HighlightStyle)> = row
                .word_highlights
                .iter()
                .map(|r| {
                    (
                        (r.start + prefix_len)..(r.end + prefix_len),
                        HighlightStyle {
                            background_color: Some(word_bg),
                            ..HighlightStyle::default()
                        },
                    )
                })
                .collect();
            StyledText::new(SharedString::from(display))
                .with_highlights(highlights)
                .into_any_element()
        };
        card = card.child(
            div()
                .px_2()
                .py_px()
                .bg(bg)
                .font_family(mono_font.clone())
                .text_color(text_color)
                .whitespace_normal()
                .child(content),
        );
    }

    card.into_any_element()
}

struct SuggestionDiffRow {
    tag: ChangeTag,
    text: String,
    word_highlights: Vec<Range<usize>>,
}

const SUGGESTION_DIFF_CACHE_CAP: usize = 128;

thread_local! {
    static SUGGESTION_DIFF_CACHE: RefCell<HashMap<u64, Arc<Vec<SuggestionDiffRow>>>> =
        RefCell::new(HashMap::new());
}

fn cached_suggestion_diff_rows(
    original_lines: &[String],
    suggested: &str,
) -> Arc<Vec<SuggestionDiffRow>> {
    let mut hasher = DefaultHasher::new();
    original_lines.len().hash(&mut hasher);
    for line in original_lines {
        line.hash(&mut hasher);
    }
    suggested.hash(&mut hasher);
    let key = hasher.finish();

    SUGGESTION_DIFF_CACHE.with(|cache| {
        if let Some(hit) = cache.borrow().get(&key) {
            return Arc::clone(hit);
        }
        let suggested_norm = suggested.replace("\r\n", "\n");
        let suggested_lines: Vec<String> = parser::split_replacement_lines(&suggested_norm)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let rows = Arc::new(build_suggestion_diff_rows(original_lines, &suggested_lines));
        let mut map = cache.borrow_mut();
        if map.len() >= SUGGESTION_DIFF_CACHE_CAP {
            map.clear();
        }
        map.insert(key, Arc::clone(&rows));
        rows
    })
}

fn word_diff_highlights(old_line: &str, new_line: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let diff = TextDiff::from_unicode_words(old_line, new_line);
    let mut old_ranges = Vec::new();
    let mut new_ranges = Vec::new();
    let mut old_off = 0usize;
    let mut new_off = 0usize;
    for change in diff.iter_all_changes() {
        let len = change.value().len();
        match change.tag() {
            ChangeTag::Equal => {
                old_off += len;
                new_off += len;
            }
            ChangeTag::Delete => {
                if len > 0 {
                    old_ranges.push(old_off..(old_off + len));
                }
                old_off += len;
            }
            ChangeTag::Insert => {
                if len > 0 {
                    new_ranges.push(new_off..(new_off + len));
                }
                new_off += len;
            }
        }
    }
    (old_ranges, new_ranges)
}

fn build_suggestion_diff_rows(original: &[String], suggested: &[String]) -> Vec<SuggestionDiffRow> {
    if original.is_empty() {
        return suggested
            .iter()
            .map(|l| SuggestionDiffRow {
                tag: ChangeTag::Insert,
                text: l.clone(),
                word_highlights: Vec::new(),
            })
            .collect();
    }
    let old_buf = original.join("\n");
    let new_buf = suggested.join("\n");
    if original.len() == suggested.len() {
        let mut rows = Vec::with_capacity(original.len() * 2);
        for (o, n) in original.iter().zip(suggested.iter()) {
            if o == n {
                rows.push(SuggestionDiffRow {
                    tag: ChangeTag::Equal,
                    text: o.clone(),
                    word_highlights: Vec::new(),
                });
            } else {
                let (old_hl, new_hl) = word_diff_highlights(o, n);
                rows.push(SuggestionDiffRow {
                    tag: ChangeTag::Delete,
                    text: o.clone(),
                    word_highlights: old_hl,
                });
                rows.push(SuggestionDiffRow {
                    tag: ChangeTag::Insert,
                    text: n.clone(),
                    word_highlights: new_hl,
                });
            }
        }
        return rows;
    }
    let diff = TextDiff::from_lines(&old_buf, &new_buf);
    diff.iter_all_changes()
        .map(|change| SuggestionDiffRow {
            tag: change.tag(),
            text: change.value().trim_end_matches('\n').to_owned(),
            word_highlights: Vec::new(),
        })
        .collect()
}
