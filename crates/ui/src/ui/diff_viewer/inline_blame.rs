use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::hover_card::HoverCard;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, AnyElement, App, ClipboardItem, FontWeight, Pixels, SharedString, Window, div, px, rems,
};

/// One line inside the mini `- / +` diff snippet of the inline blame hover card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineBlameDiffKind {
    Removed,
    Added,
    Context,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineBlameDiffLine {
    pub kind: InlineBlameDiffKind,
    pub text: String,
}

/// Lazily fetched commit detail displayed inside the inline blame hover card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InlineBlameDetail {
    pub body: Option<String>,
    pub snippet: Vec<InlineBlameDiffLine>,
    pub loading: bool,
}

/// Snapshot describing the blame attribution for a single active line.
#[derive(Clone, Debug)]
pub struct InlineBlameData {
    pub oid: Option<[u8; 20]>,
    pub short_oid: String,
    pub previous_oid: Option<String>,
    pub author: String,
    pub is_current_user: bool,
    pub author_time: i64,
    pub summary: String,
    pub detail: InlineBlameDetail,
}

pub type InlineBlameOidCallback = Rc<dyn Fn([u8; 20], &mut Window, &mut App)>;
pub type InlineBlameHoverOpenCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type InlineBlameActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type InlineBlameNotifyCallback = Rc<dyn Fn(String, &mut App)>;

#[derive(Clone, Default)]
pub struct InlineBlameCallbacks {
    pub on_hover_open: Option<InlineBlameHoverOpenCallback>,
    pub on_open_commit: Option<InlineBlameOidCallback>,
    pub on_open_file_history: Option<InlineBlameActionCallback>,
    pub on_compare_previous: Option<InlineBlameOidCallback>,
    pub on_notify_copied: Option<InlineBlameNotifyCallback>,
}

/// Formats a Unix timestamp in seconds relative to `now_secs` (WASM-safe).
pub fn format_relative_time(timestamp_secs: i64, now_secs: i64, is_zh: bool) -> String {
    if timestamp_secs <= 0 {
        return String::new();
    }
    let delta = now_secs.saturating_sub(timestamp_secs).max(0);
    let (value, en_unit, zh_unit) = if delta < 60 {
        return if is_zh {
            "刚刚".to_owned()
        } else {
            "just now".to_owned()
        };
    } else if delta < 3_600 {
        (delta / 60, "minute", "分钟前")
    } else if delta < 86_400 {
        (delta / 3_600, "hour", "小时前")
    } else if delta < 86_400 * 30 {
        (delta / 86_400, "day", "天前")
    } else if delta < 86_400 * 365 {
        (delta / (86_400 * 30), "month", "个月前")
    } else {
        (delta / (86_400 * 365), "year", "年前")
    };
    if is_zh {
        format!("{value} {zh_unit}")
    } else if value == 1 {
        format!("1 {en_unit} ago")
    } else {
        format!("{value} {en_unit}s ago")
    }
}

/// Formats a Unix timestamp in UTC as `YYYY-MM-DD HH:MM` (Howard Hinnant algorithm, WASM-safe).
pub fn format_blame_datetime(timestamp_secs: i64) -> String {
    if timestamp_secs <= 0 {
        return String::new();
    }
    let days = timestamp_secs.div_euclid(86_400);
    let secs_of_day = timestamp_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02}")
}

