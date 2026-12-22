use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use githunk_core::{DiffInlineSlotAnchor, DiffLinePosition};
use githunk_plugin_api::{
    DiffDecoration, DiffOverlayLayer, GutterMarkerRenderFn, InlineWidgetRenderFn,
};
use githunk_plugin_forge_api::{CommentBodySegment, PrReviewThread, split_comment_suggestions};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, FontWeight, SharedString, WeakEntity, div, px};

use super::state::{ActiveInlineComposer, PrReviewWorkspaceView};
use super::{PendingInlineComment, pr_side_to_diff_side};
use crate::tr;

enum SlotPayload {
    Thread(PrReviewThread),
    Pending(PendingInlineComment),
    Composer(ActiveInlineComposer),
}

pub(super) fn build_pr_review_overlay(
    view: &PrReviewWorkspaceView,
    view_weak: WeakEntity<PrReviewWorkspaceView>,
    colors: ThemeColor,
    cx: &App,
) -> DiffOverlayLayer {
    let mut anchors: Vec<DiffInlineSlotAnchor> = Vec::new();
    let mut payloads: HashMap<String, SlotPayload> = HashMap::new();
    let mut marker_positions: Vec<DiffLinePosition> = Vec::new();
    let mut marker_counts: HashMap<DiffLinePosition, usize> = HashMap::new();
    let mut decorations: Vec<DiffDecoration> = Vec::new();
    let mut order_seq = 0i32;

    for thread in &view.threads {
        order_seq += 1;
        let anchor_id = format!("pr-thread:{}", thread.id);
        let anchor = if thread.is_outdated || thread.line.is_none() {
            DiffInlineSlotAnchor::file_top(anchor_id.clone(), thread.path.clone())
                .with_order(order_seq)
        } else {
            let pos = PrReviewWorkspaceView::thread_anchor_position(thread)
                .expect("checked thread.line.is_some()");
            *marker_counts.entry(pos.clone()).or_insert(0) += 1;
            marker_positions.push(pos.clone());
            DiffInlineSlotAnchor::line(anchor_id.clone(), pos).with_order(order_seq)
        };
        anchors.push(anchor);
        payloads.insert(anchor_id, SlotPayload::Thread(thread.clone()));
    }

    for pending in &view.pending_comments {
        order_seq += 1;
        let pos = DiffLinePosition::new(
            pending.path.clone(),
            pr_side_to_diff_side(pending.side),
            pending.line as usize,
        );
        let anchor_id = format!("pr-pending:{}", pending.id);
        *marker_counts.entry(pos.clone()).or_insert(0) += 1;
        marker_positions.push(pos.clone());
        decorations.push(
            DiffDecoration::new(pending.to_diff_range())
                .with_background(colors.warning.opacity(0.12)),
        );
        anchors.push(DiffInlineSlotAnchor::line(anchor_id.clone(), pos).with_order(order_seq));
        payloads.insert(anchor_id, SlotPayload::Pending(pending.clone()));
    }

    if let Some(composer) = view.active_composer.as_ref() {
        order_seq += 1;
        let pos = DiffLinePosition::new(
            composer.range.path().to_owned(),
            composer.range.end_side(),
            composer.range.end_line(),
        );
        let anchor_id = "pr-inline-composer".to_owned();
        decorations.push(
            DiffDecoration::new(composer.range.clone())
                .with_background(colors.primary.opacity(0.14)),
        );
        anchors.push(DiffInlineSlotAnchor::line(anchor_id.clone(), pos).with_order(order_seq));
        payloads.insert(anchor_id, SlotPayload::Composer(composer.clone()));
    }

    marker_positions.sort();
    marker_positions.dedup();
    let marker_counts_rc = Rc::new(marker_counts);
    let render_gutter_marker: GutterMarkerRenderFn = Rc::new(move |pos, row_height, cx| {
        let count = marker_counts_rc.get(pos).copied().unwrap_or(0);
        if count == 0 {
            return None;
        }
        let colors = cx.theme().colors;
        Some(
            div()
                .relative()
                .size(row_height)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(AssetIconName::MessageSquare)
                        .size_3()
                        .text_color(colors.primary),
                )
                .when(count > 1, |el| {
                    el.child(
                        div()
                            .absolute()
                            .right(px(0.0))
                            .bottom(px(0.0))
                            .px(px(2.0))
                            .rounded_xs()
                            .bg(colors.primary)
                            .text_color(colors.primary_foreground)
                            .text_size(px(8.0))
                            .line_height(px(9.0))
                            .child(count.to_string()),
                    )
                })
                .into_any_element(),
        )
    });

    let payloads_rc = Rc::new(payloads);
    let expanded_resolved: Rc<HashSet<String>> = Rc::new(view.expanded_resolved_threads.clone());
    let expanded_outdated: Rc<HashSet<String>> = Rc::new(view.expanded_outdated_hunks.clone());
    let in_flight: Rc<HashSet<String>> = Rc::new(view.in_flight_threads.clone());
    let active_reply = view.active_reply_thread.clone();
    let reply_inputs = Rc::new(view.reply_inputs.clone());
    let authenticated = view.authenticated;
    let mono_font = cx.theme().mono_font_family.clone();

    let original_by_thread: Rc<HashMap<String, Vec<String>>> = Rc::new(
        view.threads
            .iter()
            .filter_map(|t| {
                let (lo, hi) = t.display_line_range()?;
                let file = view.diff_state.read(cx).document().file(&t.path)?;
                let side = pr_side_to_diff_side(t.side);
                let orig: Vec<String> = file
                    .source_lines()
                    .into_iter()
                    .filter(|(p, _)| {
                        p.side() == side && p.line() >= lo as usize && p.line() <= hi as usize
                    })
                    .map(|(_, txt)| txt.to_owned())
                    .collect();
                Some((t.id.clone(), orig))
            })
            .collect(),
    );

    let render_inline: InlineWidgetRenderFn = Rc::new(move |anchor, _window, cx| {
        let payload = payloads_rc.get(anchor.id())?;
        let colors = cx.theme().colors;
        let weak = view_weak.clone();
        match payload {
            SlotPayload::Thread(thread) => {
                let orig_lines = original_by_thread
                    .get(&thread.id)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                Some(render_thread_card(
                    thread,
                    orig_lines,
                    expanded_resolved.contains(&thread.id),
                    expanded_outdated.contains(&thread.id),
                    in_flight.contains(&format!("reply:{}", thread.id))
                        || in_flight.contains(&format!("resolve:{}", thread.id)),
                    active_reply.as_deref() == Some(thread.id.as_str()),
                    reply_inputs.get(&thread.id).cloned(),
                    authenticated,
                    &mono_font,
                    colors,
                    weak,
                ))
            }
            SlotPayload::Pending(pending) => {
                Some(render_pending_card(pending, &mono_font, colors, weak))
            }
            SlotPayload::Composer(composer) => Some(render_composer_card(composer, colors, weak)),
        }
    });

    DiffOverlayLayer::new_markers(marker_positions, decorations, render_gutter_marker)
        .with_inline_widgets(anchors, render_inline)
}

