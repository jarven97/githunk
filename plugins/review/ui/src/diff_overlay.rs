use std::collections::HashMap;
use std::rc::Rc;

use githunk_plugin_review_api::{
    ActiveDiffPopover, DiffPopoverMode, ReviewAnnotationData, ReviewCategory, ReviewOverlayContext,
    ReviewPopoverComposerData, ReviewSeverity, review_severity_color, review_severity_rank,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{DiffDecoration, DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, Selectable as _, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, AnyElement, App, ElementId, Focusable, Hsla, Pixels, div, px, relative, rems,
};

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

/// Structural role of a review gutter marker cell within single- or multi-line spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffGutterMarkerKind {
    Anchor {
        count: usize,
        continues_above: bool,
        continues_below: bool,
    },
    RangeMiddle,
    RangeEnd,
}

/// Formats a normalized 1-based line or inclusive line range label (`L3` or `L2–L5`).
pub fn format_diff_line_range_label(start: usize, end: usize) -> String {
    let lo = start.min(end).max(1);
    let hi = start.max(end).max(lo);
    if hi > lo {
        format!("L{lo}–L{hi}")
    } else {
        format!("L{lo}")
    }
}

/// Builds line-range background decorations for the currently open popover only.
///
/// Resting state returns an empty vector so unhovered code stays visually quiet.
pub fn build_diff_decorations(
    data: &[ReviewAnnotationData],
    active_popover: Option<&ActiveDiffPopover>,
    pending_range: Option<&DiffLineRange>,
    pending_accent: Option<Hsla>,
    editing_annotation_id: Option<&str>,
    colors: ThemeColor,
) -> Vec<DiffDecoration> {
    let Some(active) = active_popover else {
        return Vec::new();
    };
    if active.mode == DiffPopoverMode::Compose {
        if let Some(edit_id) = editing_annotation_id {
            let ranges: Vec<DiffDecoration> = data
                .iter()
                .filter(|item| item.id == edit_id)
                .map(|item| {
                    let start = item.line.min(item.end_line).max(1);
                    let end = item.line.max(item.end_line).max(start);
                    let accent = if item.resolved {
                        colors.muted_foreground
                    } else {
                        pending_accent.unwrap_or_else(|| review_severity_color(item.severity, colors))
                    };
                    DiffDecoration::new(DiffLineRange::new(
                        item.path.clone(),
                        item.side,
                        start,
                        end,
                    ))
                    .with_background(accent.opacity(0.14))
                })
                .collect();
            if !ranges.is_empty() {
                return ranges;
            }
        }
        return pending_range
            .cloned()
            .map(|range| {
                let accent = pending_accent.unwrap_or(colors.info);
                DiffDecoration::new(range).with_background(accent.opacity(0.14))
            })
            .into_iter()
            .collect();
    }
    let anchor = &active.anchor;
    data.iter()
        .filter(|item| {
            let start = item.line.min(item.end_line).max(1);
            let end = item.line.max(item.end_line).max(start);
            item.path == anchor.path().as_str()
                && item.side == anchor.side()
                && anchor.line() >= start
                && anchor.line() <= end
        })
        .map(|item| {
            let start = item.line.min(item.end_line).max(1);
            let end = item.line.max(item.end_line).max(start);
            let accent = if item.resolved {
                colors.muted_foreground
            } else {
                review_severity_color(item.severity, colors)
            };
            DiffDecoration::new(DiffLineRange::new(item.path.clone(), item.side, start, end))
                .with_background(accent.opacity(0.14))
        })
        .collect()
}

/// Projects review annotations onto sorted per-line marker positions and lookup groups.
pub fn build_diff_gutter_markers(
    data: &[ReviewAnnotationData],
    annotations_visible: bool,
    active_popover: Option<&ActiveDiffPopover>,
) -> (
    Vec<DiffLinePosition>,
    HashMap<DiffLinePosition, Vec<ReviewAnnotationData>>,
) {
    let mut groups: HashMap<DiffLinePosition, Vec<ReviewAnnotationData>> = HashMap::new();
    if annotations_visible {
        for item in data {
            let start = item.line.min(item.end_line).max(1);
            let end = item.line.max(item.end_line).max(start);
            for line in start..=end {
                let pos = DiffLinePosition::new(item.path.clone(), item.side, line);
                groups.entry(pos).or_default().push(item.clone());
            }
        }
    }
    if let Some(active) = active_popover {
        groups.entry(active.anchor.clone()).or_default();
    }
    let mut keys: Vec<DiffLinePosition> = groups.keys().cloned().collect();
    keys.sort_by(|a, b| {
        let side_rank = |side: DiffSide| match side {
            DiffSide::Original => 0u8,
            DiffSide::Modified => 1u8,
        };
        a.path()
            .as_str()
            .cmp(b.path().as_str())
            .then_with(|| side_rank(a.side()).cmp(&side_rank(b.side())))
            .then_with(|| a.line().cmp(&b.line()))
    });
    (keys, groups)
}

