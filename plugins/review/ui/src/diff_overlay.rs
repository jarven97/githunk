use std::rc::Rc;

use githunk_plugin_review_api::{
    ActiveDiffPopover, DiffAnnotationItem, DiffAnnotationLayer, DiffGutterMarkerKind,
    DiffOverlayRenderer, DiffPopoverMode, ReviewAnnotationData, ReviewCategory,
    ReviewOverlayContext, ReviewPopoverComposerData, ReviewSeverity, classify_diff_gutter_marker,
    diff_popover_header_label, review_severity_color, review_severity_rank,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{DiffLinePosition, DiffSide};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, Selectable as _, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ElementId, Focusable, Pixels, div, px, relative, rems};

const REVIEW_SEVERITIES: [ReviewSeverity; 4] = [
    ReviewSeverity::Blocker,
    ReviewSeverity::Major,
    ReviewSeverity::Suggestion,
    ReviewSeverity::Note,
];

const REVIEW_CATEGORIES: [ReviewCategory; 7] = [
    ReviewCategory::Bug,
    ReviewCategory::Security,
    ReviewCategory::Performance,
    ReviewCategory::Design,
    ReviewCategory::Style,
    ReviewCategory::Test,
    ReviewCategory::General,
];

pub(crate) struct PluginReviewDiffOverlayRenderer {
    ctx: Rc<ReviewOverlayContext>,
}

impl PluginReviewDiffOverlayRenderer {
    pub(crate) fn new(ctx: Rc<ReviewOverlayContext>) -> Self {
        Self { ctx }
    }
}

impl DiffOverlayRenderer for PluginReviewDiffOverlayRenderer {
    fn render_gutter_popover(
        &self,
        pos: &DiffLinePosition,
        annotations: &[DiffAnnotationItem],
        layer: &Rc<DiffAnnotationLayer>,
        row_height: Pixels,
        colors: ThemeColor,
        cx: &App,
    ) -> AnyElement {
        let comments: Vec<ReviewAnnotationData> = annotations
            .iter()
            .map(|item| {
                self.ctx
                    .review_comments
                    .iter()
                    .find(|c| {
                        c.id == item.id
                            && c.path == item.path
                            && c.side == item.side
                            && c.line == item.line
                    })
                    .cloned()
                    .unwrap_or_else(|| ReviewAnnotationData {
                        id: item.id.clone(),
                        path: item.path.clone(),
                        side: item.side,
                        line: item.line,
                        end_line: item.end_line,
                        severity: ReviewSeverity::Note,
                        category: ReviewCategory::General,
                        resolved: item.resolved,
                        body: item.body.clone(),
                    })
            })
            .collect();
        render_review_gutter_popover(
            pos,
            annotations,
            &comments,
            layer.active_popover.as_ref(),
            &self.ctx,
            row_height,
            colors,
            cx,
        )
    }
}

fn severity_label(severity: ReviewSeverity) -> String {
    match severity {
        ReviewSeverity::Blocker => rust_i18n::t!("inspector.severity_blocker").into_owned(),
        ReviewSeverity::Major => rust_i18n::t!("inspector.severity_major").into_owned(),
        ReviewSeverity::Suggestion => rust_i18n::t!("inspector.severity_suggestion").into_owned(),
        ReviewSeverity::Note => rust_i18n::t!("inspector.severity_note").into_owned(),
    }
}