#[allow(clippy::too_many_arguments)]
fn render_thread_card(
    thread: &PrReviewThread,
    orig_lines: &[String],
    resolved_expanded: bool,
    outdated_hunk_open: bool,
    busy: bool,
    reply_open: bool,
    reply_input: Option<gpui_kit::Entity<gpui_kit::component::input::TextareaState>>,
    authenticated: bool,
    mono_font: &SharedString,
    colors: ThemeColor,
    weak: WeakEntity<PrReviewWorkspaceView>,
) -> AnyElement {
    let tid = thread.id.clone();
    if thread.is_resolved && !resolved_expanded {
        let tid_show = tid.clone();
        let tid_unres = tid.clone();
        let weak_show = weak.clone();
        let weak_unres = weak;
        let range_text = thread
            .display_line_range()
            .map(|(lo, hi)| {
                if lo == hi {
                    format!("L{lo}")
                } else {
                    format!("L{lo}–L{hi}")
                }
            })
            .unwrap_or_default();
        return div()
            .w_full()
            .my_0p5()
            .px_2p5()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(colors.border)
            .bg(colors.muted.opacity(0.4))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(
                        Icon::new(AssetIconName::Check)
                            .size_3()
                            .text_color(colors.success),
                    )
                    .child(tr("已解决讨论", "Resolved thread"))
                    .when(!range_text.is_empty(), |r| r.child(range_text))
                    .child(format!("({})", thread.comments.len())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new(ElementId::Name(format!("pr-res-show:{tid}").into()))
                            .ghost()
                            .xsmall()
                            .label(tr("展开", "Show"))
                            .on_click(move |_, _, cx| {
                                let _ = weak_show.update(cx, |v, cx| {
                                    v.toggle_resolved_expanded(tid_show.clone(), cx);
                                });
                            }),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("pr-unresolve:{tid}").into()))
                            .ghost()
                            .xsmall()
                            .disabled(busy || !authenticated)
                            .label(tr("重新打开", "Unresolve"))
                            .on_click(move |_, _, cx| {
                                let _ = weak_unres.update(cx, |v, cx| {
                                    v.toggle_thread_resolved(tid_unres.clone(), cx);
                                });
                            }),
                    ),
            )
            .into_any_element();
    }

    let accent = if thread.is_resolved {
        colors.muted_foreground
    } else if thread.is_outdated {
        colors.warning
    } else {
        colors.primary
    };
    let can_resolve = authenticated && !thread.id.starts_with("rest:");
    let can_reply = authenticated && thread.root_comment_id().is_some();

    let mut body = div().flex().flex_col().gap_2();

    // Header row
    let tid_hunk = tid.clone();
    let tid_res = tid.clone();
    let weak_hunk = weak.clone();
    let weak_res = weak.clone();
    body = body.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .when(thread.is_outdated, |r| {
                        r.child(
                            Tag::new()
                                .small()
                                .text_color(colors.warning)
                                .child(tr("已过期", "Outdated")),
                        )
                    })
                    .when(thread.is_resolved, |r| {
                        r.child(
                            Tag::new()
                                .small()
                                .text_color(colors.success)
                                .child(tr("已解决", "Resolved")),
                        )
                    })
                    .when_some(thread.display_line_range(), |r, (lo, hi)| {
                        let lbl = if lo == hi {
                            format!("L{lo}")
                        } else {
                            format!("L{lo}–L{hi}")
                        };
                        r.child(
                            div()
                                .text_xs()
                                .font_family(mono_font.clone())
                                .text_color(colors.muted_foreground)
                                .child(lbl),
                        )
                    })
                    .when(thread.is_outdated && !thread.diff_hunk.is_empty(), |r| {
                        r.child(
                            Button::new(ElementId::Name(format!("pr-hunk-toggle:{tid}").into()))
                                .ghost()
                                .xsmall()
                                .label(if outdated_hunk_open {
                                    tr("隐藏上下文", "Hide hunk")
                                } else {
                                    tr("查看原上下文", "Show hunk")
                                })
                                .on_click(move |_, _, cx| {
                                    let _ = weak_hunk.update(cx, |v, cx| {
                                        v.toggle_outdated_hunk(tid_hunk.clone(), cx);
                                    });
                                }),
                        )
                    }),
            )
            .child(
                Button::new(ElementId::Name(format!("pr-resolve:{tid}").into()))
                    .secondary()
                    .xsmall()
                    .disabled(busy || !can_resolve)
                    .label(if thread.is_resolved {
                        tr("重新打开", "Unresolve")
                    } else {
                        tr("标记已解决", "Resolve")
                    })
                    .on_click(move |_, _, cx| {
                        let _ = weak_res.update(cx, |v, cx| {
                            v.toggle_thread_resolved(tid_res.clone(), cx);
                        });
                    }),
            ),
    );

    if thread.is_outdated && outdated_hunk_open && !thread.diff_hunk.is_empty() {
        body = body.child(
            div()
                .p_2()
                .rounded_sm()
                .border_1()
                .border_color(colors.border)
                .bg(colors.muted.opacity(0.45))
                .font_family(mono_font.clone())
                .text_xs()
                .text_color(colors.muted_foreground)
                .whitespace_normal()
                .child(thread.diff_hunk.clone()),
        );
    }

    for comment in &thread.comments {
        body = body.child(
            div()
                .p_2()
                .rounded_sm()
                .border_1()
                .border_color(colors.border.opacity(0.8))
                .bg(colors.background.opacity(0.6))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(colors.foreground)
                                .child(comment.author.login.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(comment.created_at.chars().take(10).collect::<String>()),
                        ),
                )
                .child(render_comment_body_with_suggestions(
                    &comment.body,
                    orig_lines,
                    mono_font,
                    colors,
                )),
        );
    }

    if reply_open && let Some(input) = reply_input {
        let tid_send = tid.clone();
        let weak_send = weak.clone();
        let weak_cancel = weak;
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .h(px(72.0))
                        .child(Textarea::new(&input).aria_label(tr("回复", "Reply"))),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_1p5()
                        .child(
                            Button::new(ElementId::Name(format!("pr-reply-cancel:{tid}").into()))
                                .ghost()
                                .xsmall()
                                .label(tr("取消", "Cancel"))
                                .on_click(move |_, _, cx| {
                                    let _ = weak_cancel.update(cx, |v, cx| v.close_reply_box(cx));
                                }),
                        )
                        .child(
                            Button::new(ElementId::Name(format!("pr-reply-send:{tid}").into()))
                                .primary()
                                .xsmall()
                                .disabled(busy || !can_reply)
                                .label(tr("发送回复", "Reply"))
                                .on_click(move |_, _, cx| {
                                    let _ = weak_send.update(cx, |v, cx| {
                                        v.submit_reply(tid_send.clone(), cx);
                                    });
                                }),
                        ),
                ),
        );
    } else if can_reply {
        let tid_open = tid.clone();
        let weak_open = weak;
        body = body.child(
            div().flex().justify_start().child(
                Button::new(ElementId::Name(format!("pr-reply-open:{tid}").into()))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AssetIconName::MessageSquare).size_3())
                    .label(tr("回复", "Reply"))
                    .on_click(move |_, window, cx| {
                        let _ = weak_open.update(cx, |v, cx| {
                            v.open_reply_box(tid_open.clone(), window, cx);
                        });
                    }),
            ),
        );
    }

    div()
        .w_full()
        .my_1()
        .flex()
        .items_stretch()
        .overflow_hidden()
        .rounded_md()
        .bg(colors.popover)
        .border_1()
        .border_color(colors.border)
        .child(div().w(px(3.0)).flex_shrink_0().bg(accent))
        .child(div().flex_1().min_w_0().p_2p5().child(body))
        .into_any_element()
}