/// Extracts up to `max_lines` changed lines from a unified patch near `target_line`.
pub fn extract_mini_diff_snippet(
    patch: &str,
    target_line: usize,
    max_lines: usize,
) -> Vec<InlineBlameDiffLine> {
    if patch.is_empty() || max_lines == 0 {
        return Vec::new();
    }
    let mut best_hunk: Vec<InlineBlameDiffLine> = Vec::new();
    let mut fallback_hunk: Vec<InlineBlameDiffLine> = Vec::new();
    let mut current_lines: Vec<InlineBlameDiffLine> = Vec::new();
    let mut hunk_new_start = 0usize;
    let mut hunk_new_len = 0usize;
    let mut in_hunk = false;

    let flush = |best: &mut Vec<InlineBlameDiffLine>,
                 fallback: &mut Vec<InlineBlameDiffLine>,
                 lines: &mut Vec<InlineBlameDiffLine>,
                 new_start: usize,
                 new_len: usize| {
        if lines.is_empty() {
            return;
        }
        let changed_only: Vec<InlineBlameDiffLine> = lines
            .iter()
            .filter(|l| l.kind != InlineBlameDiffKind::Context)
            .take(max_lines)
            .cloned()
            .collect();
        let chosen = if changed_only.is_empty() {
            lines.iter().take(max_lines).cloned().collect()
        } else {
            changed_only
        };
        if fallback.is_empty() {
            *fallback = chosen.clone();
        }
        let end = new_start.saturating_add(new_len.max(1));
        if best.is_empty() && target_line >= new_start && target_line <= end {
            *best = chosen;
        }
        lines.clear();
    };

    for raw in patch.lines() {
        if let Some(rest) = raw.strip_prefix("@@ ") {
            if in_hunk {
                flush(
                    &mut best_hunk,
                    &mut fallback_hunk,
                    &mut current_lines,
                    hunk_new_start,
                    hunk_new_len,
                );
            }
            in_hunk = true;
            let (ns, nl) = parse_hunk_new_range(rest);
            hunk_new_start = ns;
            hunk_new_len = nl;
            continue;
        }
        if !in_hunk {
            continue;
        }
        if raw.starts_with("+++") || raw.starts_with("---") || raw.starts_with("\\ ") {
            continue;
        }
        if let Some(added) = raw.strip_prefix('+') {
            current_lines.push(InlineBlameDiffLine {
                kind: InlineBlameDiffKind::Added,
                text: added.to_owned(),
            });
        } else if let Some(removed) = raw.strip_prefix('-') {
            current_lines.push(InlineBlameDiffLine {
                kind: InlineBlameDiffKind::Removed,
                text: removed.to_owned(),
            });
        } else if let Some(ctx) = raw.strip_prefix(' ') {
            current_lines.push(InlineBlameDiffLine {
                kind: InlineBlameDiffKind::Context,
                text: ctx.to_owned(),
            });
        }
    }
    if in_hunk {
        flush(
            &mut best_hunk,
            &mut fallback_hunk,
            &mut current_lines,
            hunk_new_start,
            hunk_new_len,
        );
    }
    if !best_hunk.is_empty() {
        best_hunk
    } else {
        fallback_hunk
    }
}

fn parse_hunk_new_range(header_after_at: &str) -> (usize, usize) {
    for token in header_after_at.split_whitespace() {
        if let Some(range) = token.strip_prefix('+') {
            let mut parts = range.split(',');
            let start = parts
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(1);
            let len = parts
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(1);
            return (start, len);
        }
    }
    (1, 1)
}

fn current_unix_secs() -> i64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn short_hex(hex: &str) -> String {
    hex.chars().take(7).collect()
}

