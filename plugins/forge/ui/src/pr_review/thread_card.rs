use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use githunk_comment_ui::{
    CommentComposerCallbacks, CommentComposerLabels, CommentComposerProps,
    CommentMarkdownCallbacks, CommentMarkdownLabels, CommentMarkdownProps,
    SuggestionActionCallback, render_comment_composer, render_comment_markdown,
};
use githunk_diff::{DiffInlineSlotAnchor, DiffLinePosition};
use githunk_plugin_api::{
    DiffDecoration, DiffOverlayLayer, GutterMarkerRenderFn, InlineWidgetRenderFn, WorkbenchDiffHost,
};
use githunk_plugin_forge_api::PrReviewThread;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, MouseButton, SharedString, WeakEntity, Window, div, px,
};

use rust_i18n::t;

use super::state::{ActiveInlineComposer, PrReviewWorkspaceView};
use super::{PendingInlineComment, pr_side_to_diff_side};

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
        let anchor = if thread.is_outdated {
            DiffInlineSlotAnchor::file_top(anchor_id.clone(), thread.path.clone())
                .with_order(order_seq)
        } else if let Some(pos) = PrReviewWorkspaceView::thread_anchor_position(thread) {
            *marker_counts.entry(pos.clone()).or_insert(0) += 1;
            marker_positions.push(pos.clone());
            DiffInlineSlotAnchor::line(anchor_id.clone(), pos).with_order(order_seq)
        } else {
            DiffInlineSlotAnchor::file_top(anchor_id.clone(), thread.path.clone())
                .with_order(order_seq)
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
    let render_gutter_marker: GutterMarkerRenderFn = Rc::new(move |pos, _row_height, cx| {
        let count = marker_counts_rc.get(pos).copied().unwrap_or(0);
        if count == 0 {
            return None;
        }
        let colors = cx.theme().colors;
        Some(
            div()
                .relative()
                .size(px(18.0))
                .rounded_full()
                .bg(colors.popover)
                .border_1()
                .border_color(colors.primary.opacity(0.65))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Icon::new(AssetIconName::MessageSquare)
                        .size(px(10.0))
                        .text_color(colors.primary),
                )
                .when(count > 1, |el| {
                    el.child(
                        div()
                            .absolute()
                            .right(px(-2.0))
                            .top(px(-2.0))
                            .px(px(2.5))
                            .rounded_full()
                            .bg(colors.primary)
                            .text_color(colors.primary_foreground)
                            .text_size(px(8.0))
                            .line_height(px(10.0))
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
    let diff_host = view.diff_host.clone();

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
    let composer_original_lines: Rc<Vec<String>> = Rc::new(
        view.active_composer
            .as_ref()
            .map(|c| {
                let text = view.extract_lines_for_range(&c.range, cx);
                if text.is_empty() {
                    Vec::new()
                } else {
                    text.split('\n').map(str::to_owned).collect()
                }
            })
            .unwrap_or_default(),
    );

    let render_inline: InlineWidgetRenderFn = Rc::new(move |anchor, window, cx| {
        let payload = payloads_rc.get(anchor.id())?;
        let colors = cx.theme().colors;
        let weak = view_weak.clone();
        match payload {
            SlotPayload::Thread(thread) => {
                let orig_lines = original_by_thread
                    .get(&thread.id)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let can_apply = !thread.is_outdated
                    && thread.display_line_range().is_some()
                    && diff_host
                        .as_ref()
                        .is_some_and(|h| h.can_edit_working_tree_file(&thread.path, cx));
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
                    can_apply.then(|| diff_host.clone()).flatten(),
                    &mono_font,
                    colors,
                    weak,
                    window,
                    cx,
                ))
            }
            SlotPayload::Pending(pending) => Some(render_pending_card(
                pending, &mono_font, colors, weak, window, cx,
            )),
            SlotPayload::Composer(composer) => Some(render_composer_card(
                composer,
                composer_original_lines.as_slice(),
                &mono_font,
                colors,
                weak,
                window,
                cx,
            )),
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
    apply_host: Option<Rc<dyn WorkbenchDiffHost>>,
    mono_font: &SharedString,
    colors: ThemeColor,
    weak: WeakEntity<PrReviewWorkspaceView>,
    window: &mut Window,
    cx: &mut App,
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
                    .child(t!("forge.pr_review.resolved_thread").to_string())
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
                            .label(t!("forge.common.show").to_string())
                            .on_click(move |_, _, cx| {
                                let _ = weak_show.update(cx, |v, cx| {
                                    v.toggle_resolved_expanded(tid_show.clone(), cx);
                                });
                            }),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("pr-res-reopen:{tid}").into()))
                            .ghost()
                            .xsmall()
                            .disabled(busy || !authenticated)
                            .label(t!("forge.pr_review.unresolve").to_string())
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
    let can_resolve = authenticated && !thread.id.is_empty();
    let can_reply = authenticated && thread.root_comment_id().is_some();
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

    let tid_res = tid.clone();
    let weak_res = weak.clone();
    let tid_hunk = tid.clone();
    let weak_hunk = weak.clone();
    let md_labels = CommentMarkdownLabels::default();

    let mut body = div().flex().flex_col().gap_2().child(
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
                    .min_w_0()
                    .child(
                        div()
                            .text_xs()
                            .font_family(mono_font.clone())
                            .text_color(colors.muted_foreground)
                            .child(range_text),
                    )
                    .when(thread.is_outdated, |row| {
                        row.child(
                            Tag::new()
                                .small()
                                .text_color(colors.warning)
                                .child(t!("forge.pr_review.outdated").to_string()),
                        )
                    })
                    .when(thread.is_outdated && !thread.diff_hunk.is_empty(), |row| {
                        row.child(
                            Button::new(ElementId::Name(format!("pr-hunk-toggle:{tid}").into()))
                                .ghost()
                                .xsmall()
                                .label(if outdated_hunk_open {
                                    t!("forge.pr_review.hide_hunk").to_string()
                                } else {
                                    t!("forge.pr_review.show_hunk").to_string()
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
                        t!("forge.pr_review.unresolve").to_string()
                    } else {
                        t!("forge.pr_review.resolve").to_string()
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
        let on_apply_suggestion: Option<SuggestionActionCallback> =
            apply_host.as_ref().and_then(|host| {
                let (lo, hi) = thread.display_line_range()?;
                let host = Rc::clone(host);
                let path = thread.path.clone();
                let expected = orig_lines.to_vec();
                let weak_apply = weak.clone();
                Some(Rc::new(
                    move |replacement: String, _window: &mut Window, cx: &mut App| {
                        let res = host.apply_working_tree_line_replacement(
                            &path,
                            lo as usize,
                            hi as usize,
                            &expected,
                            &replacement,
                            cx,
                        );
                        let _ = weak_apply.update(cx, |v, cx| {
                            match res {
                                Ok(()) => {
                                    v.status =
                                        Some(t!("forge.pr_review.suggestion_applied").to_string());
                                    v.error = None;
                                }
                                Err(err) => {
                                    v.error = Some(err);
                                }
                            }
                            cx.notify();
                        });
                    },
                ) as SuggestionActionCallback)
            });
        let md_callbacks = CommentMarkdownCallbacks {
            on_copy_suggestion: None,
            on_apply_suggestion,
        };
        let body_el = render_comment_markdown(
            CommentMarkdownProps {
                id_prefix: &format!("pr-c:{}", comment.id),
                body: &comment.body,
                original_lines: orig_lines,
                mono_font,
                colors,
                labels: &md_labels,
                apply_disabled: busy,
            },
            &md_callbacks,
            window,
            cx,
        );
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
                .child(body_el),
        );
    }

    if reply_open && let Some(input) = reply_input {
        let tid_send = tid.clone();
        let weak_send = weak.clone();
        let weak_cancel = weak;
        let labels = CommentComposerLabels {
            submit: t!("forge.common.reply").to_string().into(),
            cancel: t!("forge.common.cancel").to_string().into(),
            ..Default::default()
        };
        let composer_el = render_comment_composer(
            CommentComposerProps {
                id_prefix: &format!("pr-reply:{tid}"),
                input: &input,
                suggestion_source: None,
                original_lines: orig_lines,
                mono_font,
                colors,
                labels: &labels,
                submit_disabled: busy || !can_reply,
                min_height_px: 72.0,
                input_debug_selector: None,
                submit_debug_selector: None,
                cancel_debug_selector: None,
            },
            &CommentComposerCallbacks {
                on_submit: Some(Rc::new(move |_, cx| {
                    let _ = weak_send.update(cx, |v, cx| {
                        v.submit_reply(tid_send.clone(), cx);
                    });
                })),
                on_cancel: Some(Rc::new(move |_, cx| {
                    let _ = weak_cancel.update(cx, |v, cx| v.close_reply_box(cx));
                })),
            },
            window,
            cx,
        );
        body = body.child(composer_el);
    } else if can_reply {
        let tid_open = tid.clone();
        let weak_open = weak;
        body = body.child(
            div().flex().justify_start().child(
                Button::new(ElementId::Name(format!("pr-reply-open:{tid}").into()))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AssetIconName::MessageSquare).size_3())
                    .label(t!("forge.common.reply").to_string())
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

fn render_pending_card(
    pending: &PendingInlineComment,
    mono_font: &SharedString,
    colors: ThemeColor,
    weak: WeakEntity<PrReviewWorkspaceView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let pid = pending.id.clone();
    let md_labels = CommentMarkdownLabels::default();
    let body_el = render_comment_markdown(
        CommentMarkdownProps {
            id_prefix: &format!("pr-pending-md:{}", pending.id),
            body: &pending.body,
            original_lines: &[],
            mono_font,
            colors,
            labels: &md_labels,
            apply_disabled: true,
        },
        &CommentMarkdownCallbacks::default(),
        window,
        cx,
    );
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
                                        .child(t!("forge.pr_review.pending_tag").to_string()),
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
                            .label(t!("forge.common.remove").to_string())
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |v, cx| {
                                    v.remove_pending_comment(&pid, cx);
                                });
                            }),
                        ),
                )
                .child(body_el),
        )
        .into_any_element()
}

fn render_composer_card(
    composer: &ActiveInlineComposer,
    original_lines: &[String],
    mono_font: &SharedString,
    colors: ThemeColor,
    weak: WeakEntity<PrReviewWorkspaceView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let lo = composer.range.start_line().min(composer.range.end_line());
    let hi = composer.range.start_line().max(composer.range.end_line());
    let range_lbl = if lo == hi {
        format!("L{lo}")
    } else {
        format!("L{lo}–L{hi}")
    };
    let weak_cancel = weak.clone();
    let weak_add = weak;
    let suggestion_source = (!original_lines.is_empty()).then(|| original_lines.join("\n"));
    let labels = CommentComposerLabels {
        submit: t!("forge.pr_review.add_to_review").to_string().into(),
        cancel: t!("forge.common.cancel").to_string().into(),
        ..Default::default()
    };
    let composer_el = render_comment_composer(
        CommentComposerProps {
            id_prefix: "pr-inline-composer",
            input: &composer.input,
            suggestion_source: suggestion_source.as_deref(),
            original_lines,
            mono_font,
            colors,
            labels: &labels,
            submit_disabled: false,
            min_height_px: 88.0,
            input_debug_selector: None,
            submit_debug_selector: Some("pr-composer-add"),
            cancel_debug_selector: Some("pr-composer-cancel"),
        },
        &CommentComposerCallbacks {
            on_submit: Some(Rc::new(move |_, cx| {
                let _ = weak_add.update(cx, |v, cx| {
                    v.commit_pending_comment(cx);
                });
            })),
            on_cancel: Some(Rc::new(move |_, cx| {
                let _ = weak_cancel.update(cx, |v, cx| {
                    v.cancel_inline_comment(cx);
                });
            })),
        },
        window,
        cx,
    );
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
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(format!("{} · {range_lbl}", composer.range.path())),
                )
                .child(composer_el),
        )
        .into_any_element()
}