fn render_comment_body_with_suggestions(
    body: &str,
    orig_lines: &[String],
    mono_font: &SharedString,
    colors: ThemeColor,
) -> AnyElement {
    let segments = split_comment_suggestions(body);
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .children(segments.into_iter().map(|seg| {
            match seg {
                CommentBodySegment::Markdown(text) => div()
                    .text_sm()
                    .text_color(colors.foreground)
                    .whitespace_normal()
                    .child(text)
                    .into_any_element(),
                CommentBodySegment::Suggestion(suggested) => div()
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
                            .bg(colors.muted.opacity(0.6))
                            .border_b_1()
                            .border_color(colors.border)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.muted_foreground)
                            .child(tr("建议修改 (Suggested change)", "Suggested change")),
                    )
                    .children(orig_lines.iter().map(|line| {
                        div()
                            .px_2()
                            .bg(colors.danger.opacity(0.12))
                            .font_family(mono_font.clone())
                            .text_xs()
                            .text_color(colors.danger)
                            .whitespace_normal()
                            .child(format!("- {line}"))
                    }))
                    .children(suggested.lines().map(|line| {
                        div()
                            .px_2()
                            .bg(colors.success.opacity(0.12))
                            .font_family(mono_font.clone())
                            .text_xs()
                            .text_color(colors.success)
                            .whitespace_normal()
                            .child(format!("+ {line}"))
                    }))
                    .into_any_element(),
            }
        }))
        .into_any_element()
}

