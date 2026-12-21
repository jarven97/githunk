use std::collections::HashMap;
use std::rc::Rc;

use githunk_core::{ReviewCategory, ReviewSeverity};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{
    DiffDecoration, DiffGutterMarker, DiffLinePosition, DiffLineRange, DiffSide,
};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, Selectable as _, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ElementId, Focusable, Pixels, div, px, relative, rems};

use super::types::{ReviewAnnotationData, ReviewDiffLayer, ReviewPopoverComposerData};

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

fn review_severity_rank(severity: ReviewSeverity) -> u8 {
    match severity {
        ReviewSeverity::Blocker => 4,
        ReviewSeverity::Major => 3,
        ReviewSeverity::Suggestion => 2,
        ReviewSeverity::Note => 1,
    }
}

pub fn build_review_decorations(
    data: &[ReviewAnnotationData],
    active_popover: Option<&crate::app::review::ActiveReviewPopover>,
    composer: Option<&ReviewPopoverComposerData>,
    colors: ThemeColor,
) -> Vec<DiffDecoration> {
    let Some(active) = active_popover else {
        return Vec::new();
    };
    if active.mode == crate::app::review::ReviewPopoverMode::Compose {
        if let Some(c) = composer {
            if let Some(edit_id) = c.editing_comment_id.as_deref() {
                let accent = if c.resolved {
                    colors.muted_foreground
                } else {
                    review_severity_color(c.severity, colors)
                };
                let ranges: Vec<DiffDecoration> = data
                    .iter()
                    .filter(|item| item.id == edit_id)
                    .map(|item| {
                        let start = item.line.min(item.end_line).max(1);
                        let end = item.line.max(item.end_line).max(start);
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
            return c
                .pending_range
                .clone()
                .map(|range| DiffDecoration::new(range).with_background(colors.info.opacity(0.14)))
                .into_iter()
                .collect();
        }
        return Vec::new();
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

pub fn build_review_gutter_markers(
    data: &[ReviewAnnotationData],
    annotations_visible: bool,
    active_popover: Option<&crate::app::review::ActiveReviewPopover>,
) -> (
    Vec<DiffGutterMarker>,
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
    let markers = keys
        .into_iter()
        .map(|pos| {
            let count = groups.get(&pos).map(Vec::len).unwrap_or(0);
            let side_tag = match pos.side() {
                DiffSide::Original => "orig",
                DiffSide::Modified => "mod",
            };
            let id = ElementId::Name(
                format!("review-marker:{}:{side_tag}:{}", pos.path(), pos.line()).into(),
            );
            let label = if count > 0 {
                format!("L{} ({count})", pos.line())
            } else {
                format!("L{}", pos.line())
            };
            DiffGutterMarker::new(id, pos).with_label(label)
        })
        .collect();
    (markers, groups)
}

fn review_severity_color(severity: ReviewSeverity, colors: ThemeColor) -> gpui_kit::Hsla {
    match severity {
        ReviewSeverity::Blocker => colors.danger,
        ReviewSeverity::Major => colors.warning,
        ReviewSeverity::Suggestion => colors.info,
        ReviewSeverity::Note => colors.muted_foreground,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewGutterMarkerKind {
    Anchor {
        count: usize,
        continues_above: bool,
        continues_below: bool,
    },
    RangeMiddle,
    RangeEnd,
}

pub fn classify_review_gutter_marker(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    active_popover: Option<&crate::app::review::ActiveReviewPopover>,
) -> ReviewGutterMarkerKind {
    let line = pos.line();
    let continues_above = comments
        .iter()
        .any(|c| c.line.min(c.end_line).max(1) < line);
    let continues_below = comments.iter().any(|c| {
        let start = c.line.min(c.end_line).max(1);
        let end = c.line.max(c.end_line).max(start);
        end > line
    });
    let is_compose_anchor = comments.is_empty()
        || active_popover.is_some_and(|active| {
            &active.anchor == pos && active.mode == crate::app::review::ReviewPopoverMode::Compose
        });
    let has_starting_comment = comments
        .iter()
        .any(|c| c.line.min(c.end_line).max(1) == line);

    if is_compose_anchor || has_starting_comment {
        ReviewGutterMarkerKind::Anchor {
            count: comments.len(),
            continues_above,
            continues_below,
        }
    } else if continues_below {
        ReviewGutterMarkerKind::RangeMiddle
    } else {
        ReviewGutterMarkerKind::RangeEnd
    }
}

pub(super) fn render_review_gutter_popover(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    layer: &Rc<ReviewDiffLayer>,
    row_height: Pixels,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let side_tag = match pos.side() {
        DiffSide::Original => "orig",
        DiffSide::Modified => "mod",
    };
    let is_open = layer
        .active_popover
        .as_ref()
        .is_some_and(|active| &active.anchor == pos);
    let active_mode = layer.active_popover.as_ref().map(|active| active.mode);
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

    let marker_kind = classify_review_gutter_marker(pos, comments, layer.active_popover.as_ref());
    let bar_color = tint.opacity(if is_open { 0.95 } else { 0.55 });
    let marker_visual: AnyElement = match marker_kind {
        ReviewGutterMarkerKind::Anchor {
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
        ReviewGutterMarkerKind::RangeMiddle => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(div().w(px(2.5)).h_full().bg(bar_color))
            .into_any_element(),
        ReviewGutterMarkerKind::RangeEnd => {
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

    let on_toggle_popover = layer.on_toggle_popover.clone();
    let pos_for_open = pos.clone();
    let pos_for_content = pos.clone();
    let layer_for_content = Rc::clone(layer);
    let comments_for_content: Vec<ReviewAnnotationData> = comments.to_vec();
    let popover_id = ElementId::Name(
        format!(
            "review-gutter-popover:{}:{side_tag}:{}",
            pos.path(),
            pos.line()
        )
        .into(),
    );
    let compose_focus = (is_open
        && active_mode == Some(crate::app::review::ReviewPopoverMode::Compose))
    .then(|| {
        layer
            .composer
            .as_ref()
            .map(|c| c.comment_input.read(cx).focus_handle(cx))
    })
    .flatten();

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
            let show_compose = layer_for_content
                .active_popover
                .as_ref()
                .is_some_and(|active| {
                    active.mode == crate::app::review::ReviewPopoverMode::Compose
                });
            if show_compose && let Some(composer) = layer_for_content.composer.as_ref() {
                return render_review_compose_popover_body(
                    &pos_for_content,
                    composer,
                    &layer_for_content,
                    colors,
                );
            }
            render_review_view_popover_body(
                &pos_for_content,
                &comments_for_content,
                &layer_for_content,
                colors,
            )
        })
        .into_any_element()
}

pub fn review_view_popover_header_label(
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
            return crate::app::format_line_range_label(first_lo, first_hi);
        }
    }
    format!("L{}", pos.line())
}

fn render_review_view_popover_body(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    layer: &Rc<ReviewDiffLayer>,
    colors: ThemeColor,
) -> AnyElement {
    let on_begin_line = layer.on_begin_line_comment.clone();
    let on_toggle_popover = layer.on_toggle_popover.clone();
    let pos_for_add = pos.clone();
    let pos_for_close = pos.clone();
    let header_range = review_view_popover_header_label(pos, comments);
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
                        .tooltip(move |window, cx| {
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
                                .label(crate::t!("review.comment_add").to_string())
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
                    let on_copy = layer.on_copy.clone();
                    let on_resolve = layer.on_toggle_resolved.clone();
                    let on_edit = layer.on_edit.clone();
                    let on_delete = layer.on_delete.clone();
                    let resolve_tip = if item.resolved {
                        crate::t!("review.comment_unresolve").to_string()
                    } else {
                        crate::t!("review.comment_resolve").to_string()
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
                                        .child(crate::app::review::severity_label(item.severity)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(crate::app::review::category_label(item.category)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(crate::ui::MONO_FONT_FAMILY)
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
                                    .tooltip(crate::t!("review.comment_copy").to_string())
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
                                    .tooltip(crate::t!("review.comment_edit").to_string())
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
                                    .tooltip(crate::t!("review.comment_delete").to_string())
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
    layer: &Rc<ReviewDiffLayer>,
    colors: ThemeColor,
) -> AnyElement {
    let on_cancel_top = layer.on_cancel_comment.clone();
    let on_cancel_btn = layer.on_cancel_comment.clone();
    let on_save = layer.on_save_comment.clone();
    let on_begin_line = layer.on_begin_line_comment.clone();
    let pos_for_add = pos.clone();
    let save_label = if composer.is_editing {
        crate::t!("review.comment_update").to_string()
    } else {
        crate::t!("review.comment_add").to_string()
    };

    let target_label_tooltip = composer.target_label.clone();
    let editing_id = composer.editing_comment_id.clone();
    let is_resolved = composer.resolved;
    let resolve_tip = if is_resolved {
        crate::t!("review.comment_unresolve").to_string()
    } else {
        crate::t!("review.comment_resolve").to_string()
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
                        .tooltip(move |window, cx| {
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
                            let on_copy = layer.on_copy.clone();
                            let on_resolve = layer.on_toggle_resolved.clone();
                            let on_delete = layer.on_delete.clone();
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
                                .tooltip(crate::t!("review.comment_copy").to_string())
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
                                .tooltip(crate::t!("review.comment_delete").to_string())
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
                            let on_edit = layer.on_edit.clone();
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
                            .label(crate::t!("review.comment_add").to_string())
                            .on_click(move |_, window, cx| {
                                on_begin_line(pos_for_add.clone(), window, cx);
                            }),
                    ),
            )
        })
        .child({
            let is_zh = crate::i18n::current().to_ascii_lowercase().starts_with("zh");
            let append_label = if is_zh {
                "追加代码块"
            } else {
                "Add snippet"
            };
            let on_start_append = layer.on_start_append_snippet.clone();
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_1()
                .children(composer.snippets.iter().enumerate().map(|(idx, snippet)| {
                    let jump_path = snippet.path.clone();
                    let jump_side = snippet.side;
                    let jump_line = snippet.start_line;
                    let on_jump = layer.on_jump_snippet.clone();
                    let is_primary = snippet.is_primary;
                    let extra_ix = idx.saturating_sub(1);
                    let on_remove = layer.on_remove_snippet.clone();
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
                                    .font_family(crate::ui::MONO_FONT_FAMILY)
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
                let on_set = layer.on_set_severity.clone();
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
                        .child(crate::app::review::severity_label(severity)),
                )
            }),
        ))
        .child(div().flex().items_center().flex_wrap().gap_1().children(
            REVIEW_CATEGORIES.into_iter().map(|category| {
                let on_set = layer.on_set_category.clone();
                let active = composer.category == category;
                Button::new(ElementId::Name(
                    format!("review-popover-cat:{category:?}").into(),
                ))
                .xsmall()
                .when(active, |b| b.secondary())
                .when(!active, |b| b.ghost())
                .selected(active)
                .label(crate::app::review::category_label(category))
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
                        .aria_label(crate::t!("review.comment_label").to_string())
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
                            .label(crate::t!("review.comment_cancel").to_string())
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