fn category_label(category: ReviewCategory) -> String {
    match category {
        ReviewCategory::Bug => rust_i18n::t!("popover.category_bug").into_owned(),
        ReviewCategory::Security => rust_i18n::t!("popover.category_security").into_owned(),
        ReviewCategory::Performance => rust_i18n::t!("popover.category_performance").into_owned(),
        ReviewCategory::Design => rust_i18n::t!("popover.category_design").into_owned(),
        ReviewCategory::Style => rust_i18n::t!("popover.category_style").into_owned(),
        ReviewCategory::Test => rust_i18n::t!("popover.category_test").into_owned(),
        ReviewCategory::General => rust_i18n::t!("popover.category_general").into_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_review_gutter_popover(
    pos: &DiffLinePosition,
    annotations: &[DiffAnnotationItem],
    comments: &[ReviewAnnotationData],
    active_popover: Option<&ActiveDiffPopover>,
    overlay_ctx: &Rc<ReviewOverlayContext>,
    row_height: Pixels,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let side_tag = match pos.side() {
        DiffSide::Original => "orig",
        DiffSide::Modified => "mod",
    };
    let is_open = active_popover.is_some_and(|active| &active.anchor == pos);
    let active_mode = active_popover.map(|active| active.mode);
    let tint = if comments.is_empty() {
        colors.primary
    } else if let Some(highest) = comments
        .iter()
        .filter(|c| !c.resolved)
        .max_by_key(|c| review_severity_rank(c.severity))
    {
        review_severity_color(highest.severity, colors)
    } else {
        colors.muted_foreground
    };

    let marker_kind = classify_diff_gutter_marker(pos, annotations, active_popover);
    let bar_color = tint.opacity(if is_open { 0.95 } else { 0.55 });
    let marker_visual: AnyElement = match marker_kind {
        DiffGutterMarkerKind::Anchor {
            count,
            continues_above,
            continues_below,
        } => div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .when(continues_above, |el| {
                el.child(div().absolute().top_0().w(px(2.5)).h(px(3.0)).bg(bar_color))
            })
            .when(continues_below, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .w(px(2.5))
                        .h(px(3.0))
                        .bg(bar_color),
                )
            })
            .child(
                Icon::new(AssetIconName::MessageSquare)
                    .size_3()
                    .text_color(tint),
            )
            .when(count > 1, |el| {
                el.child(
                    div()
                        .absolute()
                        .right(px(0.0))
                        .bottom(px(0.0))
                        .px(px(2.0))
                        .rounded_xs()
                        .bg(tint)
                        .text_color(colors.primary_foreground)
                        .text_size(px(8.0))
                        .line_height(px(9.0))
                        .child(count.to_string()),
                )
            })
            .into_any_element(),
        DiffGutterMarkerKind::RangeMiddle => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(div().w(px(2.5)).h_full().bg(bar_color))
            .into_any_element(),
        DiffGutterMarkerKind::RangeEnd => {
            let endpoint_color = tint.opacity(if is_open { 1.0 } else { 0.85 });
            div()
                .relative()
                .size_full()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(relative(0.5))
                        .ml(px(-1.25))
                        .w(px(2.5))
                        .h(relative(0.5))
                        .bg(bar_color),
                )
                .child(
                    div()
                        .absolute()
                        .top(relative(0.5))
                        .mt(px(-1.25))
                        .left(relative(0.5))
                        .ml(px(-1.25))
                        .w(px(7.5))
                        .h(px(2.5))
                        .rounded_bl_xs()
                        .rounded_r_full()
                        .bg(endpoint_color),
                )
                .into_any_element()
        }
    };

    let selector = format!("review-gutter-marker-{side_tag}-{}", pos.line());
    let trigger = Button::new(ElementId::Name(
        format!("review-gutter-btn:{}:{side_tag}:{}", pos.path(), pos.line()).into(),
    ))
    .debug_selector(move || selector.clone())
    .ghost()
    .p_0()
    .size(row_height)
    .rounded_xs()
    .child(marker_visual);

    let on_toggle_popover = overlay_ctx.on_toggle_popover.clone();
    let pos_for_open = pos.clone();
    let pos_for_content = pos.clone();
    let ctx_for_content = Rc::clone(overlay_ctx);
    let annotations_for_content: Vec<DiffAnnotationItem> = annotations.to_vec();
    let comments_for_content: Vec<ReviewAnnotationData> = comments.to_vec();
    let popover_id = ElementId::Name(
        format!(
            "review-gutter-popover:{}:{side_tag}:{}",
            pos.path(),
            pos.line()
        )
        .into(),
    );
    let compose_focus = (is_open && active_mode == Some(DiffPopoverMode::Compose))
        .then(|| {
            overlay_ctx
                .composer
                .as_ref()
                .map(|c| c.comment_input.read(cx).focus_handle(cx))
        })
        .flatten();
    let active_mode_for_content = active_mode;

    let mut popover = Popover::new(popover_id)
        .anchor(Anchor::TopLeft)
        .offset(px(6.0))
        .arrow(true)
        .overlay_closable(true)
        .open(is_open)
        .on_open_change(move |open, window, cx| {
            on_toggle_popover(pos_for_open.clone(), *open, window, cx);
        })
        .trigger(trigger);
    if let Some(handle) = compose_focus {
        popover = popover.track_focus(&handle);
    }
    popover
        .content(move |_, _, cx| {
            let colors = cx.theme().colors;
            if active_mode_for_content == Some(DiffPopoverMode::Compose)
                && let Some(composer) = ctx_for_content.composer.as_ref()
            {
                return render_review_compose_popover_body(
                    &pos_for_content,
                    composer,
                    &ctx_for_content,
                    colors,
                    cx,
                );
            }
            render_review_view_popover_body(
                &pos_for_content,
                &annotations_for_content,
                &comments_for_content,
                &ctx_for_content,
                colors,
                cx,
            )
        })
        .into_any_element()
}