fn render_pending_card(
    pending: &PendingInlineComment,
    mono_font: &SharedString,
    colors: ThemeColor,
    weak: WeakEntity<PrReviewWorkspaceView>,
) -> AnyElement {
    let pid = pending.id.clone();
    div()
        .w_full()
        .my_1()
        .flex()
        .items_stretch()
        .overflow_hidden()
        .rounded_md()
        .bg(colors.popover)
        .border_1()
        .border_color(colors.warning.opacity(0.5))
        .child(div().w(px(3.0)).flex_shrink_0().bg(colors.warning))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .p_2p5()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Tag::new()
                                        .small()
                                        .text_color(colors.warning)
                                        .child(tr("待提交", "Pending")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(mono_font.clone())
                                        .text_color(colors.muted_foreground)
                                        .child(pending.display_range_label()),
                                ),
                        )
                        .child(
                            Button::new(ElementId::Name(
                                format!("pr-pending-rm:{}", pending.id).into(),
                            ))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(AssetIconName::Trash).size_3())
                            .label(tr("移除", "Remove"))
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |v, cx| {
                                    v.remove_pending_comment(&pid, cx);
                                });
                            }),
                        ),
                )
                .child(render_comment_body_with_suggestions(
                    &pending.body,
                    &[],
                    mono_font,
                    colors,
                )),
        )
        .into_any_element()
}