/// Renders the faint GitLens-style inline blame annotation at the end of the
/// active line, wrapped in a `HoverCard` showing full commit details and a mini diff.
pub fn render_inline_blame_trailing(
    id_key: &str,
    data: InlineBlameData,
    callbacks: InlineBlameCallbacks,
    row_height: Pixels,
    mono_font: SharedString,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let is_zh = rust_i18n::locale().to_ascii_lowercase().starts_with("zh");
    let is_uncommitted = data.oid.is_none();
    let now_secs = current_unix_secs();
    let rel_time = format_relative_time(data.author_time, now_secs, is_zh);
    let full_time = format_blame_datetime(data.author_time);

    let author_display = if data.is_current_user {
        crate::t!("inline_blame.you").to_string()
    } else if data.author.trim().is_empty() {
        "?".to_owned()
    } else {
        data.author.clone()
    };

    let trigger_text = if is_uncommitted {
        crate::t!("inline_blame.uncommitted").to_string()
    } else {
        let mut s = author_display.clone();
        if !rel_time.is_empty() {
            s.push_str(", ");
            s.push_str(&rel_time);
        }
        let summary = data.summary.trim();
        if !summary.is_empty() {
            s.push_str(" • ");
            s.push_str(summary);
        }
        s
    };

    let trigger = div()
        .h(row_height)
        .max_w(px(520.0))
        .truncate()
        .flex()
        .items_center()
        .text_color(colors.muted_foreground.opacity(0.62))
        .hover(|s| s.text_color(colors.muted_foreground))
        .child(trigger_text);

    if is_uncommitted {
        return trigger.into_any_element();
    }

    let id_str = format!("inline-blame-card:{id_key}");
    let on_hover_open = callbacks.on_hover_open.clone();
    let card_data = data;
    let card_callbacks = callbacks;

    HoverCard::new(gpui_kit::ElementId::Name(id_str.into()))
        .anchor(Anchor::BottomLeft)
        .open_delay(Duration::from_millis(260))
        .close_delay(Duration::from_millis(240))
        .trigger(trigger)
        .on_open_change(move |open, window, cx| {
            if *open && let Some(cb) = on_hover_open.as_ref() {
                cb(window, cx);
            }
        })
        .w(px(520.0))
        .content(move |_, _, cx| {
            let colors = cx.theme().colors;
            let short_oid = if card_data.short_oid.is_empty() {
                card_data
                    .oid
                    .map(|o| {
                        let full = githunk_core::oid_hex(&o);
                        short_hex(&full)
                    })
                    .unwrap_or_default()
            } else {
                short_hex(&card_data.short_oid)
            };
            let full_sha = card_data
                .oid
                .map(|o| githunk_core::oid_hex(&o))
                .unwrap_or_else(|| short_oid.clone());
            let prev_short = card_data.previous_oid.as_deref().map(short_hex);

            let header = div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_1p5()
                .child(Icon::new(AssetIconName::User).text_color(colors.muted_foreground))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(if card_data.author.trim().is_empty() {
                            author_display.clone()
                        } else {
                            card_data.author.clone()
                        }),
                )
                .when(card_data.is_current_user, |row| {
                    row.child(Tag::secondary().child(crate::t!("inline_blame.you").to_string()))
                })
                .when(!rel_time.is_empty(), |row| {
                    row.child(Icon::new(AssetIconName::Clock).text_color(colors.muted_foreground))
                        .child(
                            div()
                                .text_color(colors.muted_foreground)
                                .child(rel_time.clone()),
                        )
                })
                .when(!full_time.is_empty(), |row| {
                    row.child(
                        div()
                            .text_color(colors.muted_foreground.opacity(0.8))
                            .child(format!("({full_time})")),
                    )
                });

            let subject = div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.foreground)
                .child(card_data.summary.clone());

            let body_el = card_data
                .detail
                .body
                .as_deref()
                .map(str::trim)
                .filter(|b| !b.is_empty())
                .map(|body| {
                    div()
                        .id(gpui_kit::ElementId::Name(
                            format!("inline-blame-body:{short_oid}").into(),
                        ))
                        .max_h(rems(8.0))
                        .overflow_y_scrollbar()
                        .text_color(colors.muted_foreground)
                        .child(body.to_owned())
                        .into_any_element()
                })
                .or_else(|| {
                    card_data.detail.loading.then(|| {
                        div()
                            .text_color(colors.muted_foreground.opacity(0.75))
                            .child(crate::t!("inline_blame.loading_details").to_string())
                            .into_any_element()
                    })
                });

            let oid = card_data.oid;
            let on_open_commit = card_callbacks.on_open_commit.clone();
            let on_open_history = card_callbacks.on_open_file_history.clone();
            let on_compare_prev = card_callbacks.on_compare_previous.clone();
            let on_copied_sha = card_callbacks.on_notify_copied.clone();
            let copied_sha_label = crate::t!("inline_blame.copied").to_string();
            let sha_for_copy = full_sha.clone();

            let actions = div()
                .flex()
                .items_center()
                .gap_1()
                .pt_1p5()
                .pb_1p5()
                .border_t_1()
                .border_b_1()
                .border_color(colors.border)
                .child(
                    Button::new(gpui_kit::ElementId::Name(
                        format!("inline-blame-sha:{short_oid}").into(),
                    ))
                    .ghost()
                    .icon(Icon::new(AssetIconName::GitCommitHorizontal).text_color(colors.primary))
                    .label(short_oid.clone())
                    .tooltip(crate::t!("inline_blame.open_commit").to_string())
                    .on_click(move |_, window, cx| {
                        if let (Some(oid), Some(cb)) = (oid, on_open_commit.as_ref()) {
                            cb(oid, window, cx);
                        }
                    }),
                )
                .child(
                    Button::new(gpui_kit::ElementId::Name(
                        format!("inline-blame-copy-sha:{short_oid}").into(),
                    ))
                    .ghost()
                    .icon(Icon::new(AssetIconName::Copy))
                    .tooltip(crate::t!("inline_blame.copy_sha").to_string())
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(sha_for_copy.clone()));
                        if let Some(cb) = on_copied_sha.as_ref() {
                            cb(copied_sha_label.clone(), cx);
                        }
                    }),
                )
                .when_some(on_open_history, |row, cb| {
                    row.child(
                        Button::new(gpui_kit::ElementId::Name(
                            format!("inline-blame-history:{short_oid}").into(),
                        ))
                        .ghost()
                        .icon(Icon::new(AssetIconName::Clock))
                        .tooltip(crate::t!("inline_blame.open_file_history").to_string())
                        .on_click(move |_, window, cx| cb(window, cx)),
                    )
                })
                .when_some(oid.zip(on_compare_prev), |row, (oid, cb)| {
                    row.child(
                        Button::new(gpui_kit::ElementId::Name(
                            format!("inline-blame-compare:{short_oid}").into(),
                        ))
                        .ghost()
                        .icon(Icon::new(AssetIconName::GitCompare))
                        .tooltip(crate::t!("inline_blame.compare_previous").to_string())
                        .on_click(move |_, window, cx| cb(oid, window, cx)),
                    )
                });

            let snippet_el = (!card_data.detail.snippet.is_empty()).then(|| {
                let raw_diff = card_data
                    .detail
                    .snippet
                    .iter()
                    .map(|l| {
                        let prefix = match l.kind {
                            InlineBlameDiffKind::Added => '+',
                            InlineBlameDiffKind::Removed => '-',
                            InlineBlameDiffKind::Context => ' ',
                        };
                        format!("{prefix} {}", l.text)
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let on_copied_diff = card_callbacks.on_notify_copied.clone();
                let copied_diff_label = crate::t!("inline_blame.copied").to_string();
                let lines = card_data.detail.snippet.iter().map(|line| {
                    let (prefix, bg, color) = match line.kind {
                        InlineBlameDiffKind::Added => {
                            ("+", Some(colors.success.opacity(0.14)), colors.success)
                        }
                        InlineBlameDiffKind::Removed => {
                            ("-", Some(colors.danger.opacity(0.14)), colors.danger)
                        }
                        InlineBlameDiffKind::Context => (" ", None, colors.muted_foreground),
                    };
                    div()
                        .w_full()
                        .px_2()
                        .py_px()
                        .when_some(bg, |d, c| d.bg(c))
                        .font_family(mono_font.clone())
                        .flex()
                        .gap_1p5()
                        .child(div().flex_shrink_0().text_color(color).child(prefix))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(colors.foreground)
                                .child(line.text.clone()),
                        )
                });
                div()
                    .relative()
                    .w_full()
                    .rounded_sm()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.background)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .children(lines)
                    .child(
                        div().absolute().top_1().right_1().child(
                            Button::new(gpui_kit::ElementId::Name(
                                format!("inline-blame-copy-diff:{short_oid}").into(),
                            ))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(AssetIconName::Copy))
                            .tooltip(crate::t!("inline_blame.copy_diff").to_string())
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(raw_diff.clone()));
                                if let Some(cb) = on_copied_diff.as_ref() {
                                    cb(copied_diff_label.clone(), cx);
                                }
                            }),
                        ),
                    )
            });

            let footer_el = prev_short.map(|from| {
                let on_open_commit = card_callbacks.on_open_commit.clone();
                let label = crate::t!(
                    "inline_blame.changes_between",
                    from = from,
                    to = short_oid.clone()
                )
                .to_string();
                div().flex().items_center().justify_start().child(
                    Button::new(gpui_kit::ElementId::Name(
                        format!("inline-blame-changes:{short_oid}").into(),
                    ))
                    .ghost()
                    .icon(Icon::new(AssetIconName::GitCompare).text_color(colors.muted_foreground))
                    .label(label)
                    .on_click(move |_, window, cx| {
                        if let (Some(oid), Some(cb)) = (oid, on_open_commit.as_ref()) {
                            cb(oid, window, cx);
                        }
                    }),
                )
            });

            div()
                .w_full()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(header)
                .child(subject)
                .children(body_el)
                .child(actions)
                .children(snippet_el)
                .children(footer_el)
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_relative_time_handles_en_and_zh() {
        let now = 1_700_000_000;
        assert_eq!(format_relative_time(now - 10, now, false), "just now");
        assert_eq!(format_relative_time(now - 10, now, true), "刚刚");
        assert_eq!(format_relative_time(now - 60, now, false), "1 minute ago");
        assert_eq!(format_relative_time(now - 300, now, true), "5 分钟前");
        assert_eq!(format_relative_time(now - 7_200, now, false), "2 hours ago");
        assert_eq!(format_relative_time(now - 86_400 * 3, now, true), "3 天前");
        assert_eq!(
            format_relative_time(now - 86_400 * 400, now, false),
            "1 year ago"
        );
    }

    #[test]
    fn format_blame_datetime_formats_utc_correctly() {
        assert_eq!(format_blame_datetime(0), "");
        assert_eq!(format_blame_datetime(1_700_000_000), "2023-11-14 22:13");
        assert_eq!(format_blame_datetime(1_709_251_200), "2024-03-01 00:00");
    }

    #[test]
    fn extract_mini_diff_snippet_prefers_matching_hunk() {
        let patch = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,3 +1,3 @@
-let a = 1;
+let a = 2;
@@ -20,3 +20,3 @@
-let b = old();
+let b = new();
";
        let snippet = extract_mini_diff_snippet(patch, 21, 6);
        assert_eq!(
            snippet,
            vec![
                InlineBlameDiffLine {
                    kind: InlineBlameDiffKind::Removed,
                    text: "let b = old();".to_owned(),
                },
                InlineBlameDiffLine {
                    kind: InlineBlameDiffKind::Added,
                    text: "let b = new();".to_owned(),
                },
            ]
        );
    }
}
