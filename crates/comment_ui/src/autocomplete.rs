use std::ops::Range;

use githunk_util::clamp_char_boundary;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::input::{
    Enter as InputEnter, Escape as InputEscape, Indent as InputIndent, MoveDown as InputMoveDown,
    MoveUp as InputMoveUp, TextareaState,
};
use gpui_kit::component::{Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, AnyElement, App, Bounds, Div, ElementId, Entity, FontWeight, MouseButton, Pixels,
    Point, SharedString, Stateful, Window, anchored, deferred, div, px, rems,
};

const MAX_AUTOCOMPLETE_CANDIDATES: usize = 8;
const MAX_TRIGGER_QUERY_LEN: usize = 64;
const POPUP_FLIP_HEIGHT_PX: f32 = 180.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerTriggerKind {
    Mention,
    Reference,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerMentionItem {
    pub login: String,
    pub display_name: Option<String>,
    pub badge: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerReferenceItem {
    pub prefix: char,
    pub number: u64,
    pub title: String,
    pub is_pr: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommentComposerAutocomplete {
    pub mentions: Vec<ComposerMentionItem>,
    pub references: Vec<ComposerReferenceItem>,
    pub enable_bang_reference: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveComposerTrigger {
    pub kind: ComposerTriggerKind,
    pub trigger_char: char,
    pub replace_range: Range<usize>,
    pub query: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutocompleteCandidate {
    pub id: SharedString,
    pub kind: ComposerTriggerKind,
    pub is_pr: bool,
    pub primary: SharedString,
    pub secondary: Option<SharedString>,
    pub badge: Option<SharedString>,
    pub insert_text: String,
}

#[derive(Default)]
pub(crate) struct ComposerAutocompleteState {
    pub(crate) selected_ix: usize,
    pub(crate) last_query_key: Option<(usize, String)>,
    pub(crate) dismissed_key: Option<(usize, String)>,
}

fn is_valid_trigger_boundary(prev: Option<char>) -> bool {
    match prev {
        None => true,
        Some(ch) => {
            !ch.is_ascii_alphanumeric() && !matches!(ch, '_' | '.' | '@' | '#' | '!' | '/' | '&')
        }
    }
}

fn is_fence_marker(line: &str) -> Option<(u8, usize)> {
    let trimmed = line.trim_start();
    let first = trimmed.bytes().next()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == first).count();
    (count >= 3).then_some((first, count))
}

fn is_inside_fenced_code(before_cursor: &str) -> bool {
    let mut open: Option<(u8, usize)> = None;
    // Only inspect complete lines strictly before the current line.
    if let Some(last_nl) = before_cursor.rfind('\n') {
        for line in before_cursor[..last_nl].split('\n') {
            if let Some((ch, len)) = is_fence_marker(line) {
                match open {
                    None => open = Some((ch, len)),
                    Some((open_ch, open_len)) if open_ch == ch && len >= open_len => {
                        let rest = line.trim_start()[len..].trim();
                        if rest.is_empty() {
                            open = None;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    open.is_some()
}

fn is_query_char(kind: ComposerTriggerKind, ch: char) -> bool {
    match kind {
        ComposerTriggerKind::Mention => ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'),
        ComposerTriggerKind::Reference => ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'),
    }
}

/// Detects an active `@mention`, `#ref`, or (when enabled) `!mr` trigger immediately
/// before `cursor_byte`, suppressing triggers inside code fences, inline backticks,
/// emails, Markdown headings, and URL path segments.
pub fn detect_active_trigger(
    text: &str,
    cursor_byte: usize,
    enable_bang_reference: bool,
) -> Option<ActiveComposerTrigger> {
    let cursor = clamp_char_boundary(text, cursor_byte);
    let before = &text[..cursor];
    if is_inside_fenced_code(before) {
        return None;
    }

    let line_start = before.rfind('\n').map_or(0, |idx| idx + 1);
    let line_before = &before[line_start..];

    let mut trigger_rel = None;
    for (idx, ch) in line_before.char_indices().rev() {
        if ch.is_whitespace() {
            break;
        }
        let kind = match ch {
            '@' => Some(ComposerTriggerKind::Mention),
            '#' => Some(ComposerTriggerKind::Reference),
            '!' if enable_bang_reference => Some(ComposerTriggerKind::Reference),
            _ => None,
        };
        if let Some(kind) = kind {
            trigger_rel = Some((idx, ch, kind));
            break;
        }
    }

    let (rel_idx, trigger_char, kind) = trigger_rel?;
    let abs_start = line_start + rel_idx;
    let query = &before[abs_start + trigger_char.len_utf8()..];
    if query.len() > MAX_TRIGGER_QUERY_LEN || !query.chars().all(|c| is_query_char(kind, c)) {
        return None;
    }

    let prev = before[..abs_start].chars().next_back();
    if !is_valid_trigger_boundary(prev) {
        return None;
    }

    // Reject inline code spans: odd number of backticks before trigger on the same line.
    let backticks_before = line_before[..rel_idx]
        .bytes()
        .filter(|&b| b == b'`')
        .count();
    if backticks_before % 2 == 1 {
        return None;
    }

    Some(ActiveComposerTrigger {
        kind,
        trigger_char,
        replace_range: abs_start..cursor,
        query: query.to_owned(),
    })
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut chars = needle.chars();
    let Some(mut target) = chars.next() else {
        return true;
    };
    for ch in haystack.chars() {
        if ch == target {
            if let Some(next) = chars.next() {
                target = next;
            } else {
                return true;
            }
        }
    }
    false
}

fn score_candidate(primary: &str, secondary: Option<&str>, query_lower: &str) -> Option<u8> {
    if query_lower.is_empty() {
        return Some(0);
    }
    let p_lower = primary.to_ascii_lowercase();
    if p_lower.starts_with(query_lower) {
        return Some(0);
    }
    let s_lower = secondary.map(|s| s.to_lowercase());
    if s_lower
        .as_deref()
        .is_some_and(|s| s.starts_with(query_lower))
    {
        return Some(1);
    }
    if p_lower.contains(query_lower) || is_subsequence(query_lower, &p_lower) {
        return Some(2);
    }
    if s_lower.as_deref().is_some_and(|s| s.contains(query_lower)) {
        return Some(3);
    }
    None
}

/// Filters and ranks autocomplete candidates for `trigger` (at most 8 items).
pub fn filter_autocomplete_candidates(
    ac: &CommentComposerAutocomplete,
    trigger: &ActiveComposerTrigger,
) -> Vec<AutocompleteCandidate> {
    let query_lower = trigger.query.to_ascii_lowercase();
    let mut scored: Vec<(u8, usize, AutocompleteCandidate)> = Vec::new();

    match trigger.kind {
        ComposerTriggerKind::Mention => {
            for (idx, item) in ac.mentions.iter().enumerate() {
                let secondary = item
                    .display_name
                    .as_deref()
                    .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case(&item.login));
                if let Some(tier) = score_candidate(&item.login, secondary, &query_lower) {
                    scored.push((
                        tier,
                        idx,
                        AutocompleteCandidate {
                            id: format!("mention:{}", item.login).into(),
                            kind: ComposerTriggerKind::Mention,
                            is_pr: false,
                            primary: format!("@{}", item.login).into(),
                            secondary: secondary.map(|s| s.to_owned().into()),
                            badge: item.badge.clone().map(Into::into),
                            insert_text: format!("@{} ", item.login),
                        },
                    ));
                }
            }
        }
        ComposerTriggerKind::Reference => {
            for (idx, item) in ac.references.iter().enumerate() {
                if item.prefix != trigger.trigger_char {
                    continue;
                }
                let num_str = item.number.to_string();
                let secondary = (!item.title.trim().is_empty()).then_some(item.title.as_str());
                if let Some(tier) = score_candidate(&num_str, secondary, &query_lower) {
                    scored.push((
                        tier,
                        idx,
                        AutocompleteCandidate {
                            id: format!("ref:{}{}", item.prefix, item.number).into(),
                            kind: ComposerTriggerKind::Reference,
                            is_pr: item.is_pr,
                            primary: format!("{}{}", item.prefix, item.number).into(),
                            secondary: secondary.map(|s| s.to_owned().into()),
                            badge: None,
                            insert_text: format!("{}{} ", item.prefix, item.number),
                        },
                    ));
                }
            }
        }
    }

    scored.sort_by_key(|(tier, idx, _)| (*tier, *idx));
    scored.truncate(MAX_AUTOCOMPLETE_CANDIDATES);
    scored.into_iter().map(|(_, _, c)| c).collect()
}

/// Replaces `range` with `insert_text` while avoiding a duplicate trailing space.
pub fn apply_composer_completion_text(
    text: &str,
    range: Range<usize>,
    insert_text: &str,
) -> (String, usize) {
    let start = clamp_char_boundary(text, range.start);
    let end = clamp_char_boundary(text, range.end.max(start));
    let mut out = String::with_capacity(text.len() + insert_text.len());
    out.push_str(&text[..start]);
    out.push_str(insert_text);
    let caret = out.len();
    let suffix = &text[end..];
    if insert_text.ends_with(' ') && suffix.starts_with(' ') {
        out.push_str(&suffix[1..]);
    } else {
        out.push_str(suffix);
    }
    (out, caret)
}

pub fn apply_composer_completion(
    input: &Entity<TextareaState>,
    range: Range<usize>,
    insert_text: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let (new_text, caret) = {
        let value = input.read(cx).value();
        apply_composer_completion_text(value.as_ref(), range, insert_text)
    };
    input.update(cx, |state, cx| {
        state.set_value(new_text, window, cx);
        state.set_selected_range(caret..caret, cx);
        state.focus(window, cx);
    });
}

/// Inserts a trigger character (`@` or `#`) at the caret, prepending a space when needed
/// to satisfy the trigger boundary rule, and focuses the textarea so autocomplete appears.
pub fn insert_trigger_char(
    input: &Entity<TextareaState>,
    trigger: char,
    window: &mut Window,
    cx: &mut App,
) {
    let (new_text, caret) = {
        let state = input.read(cx);
        let value = state.value();
        let range = state.selected_range();
        let start = clamp_char_boundary(value.as_ref(), range.start);
        let end = clamp_char_boundary(value.as_ref(), range.end.max(start));
        let prev = value[..start].chars().next_back();
        let needs_space = !is_valid_trigger_boundary(prev);
        let mut out = String::with_capacity(value.len() + 2);
        out.push_str(&value[..start]);
        if needs_space {
            out.push(' ');
        }
        out.push(trigger);
        let caret = out.len();
        out.push_str(&value[end..]);
        (out, caret)
    };
    input.update(cx, |state, cx| {
        state.set_value(new_text, window, cx);
        state.set_selected_range(caret..caret, cx);
        state.focus(window, cx);
    });
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_autocomplete_popup(
    id_prefix: &str,
    kind: ComposerTriggerKind,
    replace_range: Range<usize>,
    candidates: &[AutocompleteCandidate],
    selected_ix: usize,
    input: &Entity<TextareaState>,
    ac_state: &Entity<ComposerAutocompleteState>,
    wrap_bounds: Option<Bounds<Pixels>>,
    colors: ThemeColor,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let viewport_h = window.viewport_size().height;
    let (pos, anchor) = if let Some(geom) = input.read(cx).prepaint_caret_geometry() {
        let caret = geom.cursor_bounds();
        let caret_top = caret.origin.y + geom.scroll_offset().y;
        let caret_bottom = caret_top + geom.line_height();
        let space_below = viewport_h - caret_bottom;
        if space_below >= px(POPUP_FLIP_HEIGHT_PX) || space_below >= caret_top {
            (
                Some(Point::new(caret.origin.x, caret_bottom + px(4.0))),
                Anchor::TopLeft,
            )
        } else {
            (
                Some(Point::new(caret.origin.x, caret_top - px(4.0))),
                Anchor::BottomLeft,
            )
        }
    } else if let Some(bounds) = wrap_bounds {
        let space_below = viewport_h - bounds.bottom();
        if space_below >= px(POPUP_FLIP_HEIGHT_PX) || space_below >= bounds.top() {
            (
                Some(Point::new(bounds.left(), bounds.bottom() + px(2.0))),
                Anchor::TopLeft,
            )
        } else {
            (
                Some(Point::new(bounds.left(), bounds.top() - px(2.0))),
                Anchor::BottomLeft,
            )
        }
    } else {
        (None, Anchor::TopLeft)
    };

    let header_title = match kind {
        ComposerTriggerKind::Mention => crate::t!("comment.autocomplete.mentions").into_owned(),
        ComposerTriggerKind::Reference => crate::t!("comment.autocomplete.references").into_owned(),
    };
    let hint = crate::t!("comment.autocomplete.hint").into_owned();

    let mut rows = Vec::with_capacity(candidates.len());
    for (idx, item) in candidates.iter().enumerate() {
        let selected = idx == selected_ix;
        let icon_name = match item.kind {
            ComposerTriggerKind::Mention => AssetIconName::CircleUser,
            ComposerTriggerKind::Reference if item.is_pr => AssetIconName::GitPullRequest,
            ComposerTriggerKind::Reference => AssetIconName::CircleDot,
        };
        let input_pick = input.clone();
        let ac_pick = ac_state.clone();
        let range_pick = replace_range.clone();
        let insert_pick = item.insert_text.clone();

        rows.push(
            div()
                .id(ElementId::Name(
                    format!("{id_prefix}:ac:{}", item.id).into(),
                ))
                .w_full()
                .px_2()
                .py_1()
                .rounded_sm()
                .flex()
                .items_center()
                .gap_1p5()
                .bg(if selected {
                    colors.list_active
                } else {
                    colors.popover
                })
                .text_color(colors.popover_foreground)
                .hover(|s| s.bg(colors.list_hover))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    ac_pick.update(cx, |st, _| {
                        st.selected_ix = 0;
                        st.last_query_key = None;
                        st.dismissed_key = None;
                    });
                    apply_composer_completion(
                        &input_pick,
                        range_pick.clone(),
                        &insert_pick,
                        window,
                        cx,
                    );
                })
                .child(
                    Icon::new(icon_name)
                        .size_3p5()
                        .flex_shrink_0()
                        .text_color(if selected {
                            colors.foreground
                        } else {
                            colors.muted_foreground
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .font_weight(FontWeight::MEDIUM)
                        .child(item.primary.clone()),
                )
                .when_some(item.secondary.clone(), |row, sec| {
                    row.child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(colors.muted_foreground)
                            .child(sec),
                    )
                })
                .when_some(item.badge.clone(), |row, badge| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .px_1()
                            .rounded_sm()
                            .bg(colors.muted)
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(badge),
                    )
                })
                .into_any_element(),
        );
    }

    let card = div()
        .id(ElementId::Name(format!("{id_prefix}:ac-popup").into()))
        .debug_selector(|| "comment-autocomplete-popup".into())
        .w(rems(16.0))
        .max_h(rems(14.0))
        .overflow_y_scroll()
        .rounded_md()
        .border_1()
        .border_color(colors.border)
        .bg(colors.popover)
        .text_color(colors.popover_foreground)
        .shadow_md()
        .p_1()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .px_2()
                .py_0p5()
                .flex()
                .items_center()
                .justify_between()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(header_title)
                .child(hint),
        )
        .children(rows);

    let mut anch = anchored()
        .anchor(anchor)
        .snap_to_window_with_margin(px(8.0))
        .child(card);
    if let Some(p) = pos {
        anch = anch.position(p);
    }
    deferred(anch)
        .with_priority(gpui_kit::base::POPUP_PRIORITY)
        .into_any_element()
}

pub(crate) type AutocompleteKeyCtx = (Range<usize>, (usize, String), String, usize, usize);

pub(crate) fn attach_autocomplete_actions(
    container: Stateful<Div>,
    ac_key_ctx: Option<AutocompleteKeyCtx>,
    ac_state: &Entity<ComposerAutocompleteState>,
    input: &Entity<TextareaState>,
) -> Stateful<Div> {
    let ac_down_ctx = ac_key_ctx.clone();
    let ac_down_state = ac_state.clone();
    let ac_up_ctx = ac_key_ctx.clone();
    let ac_up_state = ac_state.clone();
    let ac_enter_ctx = ac_key_ctx.clone();
    let ac_enter_state = ac_state.clone();
    let ac_enter_input = input.clone();
    let ac_tab_ctx = ac_key_ctx.clone();
    let ac_tab_state = ac_state.clone();
    let ac_tab_input = input.clone();
    let ac_esc_ctx = ac_key_ctx;
    let ac_esc_state = ac_state.clone();

    container
        .capture_action(move |_: &InputMoveDown, _, cx| {
            if let Some((_, query_key, _, selected_ix, len)) = ac_down_ctx.as_ref() {
                cx.stop_propagation();
                let next = if *selected_ix + 1 < *len {
                    *selected_ix + 1
                } else {
                    0
                };
                ac_down_state.update(cx, |st, cx| {
                    st.selected_ix = next;
                    st.last_query_key = Some(query_key.clone());
                    cx.notify();
                });
            }
        })
        .capture_action(move |_: &InputMoveUp, _, cx| {
            if let Some((_, query_key, _, selected_ix, len)) = ac_up_ctx.as_ref() {
                cx.stop_propagation();
                let next = if *selected_ix == 0 {
                    *len - 1
                } else {
                    *selected_ix - 1
                };
                ac_up_state.update(cx, |st, cx| {
                    st.selected_ix = next;
                    st.last_query_key = Some(query_key.clone());
                    cx.notify();
                });
            }
        })
        .capture_action(move |_: &InputEnter, window, cx| {
            if let Some((replace_range, _, insert_text, _, _)) = ac_enter_ctx.as_ref() {
                cx.stop_propagation();
                ac_enter_state.update(cx, |st, _| {
                    st.selected_ix = 0;
                    st.last_query_key = None;
                    st.dismissed_key = None;
                });
                apply_composer_completion(
                    &ac_enter_input,
                    replace_range.clone(),
                    insert_text,
                    window,
                    cx,
                );
            }
        })
        .capture_action(move |_: &InputIndent, window, cx| {
            if let Some((replace_range, _, insert_text, _, _)) = ac_tab_ctx.as_ref() {
                cx.stop_propagation();
                ac_tab_state.update(cx, |st, _| {
                    st.selected_ix = 0;
                    st.last_query_key = None;
                    st.dismissed_key = None;
                });
                apply_composer_completion(
                    &ac_tab_input,
                    replace_range.clone(),
                    insert_text,
                    window,
                    cx,
                );
            }
        })
        .capture_action(move |_: &InputEscape, _, cx| {
            if let Some((_, query_key, _, _, _)) = ac_esc_ctx.as_ref() {
                cx.stop_propagation();
                ac_esc_state.update(cx, |st, cx| {
                    st.dismissed_key = Some(query_key.clone());
                    cx.notify();
                });
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_active_trigger_handles_boundaries_code_and_bang() {
        let t = detect_active_trigger("@al", 3, false).expect("at start");
        assert_eq!(t.kind, ComposerTriggerKind::Mention);
        assert_eq!(t.query, "al");
        assert_eq!(t.replace_range, 0..3);

        let t = detect_active_trigger("hi @bob", 7, false).expect("after space");
        assert_eq!(t.query, "bob");
        assert_eq!(t.replace_range, 3..7);

        let t = detect_active_trigger("请看@alice", "请看@alice".len(), false).expect("after CJK");
        assert_eq!(t.query, "alice");

        assert!(detect_active_trigger("foo@bar.com", 11, false).is_none());
        assert!(detect_active_trigger("## heading", 10, false).is_none());
        assert!(detect_active_trigger("&#123", 5, false).is_none());
        assert!(detect_active_trigger("path/@foo", 9, false).is_none());
        assert!(detect_active_trigger("inline `@alice`", 14, false).is_none());
        assert!(detect_active_trigger("```\n@alice", 10, false).is_none());
        assert!(detect_active_trigger("```\ncode\n```\n@alice", 19, false).is_some());
        assert!(detect_active_trigger("~~~md\n#12", 9, false).is_none());
        assert!(detect_active_trigger("!42", 3, false).is_none());
        let mr = detect_active_trigger("!42", 3, true).expect("gitlab bang");
        assert_eq!(mr.kind, ComposerTriggerKind::Reference);
        assert_eq!(mr.trigger_char, '!');
        assert_eq!(mr.query, "42");
    }

    #[test]
    fn filter_autocomplete_candidates_ranks_by_tier_and_prefix() {
        let ac = CommentComposerAutocomplete {
            mentions: vec![
                ComposerMentionItem {
                    login: "charlie".into(),
                    display_name: Some("Alvin".into()),
                    badge: None,
                },
                ComposerMentionItem {
                    login: "malice".into(),
                    display_name: None,
                    badge: None,
                },
                ComposerMentionItem {
                    login: "alice".into(),
                    display_name: Some("Alice Wang".into()),
                    badge: Some("Author".into()),
                },
            ],
            references: vec![
                ComposerReferenceItem {
                    prefix: '#',
                    number: 12,
                    title: "Fix login".into(),
                    is_pr: true,
                },
                ComposerReferenceItem {
                    prefix: '!',
                    number: 12,
                    title: "GitLab MR".into(),
                    is_pr: true,
                },
            ],
            enable_bang_reference: true,
        };

        let mention_trigger = detect_active_trigger("@al", 3, true).unwrap();
        let res = filter_autocomplete_candidates(&ac, &mention_trigger);
        assert_eq!(res.len(), 3);
        assert_eq!(res[0].primary.as_ref(), "@alice");
        assert_eq!(res[1].primary.as_ref(), "@charlie");
        assert_eq!(res[2].primary.as_ref(), "@malice");

        let ref_trigger = detect_active_trigger("#1", 2, true).unwrap();
        let refs = filter_autocomplete_candidates(&ac, &ref_trigger);
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].primary.as_ref(), "#12");
        assert_eq!(refs[0].insert_text, "#12 ");
    }

    #[test]
    fn apply_composer_completion_text_avoids_double_space() {
        let (out, caret) = apply_composer_completion_text("hi @al there", 3..6, "@alice ");
        assert_eq!(out, "hi @alice there");
        assert_eq!(caret, 10);

        let (out, caret) = apply_composer_completion_text("hi @al", 3..6, "@alice ");
        assert_eq!(out, "hi @alice ");
        assert_eq!(caret, 10);
    }
}