fn render_composer_card(
    composer: &ActiveInlineComposer,
    colors: ThemeColor,
    weak: WeakEntity<PrReviewWorkspaceView>,
) -> AnyElement {
    let lo = composer.range.start_line().min(composer.range.end_line());
    let hi = composer.range.start_line().max(composer.range.end_line());
    let range_lbl = if lo == hi {
        format!("L{lo}")
    } else {
        format!("L{lo}–L{hi}")
    };
    let weak_sug = weak.clone();
    let weak_cancel = weak.clone();
    let weak_add = weak;
    div()
        .w_full()
        .my_1()
        .flex()
        .items_stretch()
        .overflow_hidden()
        .rounded_md()
        .bg(colors.popover)
        .border_1()
        .border_color(colors.primary.opacity(0.6))
        .child(div().w(px(3.0)).flex_shrink_0().bg(colors.primary))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .p_2p5()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(colors.foreground)
                                .child(format!("{} · {range_lbl}", composer.range.path())),
                        )
                        .child(
                            Button::new("pr-composer-insert-suggestion")
                                .secondary()
                                .xsmall()
                                .label(tr("插入修改建议", "Insert suggestion"))
                                .on_click(move |_, window, cx| {
                                    let _ = weak_sug.update(cx, |v, cx| {
                                        v.insert_suggestion_template(window, cx);
                                    });
                                }),
                        ),
                )
                .child(
                    div().h(px(88.0)).child(
                        Textarea::new(&composer.input)
                            .aria_label(tr("新增行内评审意见", "New inline review comment")),
                    ),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_1p5()
                        .child(
                            Button::new("pr-composer-cancel")
                                .ghost()
                                .xsmall()
                                .label(tr("取消", "Cancel"))
                                .on_click(move |_, _, cx| {
                                    let _ = weak_cancel.update(cx, |v, cx| {
                                        v.cancel_inline_comment(cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("pr-composer-add")
                                .primary()
                                .xsmall()
                                .label(tr("加入本次评审", "Add to review"))
                                .on_click(move |_, _, cx| {
                                    let _ = weak_add.update(cx, |v, cx| {
                                        v.commit_pending_comment(cx);
                                    });
                                }),
                        ),
                ),
        )
        .into_any_element()
}