fn render_review_view_popover_body(
    pos: &DiffLinePosition,
    annotations: &[DiffAnnotationItem],
    comments: &[ReviewAnnotationData],
    overlay_ctx: &Rc<ReviewOverlayContext>,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let mono_font = cx.theme().mono_font_family.clone();
    let on_begin_line = overlay_ctx.on_begin_line_comment.clone();
    let on_toggle_popover = overlay_ctx.on_toggle_popover.clone();
    let pos_for_add = pos.clone();
    let pos_for_close = pos.clone();
    let header_range = diff_popover_header_label(pos, annotations);
    let header_range_tooltip = header_range.clone();

    div()
        .debug_selector(|| "review-popover-content".into())
        .w(rems(22.0))
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .id("review-popover-header-range")
                        .debug_selector(|| "review-popover-header-range".into())
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .hoverable_tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(header_range_tooltip.clone())
                                .build(window, cx)
                        })
                        .child(header_range),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("review-popover-add-here")
                                .debug_selector(|| "review-popover-add-here".into())
                                .xsmall()
                                .secondary()
                                .icon(Icon::new(AssetIconName::Plus).size_3())
                                .label(rust_i18n::t!("popover.comment_add").into_owned())
                                .on_click(move |_, window, cx| {
                                    on_begin_line(pos_for_add.clone(), window, cx);
                                }),
                        )
                        .child(
                            Button::new("review-popover-close")
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(AssetIconName::Close).size_3())
                                .on_click(move |_, window, cx| {
                                    on_toggle_popover(pos_for_close.clone(), false, window, cx);
                                }),
                        ),
                ),
        )
        .child(
            div()
                .id("review-popover-comments-scroll")
                .max_h(rems(16.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1p5()
                .children(comments.iter().map(|item| {
                    let accent = if item.resolved {
                        colors.muted_foreground
                    } else {
                        review_severity_color(item.severity, colors)
                    };
                    let range_label = if item.end_line > item.line {
                        format!("L{}–L{}", item.line, item.end_line)
                    } else {
                        format!("L{}", item.line)
                    };
                    let id_copy = item.id.clone();
                    let id_resolve = item.id.clone();
                    let id_edit = item.id.clone();
                    let id_delete = item.id.clone();
                    let on_copy = overlay_ctx.on_copy.clone();
                    let on_resolve = overlay_ctx.on_toggle_resolved.clone();
                    let on_edit = overlay_ctx.on_edit.clone();
                    let on_delete = overlay_ctx.on_delete.clone();
                    let resolve_tip = if item.resolved {
                        rust_i18n::t!("inspector.comment_unresolve").into_owned()
                    } else {
                        rust_i18n::t!("inspector.comment_resolve").into_owned()
                    };

                    div()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(accent.opacity(0.4))
                        .bg(colors
                            .sidebar
                            .opacity(if item.resolved { 0.45 } else { 0.85 }))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Tag::new()
                                        .small()
                                        .text_color(accent)
                                        .child(severity_label(item.severity)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(category_label(item.category)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(mono_font.clone())
                                        .text_color(colors.muted_foreground)
                                        .child(range_label),
                                )
                                .child(div().flex_1())
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("review-popover-copy:{}", item.id).into(),
                                    ))
                                    .debug_selector({
                                        let id = item.id.clone();
                                        move || format!("review-popover-copy-{id}")
                                    })
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(AssetIconName::Copy).size_3())
                                    .tooltip(rust_i18n::t!("inspector.comment_copy").into_owned())
                                    .on_click(
                                        move |_, window, cx| {
                                            on_copy(id_copy.clone(), window, cx);
                                        },
                                    ),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("review-popover-resolve:{}", item.id).into(),
                                    ))
                                    .debug_selector({
                                        let id = item.id.clone();
                                        move || format!("review-popover-resolve-{id}")
                                    })
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(AssetIconName::Check).size_3())
                                    .tooltip(resolve_tip)
                                    .on_click(
                                        move |_, window, cx| {
                                            on_resolve(id_resolve.clone(), window, cx);
                                        },
                                    ),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("review-popover-edit:{}", item.id).into(),
                                    ))
                                    .debug_selector({
                                        let id = item.id.clone();
                                        move || format!("review-popover-edit-{id}")
                                    })
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(AssetIconName::Pencil).size_3())
                                    .tooltip(rust_i18n::t!("inspector.comment_edit").into_owned())
                                    .on_click(
                                        move |_, window, cx| {
                                            on_edit(id_edit.clone(), window, cx);
                                        },
                                    ),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("review-popover-delete:{}", item.id).into(),
                                    ))
                                    .debug_selector({
                                        let id = item.id.clone();
                                        move || format!("review-popover-delete-{id}")
                                    })
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(AssetIconName::Trash).size_3())
                                    .tooltip(rust_i18n::t!("inspector.comment_delete").into_owned())
                                    .on_click(
                                        move |_, window, cx| {
                                            on_delete(id_delete.clone(), window, cx);
                                        },
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(if item.resolved {
                                    colors.muted_foreground
                                } else {
                                    colors.foreground
                                })
                                .whitespace_normal()
                                .child(item.body.clone()),
                        )
                        .into_any_element()
                })),
        )
        .into_any_element()
}

