use std::rc::Rc;

use githunk_comment_ui::{
    CommentComposerCallbacks, CommentComposerLabels, CommentComposerProps,
    CommentMarkdownCallbacks, CommentMarkdownLabels, CommentMarkdownProps,
    DEFAULT_COMPOSER_MAX_ROWS, DEFAULT_COMPOSER_MIN_ROWS, render_comment_composer,
    render_comment_markdown,
};
use githunk_plugin_api::{DiffLinePosition, DiffSide};
use gpui_kit::assets::IconName as AssetIconName;

use crate::{
    ActiveDiffPopover, ReviewAnnotationData, ReviewOverlayContext, ReviewPopoverComposerData,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Icon, Selectable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, MouseButton, Pixels, Window, div, px, relative, rems};

use super::{DiffGutterMarkerKind, classify_diff_gutter_marker, diff_popover_header_label};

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
    let has_unresolved = comments.is_empty() || comments.iter().any(|c| !c.resolved);
    let tint = if has_unresolved {
        colors.primary
    } else {
        colors.muted_foreground
    };

    let marker_kind = classify_diff_gutter_marker(pos, comments, active_popover);
    let bar_color = tint.opacity(if is_open { 0.9 } else { 0.45 });
    let selector = format!("review-gutter-marker-{side_tag}-{}", pos.line());

    match marker_kind {
        DiffGutterMarkerKind::BracketTop => div()
            .debug_selector(move || selector.clone())
            .relative()
            .w_full()
            .h(row_height)
            .child(
                div()
                    .absolute()
                    .left(px(9.0))
                    .top(relative(0.5))
                    .bottom_0()
                    .w(px(2.0))
                    .bg(bar_color),
            )
            .child(
                div()
                    .absolute()
                    .left(px(9.0))
                    .top(relative(0.5))
                    .right(px(2.0))
                    .h(px(2.0))
                    .bg(bar_color),
            )
            .into_any_element(),
        DiffGutterMarkerKind::BracketMiddle => div()
            .debug_selector(move || selector.clone())
            .relative()
            .w_full()
            .h(row_height)
            .child(
                div()
                    .absolute()
                    .left(px(9.0))
                    .top_0()
                    .bottom_0()
                    .w(px(2.0))
                    .bg(bar_color),
            )
            .into_any_element(),
        DiffGutterMarkerKind::BracketBottom => div()
            .debug_selector(move || selector.clone())
            .relative()
            .w_full()
            .h(row_height)
            .child(
                div()
                    .absolute()
                    .left(px(9.0))
                    .top_0()
                    .h(relative(0.5))
                    .w(px(2.0))
                    .bg(bar_color),
            )
            .child(
                div()
                    .absolute()
                    .left(px(9.0))
                    .top(relative(0.5))
                    .right(px(2.0))
                    .h(px(2.0))
                    .bg(bar_color),
            )
            .into_any_element(),
        DiffGutterMarkerKind::SingleAnchor { count } => render_comment_bubble_anchor(
            pos,
            count,
            false,
            false,
            false,
            false,
            is_open,
            has_unresolved,
            tint,
            bar_color,
            side_tag,
            selector,
            overlay_ctx,
            row_height,
            colors,
        ),
        DiffGutterMarkerKind::BracketAnchor {
            count,
            continues_above,
            continues_below,
            cap_top,
            cap_bottom,
        } => render_comment_bubble_anchor(
            pos,
            count,
            continues_above,
            continues_below,
            cap_top,
            cap_bottom,
            is_open,
            has_unresolved,
            tint,
            bar_color,
            side_tag,
            selector,
            overlay_ctx,
            row_height,
            colors,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_comment_bubble_anchor(
    pos: &DiffLinePosition,
    count: usize,
    continues_above: bool,
    continues_below: bool,
    cap_top: bool,
    cap_bottom: bool,
    is_open: bool,
    has_unresolved: bool,
    tint: gpui_kit::Hsla,
    bar_color: gpui_kit::Hsla,
    side_tag: &'static str,
    selector: String,
    overlay_ctx: &Rc<ReviewOverlayContext>,
    row_height: Pixels,
    colors: ThemeColor,
) -> AnyElement {
    let on_toggle_popover = overlay_ctx.on_toggle_popover.clone();
    let pos_for_open = pos.clone();
    let badge_bg = if has_unresolved {
        colors.primary
    } else {
        colors.muted_foreground
    };
    div()
        .relative()
        .w_full()
        .h(row_height)
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when(continues_above, |el| {
            el.child(
                div()
                    .absolute()
                    .left(px(9.0))
                    .top_0()
                    .h(relative(0.5))
                    .w(px(2.0))
                    .bg(bar_color),
            )
        })
        .when(continues_below, |el| {
            el.child(
                div()
                    .absolute()
                    .left(px(9.0))
                    .top(relative(0.5))
                    .bottom_0()
                    .w(px(2.0))
                    .bg(bar_color),
            )
        })
        .when(cap_top, |el| {
            el.child(
                div()
                    .absolute()
                    .left(px(9.0))
                    .top(px(2.0))
                    .right(px(2.0))
                    .h(px(2.0))
                    .bg(bar_color),
            )
        })
        .when(cap_bottom, |el| {
            el.child(
                div()
                    .absolute()
                    .left(px(9.0))
                    .bottom(px(2.0))
                    .right(px(2.0))
                    .h(px(2.0))
                    .bg(bar_color),
            )
        })
        .child(
            Button::new(ElementId::Name(
                format!("review-gutter-btn:{}:{side_tag}:{}", pos.path(), pos.line()).into(),
            ))
            .debug_selector(move || selector.clone())
            .ghost()
            .p_0()
            .size(px(16.0))
            .rounded_full()
            .bg(colors.popover)
            .border_1()
            .border_color(tint.opacity(if is_open { 1.0 } else { 0.65 }))
            .accessibility_label(rust_i18n::t!("popover.comment_label").into_owned())
            .tooltip(rust_i18n::t!("popover.comment_label").into_owned())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| {
                on_toggle_popover(pos_for_open.clone(), !is_open, window, cx);
            })
            .child(
                Icon::new(AssetIconName::MessageSquare)
                    .size(px(9.0))
                    .text_color(tint),
            ),
        )
        .when(count > 1, |el| {
            el.child(
                div()
                    .absolute()
                    .right(px(0.0))
                    .top(px(0.0))
                    .px(px(2.5))
                    .rounded_full()
                    .bg(badge_bg)
                    .text_color(colors.primary_foreground)
                    .text_size(px(8.0))
                    .line_height(px(10.0))
                    .child(count.to_string()),
            )
        })
        .into_any_element()
}

pub(super) fn render_review_view_popover_body(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    overlay_ctx: &Rc<ReviewOverlayContext>,
    colors: ThemeColor,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mono_font = cx.theme().mono_font_family.clone();
    let on_begin_line = overlay_ctx.on_begin_line_comment.clone();
    let on_toggle_popover = overlay_ctx.on_toggle_popover.clone();
    let pos_for_add = pos.clone();
    let pos_for_close = pos.clone();
    let header_range = diff_popover_header_label(pos, comments);
    let header_range_tooltip = header_range.clone();
    let md_labels = CommentMarkdownLabels::default();

    let mut cards = Vec::with_capacity(comments.len());
    for item in comments {
        let accent = if item.resolved {
            colors.muted_foreground
        } else {
            colors.primary
        };
        let range_label = githunk_core::format_line_range_label(item.line, item.end_line);
        let id_copy = item.id.clone();
        let id_resolve = item.id.clone();
        let id_edit = item.id.clone();
        let id_delete = item.id.clone();
        let id_apply = item.id.clone();
        let on_copy = overlay_ctx.on_copy.clone();
        let on_resolve = overlay_ctx.on_toggle_resolved.clone();
        let on_edit = overlay_ctx.on_edit.clone();
        let on_delete = overlay_ctx.on_delete.clone();
        let on_apply = overlay_ctx
            .on_apply_suggestion
            .clone()
            .filter(|_| overlay_ctx.can_apply_suggestion && !item.resolved);
        let resolve_tip = if item.resolved {
            rust_i18n::t!("inspector.comment_unresolve").into_owned()
        } else {
            rust_i18n::t!("inspector.comment_resolve").into_owned()
        };

        let md_callbacks = CommentMarkdownCallbacks {
            on_copy_suggestion: None,
            on_apply_suggestion: on_apply.map(|cb| {
                let id = id_apply;
                Rc::new(
                    move |replacement: String, window: &mut Window, cx: &mut App| {
                        cb(id.clone(), replacement, window, cx);
                    },
                ) as githunk_comment_ui::SuggestionActionCallback
            }),
        };
        let rendered_body = render_comment_markdown(
            CommentMarkdownProps {
                id_prefix: &format!("review-md:{}", item.id),
                body: &item.body,
                original_lines: &item.original_lines,
                mono_font: &mono_font,
                colors,
                labels: &md_labels,
                apply_disabled: item.resolved,
            },
            &md_callbacks,
            window,
            cx,
        );

        cards.push(
            div()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(accent.opacity(0.35))
                .bg(colors
                    .sidebar
                    .opacity(if item.resolved { 0.45 } else { 0.85 }))
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .font_family(mono_font.clone())
                                .text_color(colors.muted_foreground)
                                .child(range_label),
                        )
                        .when(item.resolved, |row| {
                            row.child(
                                div()
                                    .px_1p5()
                                    .py_px()
                                    .rounded_xs()
                                    .bg(colors.muted)
                                    .text_color(colors.muted_foreground)
                                    .child(rust_i18n::t!("inspector.filter_resolved").into_owned()),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            Button::new(ElementId::Name(
                                format!("review-popover-copy:{}", item.id).into(),
                            ))
                            .debug_selector({
                                let id = item.id.clone();
                                move || format!("review-popover-copy-{id}")
                            })
                            .ghost()
                            .icon(Icon::new(AssetIconName::Copy))
                            .tooltip(rust_i18n::t!("inspector.comment_copy").into_owned())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, window, cx| {
                                on_copy(id_copy.clone(), window, cx);
                            }),
                        )
                        .child(
                            Button::new(ElementId::Name(
                                format!("review-popover-resolve:{}", item.id).into(),
                            ))
                            .debug_selector({
                                let id = item.id.clone();
                                move || format!("review-popover-resolve-{id}")
                            })
                            .when(item.resolved, |b| b.secondary())
                            .when(!item.resolved, |b| b.ghost())
                            .selected(item.resolved)
                            .icon(Icon::new(AssetIconName::Check))
                            .tooltip(resolve_tip)
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, window, cx| {
                                on_resolve(id_resolve.clone(), window, cx);
                            }),
                        )
                        .child(
                            Button::new(ElementId::Name(
                                format!("review-popover-edit:{}", item.id).into(),
                            ))
                            .debug_selector({
                                let id = item.id.clone();
                                move || format!("review-popover-edit-{id}")
                            })
                            .ghost()
                            .icon(Icon::new(AssetIconName::Pencil))
                            .tooltip(rust_i18n::t!("inspector.comment_edit").into_owned())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, window, cx| {
                                on_edit(id_edit.clone(), window, cx);
                            }),
                        )
                        .child(
                            Button::new(ElementId::Name(
                                format!("review-popover-delete:{}", item.id).into(),
                            ))
                            .debug_selector({
                                let id = item.id.clone();
                                move || format!("review-popover-delete-{id}")
                            })
                            .ghost()
                            .icon(Icon::new(AssetIconName::Trash))
                            .tooltip(rust_i18n::t!("inspector.comment_delete").into_owned())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, window, cx| {
                                on_delete(id_delete.clone(), window, cx);
                            }),
                        ),
                )
                .child(rendered_body)
                .into_any_element(),
        );
    }

    div()
        .debug_selector(|| "review-popover-content".into())
        .w_full()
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
                                .secondary()
                                .icon(Icon::new(AssetIconName::Plus))
                                .label(rust_i18n::t!("popover.comment_add").into_owned())
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(move |_, window, cx| {
                                    on_begin_line(pos_for_add.clone(), window, cx);
                                }),
                        )
                        .child(
                            Button::new("review-popover-close")
                                .ghost()
                                .icon(Icon::new(AssetIconName::Close))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(move |_, window, cx| {
                                    on_toggle_popover(pos_for_close.clone(), false, window, cx);
                                }),
                        ),
                ),
        )
        .child(
            div()
                .id("review-popover-comments-scroll")
                .max_h(rems(20.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1p5()
                .children(cards),
        )
        .into_any_element()
}

pub(super) fn render_review_compose_popover_body(
    pos: &DiffLinePosition,
    composer: &ReviewPopoverComposerData,
    overlay_ctx: &Rc<ReviewOverlayContext>,
    colors: ThemeColor,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mono_font = cx.theme().mono_font_family.clone();
    let on_cancel_top = overlay_ctx.on_cancel_comment.clone();
    let on_cancel_composer = overlay_ctx.on_cancel_comment.clone();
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
    let suggestion_source =
        (!composer.original_lines.is_empty()).then(|| composer.original_lines.join("\n"));

    let labels = CommentComposerLabels {
        submit: save_label.into(),
        cancel: rust_i18n::t!("popover.comment_cancel").into_owned().into(),
        ..Default::default()
    };

    let composer_el = render_comment_composer(
        CommentComposerProps {
            id_prefix: "review-popover-composer",
            input: &composer.comment_input,
            suggestion_source: suggestion_source.as_deref(),
            original_lines: &composer.original_lines,
            mono_font: &mono_font,
            colors,
            labels: &labels,
            submit_disabled: false,
            min_rows: DEFAULT_COMPOSER_MIN_ROWS,
            max_rows: DEFAULT_COMPOSER_MAX_ROWS,
            embedded: true,
            input_debug_selector: Some("review-popover-input"),
            submit_debug_selector: Some("review-popover-save"),
            cancel_debug_selector: Some("review-popover-cancel"),
            autocomplete: None,
        },
        &CommentComposerCallbacks {
            on_submit: Some(on_save),
            on_cancel: Some(on_cancel_composer),
            preview_transform: None,
        },
        window,
        cx,
    );

    div()
        .debug_selector(|| "review-popover-content".into())
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .min_w_0()
                .px_2p5()
                .py_1p5()
                .border_b_1()
                .border_color(colors.border)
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
                                .ghost()
                                .icon(Icon::new(AssetIconName::Copy))
                                .tooltip(rust_i18n::t!("inspector.comment_copy").into_owned())
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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
                                .when(is_resolved, |b| b.secondary())
                                .when(!is_resolved, |b| b.ghost())
                                .selected(is_resolved)
                                .icon(Icon::new(AssetIconName::Check))
                                .tooltip(resolve_tip)
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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
                                .ghost()
                                .icon(Icon::new(AssetIconName::Trash))
                                .tooltip(rust_i18n::t!("inspector.comment_delete").into_owned())
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(move |_, window, cx| {
                                    on_delete(id_delete.clone(), window, cx);
                                }),
                            )
                        })
                        .child(
                            Button::new("review-popover-compose-close")
                                .ghost()
                                .icon(Icon::new(AssetIconName::Close))
                                .on_click(move |_, window, cx| on_cancel_top(window, cx)),
                        ),
                ),
        )
        .when(has_siblings, |col| {
            col.child(
                div()
                    .px_2p5()
                    .py_1()
                    .border_b_1()
                    .border_color(colors.border)
                    .bg(colors.muted.opacity(0.2))
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_1()
                    .children(
                        composer
                            .sibling_comments
                            .iter()
                            .enumerate()
                            .map(|(ix, item)| {
                                let active = editing_id.as_deref() == Some(item.id.as_str());
                                let accent = if item.resolved {
                                    colors.muted_foreground
                                } else {
                                    colors.primary
                                };
                                let id_for_edit = item.id.clone();
                                let on_edit = overlay_ctx.on_edit.clone();
                                Button::new(ElementId::Name(
                                    format!("review-popover-switch:{}", item.id).into(),
                                ))
                                .when(active, |b| b.secondary())
                                .when(!active, |b| b.ghost())
                                .selected(active)
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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
                            }),
                    )
                    .child(
                        Button::new("review-popover-add-here")
                            .debug_selector(|| "review-popover-add-here".into())
                            .ghost()
                            .icon(Icon::new(AssetIconName::Plus))
                            .label(rust_i18n::t!("popover.comment_add").into_owned())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, window, cx| {
                                on_begin_line(pos_for_add.clone(), window, cx);
                            }),
                    ),
            )
        })
        .child(composer_el)
        .into_any_element()
}