/// Classifies a gutter marker cell as an anchor, middle continuation, or range end.
pub fn classify_diff_gutter_marker(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    active_popover: Option<&ActiveDiffPopover>,
) -> DiffGutterMarkerKind {
    let line = pos.line();
    let continues_above = comments.iter().any(|c| c.line.min(c.end_line).max(1) < line);
    let continues_below = comments.iter().any(|c| {
        let start = c.line.min(c.end_line).max(1);
        let end = c.line.max(c.end_line).max(start);
        end > line
    });
    let is_compose_anchor = comments.is_empty()
        || active_popover
            .is_some_and(|active| &active.anchor == pos && active.mode == DiffPopoverMode::Compose);
    let has_starting_annotation = comments
        .iter()
        .any(|c| c.line.min(c.end_line).max(1) == line);

    if is_compose_anchor || has_starting_annotation {
        DiffGutterMarkerKind::Anchor {
            count: comments.len(),
            continues_above,
            continues_below,
        }
    } else if continues_below {
        DiffGutterMarkerKind::RangeMiddle
    } else {
        DiffGutterMarkerKind::RangeEnd
    }
}

/// Formats the header line label for a view popover (shared range or anchor line).
pub fn diff_popover_header_label(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
) -> String {
    if let Some(first) = comments.first() {
        let first_lo = first.line.min(first.end_line).max(1);
        let first_hi = first.line.max(first.end_line).max(first_lo);
        let all_same_range = comments.iter().all(|item| {
            let lo = item.line.min(item.end_line).max(1);
            let hi = item.line.max(item.end_line).max(lo);
            lo == first_lo && hi == first_hi
        });
        if all_same_range {
            return format_diff_line_range_label(first_lo, first_hi);
        }
    }
    format!("L{}", pos.line())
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

pub fn render_review_gutter_popover(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    active_popover: Option<&ActiveDiffPopover>,
    overlay_ctx: &Rc<ReviewOverlayContext>,
    row_height: Pixels,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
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

    let marker_kind = classify_diff_gutter_marker(pos, comments, active_popover);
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
    let header_range = diff_popover_header_label(pos, comments);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_item(id: &str, line: usize, end_line: usize, resolved: bool) -> ReviewAnnotationData {
        ReviewAnnotationData {
            id: id.to_string(),
            path: "src/app.rs".to_string(),
            side: DiffSide::Modified,
            line,
            end_line,
            severity: ReviewSeverity::Suggestion,
            category: ReviewCategory::General,
            resolved,
            body: format!("Annotation {id}"),
        }
    }

    #[test]
    fn gutter_markers_cover_every_line_and_aggregate_overlaps() {
        let data = vec![
            make_item("a", 2, 4, false),
            make_item("b", 3, 5, false),
            make_item("c", 3, 3, true),
        ];

        let (positions, groups) = build_diff_gutter_markers(&data, true, None);
        let lines: Vec<usize> = positions.iter().map(|p| p.line()).collect();
        assert_eq!(lines, vec![2, 3, 4, 5]);

        let l3 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3);
        assert_eq!(groups[&l3].len(), 3);
        let l2 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 2);
        assert_eq!(groups[&l2].len(), 1);
        let l4 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 4);
        assert_eq!(groups[&l4].len(), 2);

        // When hidden and no popover is open, no markers are produced.
        let (hidden_positions, hidden_groups) = build_diff_gutter_markers(&data, false, None);
        assert!(hidden_positions.is_empty());
        assert!(hidden_groups.is_empty());

        // An open compose popover on an unannotated line adds a marker anchor there.
        let compose_anchor = ActiveDiffPopover {
            anchor: DiffLinePosition::new("src/app.rs", DiffSide::Modified, 6),
            mode: DiffPopoverMode::Compose,
        };
        let (compose_positions, compose_groups) =
            build_diff_gutter_markers(&data, false, Some(&compose_anchor));
        assert_eq!(compose_positions, vec![compose_anchor.anchor.clone()]);
        assert!(compose_groups[&compose_anchor.anchor].is_empty());
    }

    #[test]
    fn gutter_marker_classification_anchors_start_lines_and_connects_continuations() {
        let pos = |line: usize| DiffLinePosition::new("src/app.rs", DiffSide::Modified, line);

        // 1. Single-line annotation renders a standalone anchor without vertical stems.
        let single = vec![make_item("s", 5, 5, false)];
        let (_, single_groups) = build_diff_gutter_markers(&single, true, None);
        assert_eq!(
            classify_diff_gutter_marker(&pos(5), &single_groups[&pos(5)], None),
            DiffGutterMarkerKind::Anchor {
                count: 1,
                continues_above: false,
                continues_below: false,
            }
        );

        // 2. Multi-line annotation (L10..=L13): anchor on L10, middle on L11-L12, end on L13.
        let multi = vec![make_item("m", 10, 13, false)];
        let (_, multi_groups) = build_diff_gutter_markers(&multi, true, None);
        assert_eq!(
            classify_diff_gutter_marker(&pos(10), &multi_groups[&pos(10)], None),
            DiffGutterMarkerKind::Anchor {
                count: 1,
                continues_above: false,
                continues_below: true,
            }
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(11), &multi_groups[&pos(11)], None),
            DiffGutterMarkerKind::RangeMiddle
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(12), &multi_groups[&pos(12)], None),
            DiffGutterMarkerKind::RangeMiddle
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(13), &multi_groups[&pos(13)], None),
            DiffGutterMarkerKind::RangeEnd
        );

        // 3. Overlapping multi-line annotations (L10..=L15 and L12..=L14).
        let overlap = vec![
            make_item("a", 10, 15, false),
            make_item("b", 12, 14, false),
        ];
        let (_, overlap_groups) = build_diff_gutter_markers(&overlap, true, None);
        assert_eq!(
            classify_diff_gutter_marker(&pos(10), &overlap_groups[&pos(10)], None),
            DiffGutterMarkerKind::Anchor {
                count: 1,
                continues_above: false,
                continues_below: true,
            }
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(11), &overlap_groups[&pos(11)], None),
            DiffGutterMarkerKind::RangeMiddle
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(12), &overlap_groups[&pos(12)], None),
            DiffGutterMarkerKind::Anchor {
                count: 2,
                continues_above: true,
                continues_below: true,
            }
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(13), &overlap_groups[&pos(13)], None),
            DiffGutterMarkerKind::RangeMiddle
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(14), &overlap_groups[&pos(14)], None),
            DiffGutterMarkerKind::RangeMiddle
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(15), &overlap_groups[&pos(15)], None),
            DiffGutterMarkerKind::RangeEnd
        );

        // 4. View popover keeps continuation as RangeMiddle; Compose promotes it to Anchor.
        let view_on_l11 = ActiveDiffPopover {
            anchor: pos(11),
            mode: DiffPopoverMode::View,
        };
        assert_eq!(
            classify_diff_gutter_marker(&pos(11), &multi_groups[&pos(11)], Some(&view_on_l11)),
            DiffGutterMarkerKind::RangeMiddle
        );

        let compose_on_l11 = ActiveDiffPopover {
            anchor: pos(11),
            mode: DiffPopoverMode::Compose,
        };
        assert_eq!(
            classify_diff_gutter_marker(&pos(11), &multi_groups[&pos(11)], Some(&compose_on_l11)),
            DiffGutterMarkerKind::Anchor {
                count: 1,
                continues_above: true,
                continues_below: true,
            }
        );

        let compose_on_empty = ActiveDiffPopover {
            anchor: pos(20),
            mode: DiffPopoverMode::Compose,
        };
        assert_eq!(
            classify_diff_gutter_marker(&pos(20), &[], Some(&compose_on_empty)),
            DiffGutterMarkerKind::Anchor {
                count: 0,
                continues_above: false,
                continues_below: false,
            }
        );
    }

    #[test]
    fn decorations_are_empty_at_rest_and_highlight_only_open_popover() {
        let colors = ThemeColor::default();
        let data = vec![make_item("a", 2, 4, false), make_item("b", 6, 6, false)];

        assert!(build_diff_decorations(&data, None, None, None, None, colors).is_empty());

        let active_view = ActiveDiffPopover {
            anchor: DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3),
            mode: DiffPopoverMode::View,
        };
        let decos = build_diff_decorations(&data, Some(&active_view), None, None, None, colors);
        assert_eq!(decos.len(), 1);
        assert_eq!(decos[0].range().start(), 2);
        assert_eq!(decos[0].range().end(), 4);
    }

    #[test]
    fn popover_header_label_formats_shared_range_or_clicked_line() {
        let pos_l3 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3);
        assert_eq!(
            diff_popover_header_label(&pos_l3, &[make_item("a", 2, 5, false)]),
            "L2–L5"
        );
        assert_eq!(
            diff_popover_header_label(
                &pos_l3,
                &[make_item("a", 2, 5, false), make_item("b", 2, 5, true)]
            ),
            "L2–L5"
        );
        assert_eq!(
            diff_popover_header_label(
                &pos_l3,
                &[make_item("a", 2, 5, false), make_item("b", 3, 4, false)]
            ),
            "L3"
        );
    }
}