fn render_review_compose_popover_body(
    pos: &DiffLinePosition,
    composer: &ReviewPopoverComposerData,
    overlay_ctx: &Rc<ReviewOverlayContext>,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let mono_font = cx.theme().mono_font_family.clone();
    let on_cancel_top = overlay_ctx.on_cancel_comment.clone();
    let on_cancel_btn = overlay_ctx.on_cancel_comment.clone();
    let on_save = overlay_ctx.on_save_comment.clone();
    let on_begin_line = overlay_ctx.on_begin_line_comment.clone();
    let pos_for_add = pos.clone();
    let save_label = if composer.is_editing {
        rust_i18n::t!("popover.comment_update").into_owned()
    } else {
        rust_i18n::t!("popover.comment_add").into_owned()
    };

    let target_label_tooltip = composer.target_label.clone();
    let editing_id = composer.editing_comment_id.clone();
    let is_resolved = composer.resolved;
    let resolve_tip = if is_resolved {
        rust_i18n::t!("inspector.comment_unresolve").into_owned()
    } else {
        rust_i18n::t!("inspector.comment_resolve").into_owned()
    };
    let has_siblings = !composer.sibling_comments.is_empty();

    div()
        .debug_selector(|| "review-popover-content".into())
        .w(rems(22.0))
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .id("review-popover-compose-target")
                        .debug_selector(|| "review-popover-compose-target".into())
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .hoverable_tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(target_label_tooltip.clone())
                                .build(window, cx)
                        })
                        .child(composer.target_label.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .when_some(editing_id.clone(), |row, id| {
                            let id_copy = id.clone();
                            let id_resolve = id.clone();
                            let id_delete = id.clone();
                            let on_copy = overlay_ctx.on_copy.clone();
                            let on_resolve = overlay_ctx.on_toggle_resolved.clone();
                            let on_delete = overlay_ctx.on_delete.clone();
                            row.child(
                                Button::new(ElementId::Name(
                                    format!("review-popover-copy:{id}").into(),
                                ))
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("review-popover-copy-{id}")
                                })
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(AssetIconName::Copy).size_3())
                                .tooltip(rust_i18n::t!("inspector.comment_copy").into_owned())
                                .on_click(move |_, window, cx| {
                                    on_copy(id_copy.clone(), window, cx);
                                }),
                            )
                            .child(
                                Button::new(ElementId::Name(
                                    format!("review-popover-resolve:{id}").into(),
                                ))
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("review-popover-resolve-{id}")
                                })
                                .xsmall()
                                .when(is_resolved, |b| b.secondary())
                                .when(!is_resolved, |b| b.ghost())
                                .selected(is_resolved)
                                .icon(Icon::new(AssetIconName::Check).size_3())
                                .tooltip(resolve_tip)
                                .on_click(move |_, window, cx| {
                                    on_resolve(id_resolve.clone(), window, cx);
                                }),
                            )
                            .child(
                                Button::new(ElementId::Name(
                                    format!("review-popover-delete:{id}").into(),
                                ))
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("review-popover-delete-{id}")
                                })
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(AssetIconName::Trash).size_3())
                                .tooltip(rust_i18n::t!("inspector.comment_delete").into_owned())
                                .on_click(move |_, window, cx| {
                                    on_delete(id_delete.clone(), window, cx);
                                }),
                            )
                        })
                        .child(
                            Button::new("review-popover-compose-close")
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(AssetIconName::Close).size_3())
                                .on_click(move |_, window, cx| on_cancel_top(window, cx)),
                        ),
                ),
        )
        .when(has_siblings, |col| {
            col.child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_1()
                    .children(composer.sibling_comments.iter().enumerate().map(
                        |(ix, item)| {
                            let active = editing_id.as_deref() == Some(item.id.as_str());
                            let accent = if item.resolved {
                                colors.muted_foreground
                            } else {
                                review_severity_color(item.severity, colors)
                            };
                            let id_for_edit = item.id.clone();
                            let on_edit = overlay_ctx.on_edit.clone();
                            Button::new(ElementId::Name(
                                format!("review-popover-switch:{}", item.id).into(),
                            ))
                            .xsmall()
                            .when(active, |b| b.secondary())
                            .when(!active, |b| b.ghost())
                            .selected(active)
                            .on_click(move |_, window, cx| {
                                on_edit(id_for_edit.clone(), window, cx);
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(div().size(px(6.0)).rounded_full().bg(accent))
                                    .child(format!("#{}", ix + 1)),
                            )
                        },
                    ))
                    .child(
                        Button::new("review-popover-add-here")
                            .debug_selector(|| "review-popover-add-here".into())
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(AssetIconName::Plus).size_3())
                            .label(rust_i18n::t!("popover.comment_add").into_owned())
                            .on_click(move |_, window, cx| {
                                on_begin_line(pos_for_add.clone(), window, cx);
                            }),
                    ),
            )
        })
        .child({
            let append_label = rust_i18n::t!("popover.append_snippet").into_owned();
            let on_start_append = overlay_ctx.on_start_append_snippet.clone();
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_1()
                .children(composer.snippets.iter().enumerate().map(|(idx, snippet)| {
                    let jump_path = snippet.path.clone();
                    let jump_side = snippet.side;
                    let jump_line = snippet.start_line;
                    let on_jump = overlay_ctx.on_jump_snippet.clone();
                    let is_primary = snippet.is_primary;
                    let extra_ix = idx.saturating_sub(1);
                    let on_remove = overlay_ctx.on_remove_snippet.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.secondary.opacity(0.6))
                        .child(
                            Button::new(ElementId::Name(
                                format!("review-popover-snippet-jump:{idx}").into(),
                            ))
                            .xsmall()
                            .ghost()
                            .p_0()
                            .h(px(16.0))
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(mono_font.clone())
                                    .text_color(colors.foreground)
                                    .child(snippet.label.clone()),
                            )
                            .on_click(move |_, window, cx| {
                                on_jump(jump_path.clone(), jump_side, jump_line, window, cx);
                            }),
                        )
                        .when(!is_primary, |chip| {
                            chip.child(
                                Button::new(ElementId::Name(
                                    format!("review-popover-snippet-remove:{extra_ix}").into(),
                                ))
                                .debug_selector(move || {
                                    format!("review-popover-snippet-remove-{extra_ix}")
                                })
                                .xsmall()
                                .ghost()
                                .p_0()
                                .size(px(14.0))
                                .icon(Icon::new(AssetIconName::X).size_2p5())
                                .on_click(move |_, window, cx| {
                                    on_remove(extra_ix, window, cx);
                                }),
                            )
                        })
                }))
                .child(
                    Button::new("review-popover-append-snippet")
                        .debug_selector(|| "review-popover-append-snippet".into())
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(AssetIconName::Plus).size_3())
                        .label(append_label)
                        .on_click(move |_, window, cx| on_start_append(window, cx)),
                )
        })
        .child(div().flex().items_center().flex_wrap().gap_1().children(
            REVIEW_SEVERITIES.into_iter().map(|severity| {
                let on_set = overlay_ctx.on_set_severity.clone();
                let active = composer.severity == severity;
                let accent = review_severity_color(severity, colors);
                Button::new(ElementId::Name(
                    format!("review-popover-sev:{severity:?}").into(),
                ))
                .xsmall()
                .when(active, |b| b.secondary())
                .when(!active, |b| b.ghost())
                .selected(active)
                .on_click(move |_, window, cx| on_set(severity, window, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().size(px(6.0)).rounded_full().bg(accent))
                        .child(severity_label(severity)),
                )
            }),
        ))
        .child(div().flex().items_center().flex_wrap().gap_1().children(
            REVIEW_CATEGORIES.into_iter().map(|category| {
                let on_set = overlay_ctx.on_set_category.clone();
                let active = composer.category == category;
                Button::new(ElementId::Name(
                    format!("review-popover-cat:{category:?}").into(),
                ))
                .xsmall()
                .when(active, |b| b.secondary())
                .when(!active, |b| b.ghost())
                .selected(active)
                .label(category_label(category))
                .on_click(move |_, window, cx| on_set(category, window, cx))
            }),
        ))
        .child(
            div()
                .id("review-popover-input")
                .debug_selector(|| "review-popover-input".into())
                .h(rems(4.5))
                .w_full()
                .child(
                    Textarea::new(&composer.comment_input)
                        .aria_label(rust_i18n::t!("popover.comment_label").into_owned())
                        .h_full()
                        .w_full(),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap_1p5()
                .when(!composer.is_editing, |row| {
                    row.child(
                        Button::new("review-popover-cancel")
                            .debug_selector(|| "review-popover-cancel".into())
                            .compact()
                            .ghost()
                            .label(rust_i18n::t!("popover.comment_cancel").into_owned())
                            .on_click(move |_, window, cx| on_cancel_btn(window, cx)),
                    )
                })
                .child(
                    Button::new("review-popover-save")
                        .debug_selector(|| "review-popover-save".into())
                        .compact()
                        .primary()
                        .label(save_label)
                        .on_click(move |_, window, cx| on_save(window, cx)),
                ),
        )
        .into_any_element()
}
