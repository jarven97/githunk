use crate::{ReviewBarCallbacks, ReviewBarProps, ReviewCommentFilter, ReviewInspectorRenderer};
use githunk_comment_ui::{
    ReviewFinishBodyProps, ReviewPanelHeaderProps, ReviewPanelStatChip, ReviewPanelTabsProps,
    ReviewVerdictOption, render_review_finish_body, render_review_panel_body,
    render_review_panel_header,
};
use githunk_plugin_review_api::{ReviewComment, ReviewVerdict};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Selectable as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Window, div};

pub(crate) struct PluginReviewInspectorRenderer;

impl ReviewInspectorRenderer for PluginReviewInspectorRenderer {
    fn render_pane_parts(
        &self,
        props: ReviewBarProps,
        callbacks: ReviewBarCallbacks,
        window: &mut Window,
        cx: &mut App,
    ) -> (AnyElement, AnyElement) {
        render_review_bar_pane_parts(props, callbacks, window, cx)
    }
}

fn verdict_label(verdict: ReviewVerdict) -> String {
    match verdict {
        ReviewVerdict::Approved => rust_i18n::t!("inspector.verdict_approved").into_owned(),
        ReviewVerdict::Commented => rust_i18n::t!("inspector.verdict_commented").into_owned(),
        ReviewVerdict::ChangesRequested => {
            rust_i18n::t!("inspector.verdict_changes_requested").into_owned()
        }
    }
}

pub fn render_review_bar_pane_parts(
    props: ReviewBarProps,
    callbacks: ReviewBarCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> (AnyElement, AnyElement) {
    let on_toggle = callbacks.on_toggle_collapsed.clone();
    let total_comments = props.total_comments;
    let unresolved_comments = props.unresolved_comments;

    let mut trailing_actions = Vec::new();
    if total_comments > 0 {
        let on_toggle_visible = callbacks.on_toggle_annotations_visible.clone();
        let visible = props.annotations_visible;
        trailing_actions.push(
            Button::new("review-toggle-annotations")
                .ghost()
                .icon(Icon::new(if visible {
                    AssetIconName::Eye
                } else {
                    AssetIconName::EyeOff
                }))
                .tooltip(if visible {
                    rust_i18n::t!("inspector.hide_annotations").into_owned()
                } else {
                    rust_i18n::t!("inspector.show_annotations").into_owned()
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    on_toggle_visible(cx);
                })
                .into_any_element(),
        );
    }

    let header = render_review_panel_header(
        ReviewPanelHeaderProps {
            id: "review-bar-header".into(),
            debug_selector: Some("review-bar-header"),
            title: rust_i18n::t!("inspector.verdict_label").into_owned().into(),
            collapsed: props.collapsed,
            total_count: total_comments,
            trailing_actions,
            on_toggle_collapsed: on_toggle,
        },
        cx,
    );

    let comments_tab_label = if total_comments > 0 {
        format!(
            "{} ({total_comments})",
            rust_i18n::t!("inspector.comments_tab")
        )
    } else {
        rust_i18n::t!("inspector.comments_tab").into_owned()
    };
    let show_finish = props.finish_tab_active;
    let inner_body: AnyElement = if show_finish {
        render_finish_tab(
            &props,
            &callbacks,
            total_comments,
            unresolved_comments,
            window,
            cx,
        )
    } else {
        render_comments_tab(&props, &callbacks, cx)
    };

    let body = render_review_panel_body(
        ReviewPanelTabsProps {
            id: "review-bar-tabs".into(),
            body_id: "review-bar-body".into(),
            body_debug_selector: Some("review-bar"),
            comments_label: comments_tab_label.into(),
            finish_label: rust_i18n::t!("inspector.finish_tab").into_owned().into(),
            finish_tab_active: show_finish,
            context_label: props.context_label.map(Into::into),
            on_set_finish_tab: callbacks.on_set_finish_tab.clone(),
        },
        inner_body,
        cx,
    );

    (header, body)
}

fn render_comments_tab(
    props: &ReviewBarProps,
    callbacks: &ReviewBarCallbacks,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;

    let filters = [
        (
            ReviewCommentFilter::All,
            "review-filter-all",
            rust_i18n::t!("inspector.filter_all").into_owned(),
        ),
        (
            ReviewCommentFilter::Unresolved,
            "review-filter-open",
            rust_i18n::t!("inspector.filter_unresolved").into_owned(),
        ),
        (
            ReviewCommentFilter::Resolved,
            "review-filter-resolved",
            rust_i18n::t!("inspector.filter_resolved").into_owned(),
        ),
    ];

    let filter_bar = (!props.comments.is_empty()).then(|| {
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .flex_wrap()
            .children(filters.into_iter().map(|(filter, id, label)| {
                let on_filter = callbacks.on_set_filter.clone();
                Button::new(id)
                    .ghost()
                    .selected(props.comment_filter == filter)
                    .label(label)
                    .on_click(move |_, _, cx| on_filter(filter, cx))
            }))
    });

    let filtered: Vec<&ReviewComment> = props
        .comments
        .iter()
        .filter(|comment| match props.comment_filter {
            ReviewCommentFilter::All => true,
            ReviewCommentFilter::Unresolved => !comment.resolved,
            ReviewCommentFilter::Resolved => comment.resolved,
        })
        .collect();

    let list_body: AnyElement = if filtered.is_empty() {
        div()
            .py_3()
            .text_color(colors.muted_foreground)
            .child(rust_i18n::t!("inspector.comments_empty").into_owned())
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .children(filtered.into_iter().map(|comment| {
                let dot_color = if comment.resolved {
                    colors.muted_foreground
                } else {
                    colors.primary
                };
                let line_label = githunk_core::format_optional_line_range_label(
                    comment.start_line,
                    comment.end_line,
                );
                let location = if line_label.is_empty() {
                    comment.path.clone()
                } else {
                    format!("{}:{line_label}", comment.path)
                };
                let comment_id_for_jump = comment.id.clone();
                let id_for_copy = comment.id.clone();
                let id_for_edit = comment.id.clone();
                let id_for_resolve = comment.id.clone();
                let id_for_delete = comment.id.clone();
                let on_jump = callbacks.on_jump_comment.clone();
                let on_copy = callbacks.on_copy_comment.clone();
                let on_edit = callbacks.on_edit_comment.clone();
                let on_resolve = callbacks.on_toggle_resolved.clone();
                let on_delete = callbacks.on_delete_comment.clone();
                let resolve_tip = if comment.resolved {
                    rust_i18n::t!("inspector.comment_unresolve").into_owned()
                } else {
                    rust_i18n::t!("inspector.comment_resolve").into_owned()
                };

                div()
                    .id(ElementId::Name(
                        format!("review-nav-comment:{}", comment.id).into(),
                    ))
                    .test_support()
                    .p_2()
                    .rounded_sm()
                    .border_1()
                    .border_color(colors.border.opacity(0.7))
                    .bg(colors
                        .background
                        .opacity(if comment.resolved { 0.35 } else { 0.65 }))
                    .hover(|s| s.bg(colors.list_hover.opacity(0.6)))
                    .on_click(move |_, window, cx| on_jump(comment_id_for_jump.clone(), window, cx))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .min_w_0()
                                    .child(
                                        div().size_2().rounded_full().flex_shrink_0().bg(dot_color),
                                    )
                                    .child(
                                        div()
                                            .text_color(colors.muted_foreground)
                                            .truncate()
                                            .child(location),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_0p5()
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("review-nav-copy:{}", comment.id).into(),
                                        ))
                                        .debug_selector({
                                            let id = comment.id.clone();
                                            move || format!("review-nav-copy-{id}")
                                        })
                                        .ghost()
                                        .icon(Icon::new(AssetIconName::Copy))
                                        .tooltip(
                                            rust_i18n::t!("inspector.comment_copy").into_owned(),
                                        )
                                        .on_click(
                                            move |_, _, cx| {
                                                cx.stop_propagation();
                                                on_copy(id_for_copy.clone(), cx);
                                            },
                                        ),
                                    )
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("review-nav-resolve:{}", comment.id).into(),
                                        ))
                                        .ghost()
                                        .icon(Icon::new(AssetIconName::Check))
                                        .tooltip(resolve_tip)
                                        .on_click(
                                            move |_, _, cx| {
                                                cx.stop_propagation();
                                                on_resolve(id_for_resolve.clone(), cx);
                                            },
                                        ),
                                    )
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("review-nav-edit:{}", comment.id).into(),
                                        ))
                                        .ghost()
                                        .icon(Icon::new(AssetIconName::Pencil))
                                        .tooltip(
                                            rust_i18n::t!("inspector.comment_edit").into_owned(),
                                        )
                                        .on_click(
                                            move |_, window, cx| {
                                                cx.stop_propagation();
                                                on_edit(id_for_edit.clone(), window, cx);
                                            },
                                        ),
                                    )
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("review-nav-del:{}", comment.id).into(),
                                        ))
                                        .ghost()
                                        .icon(Icon::new(AssetIconName::Trash))
                                        .tooltip(
                                            rust_i18n::t!("inspector.comment_delete").into_owned(),
                                        )
                                        .on_click(
                                            move |_, _, cx| {
                                                cx.stop_propagation();
                                                on_delete(id_for_delete.clone(), cx);
                                            },
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_color(if comment.resolved {
                                colors.muted_foreground
                            } else {
                                colors.foreground
                            })
                            .truncate()
                            .child(comment.body.trim().replace('\n', " ")),
                    )
            }))
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap_2()
        .children(filter_bar)
        .child(list_body)
        .into_any_element()
}

fn render_finish_tab(
    props: &ReviewBarProps,
    callbacks: &ReviewBarCallbacks,
    total_comments: usize,
    unresolved_comments: usize,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let verdicts = [
        ReviewVerdict::Approved,
        ReviewVerdict::Commented,
        ReviewVerdict::ChangesRequested,
    ]
    .into_iter()
    .map(|verdict| {
        let callback = callbacks.on_set_verdict.clone();
        ReviewVerdictOption {
            id: format!("review-verdict-{verdict:?}").into(),
            label: verdict_label(verdict).into(),
            selected: props.verdict == verdict,
            disabled: false,
            on_select: std::rc::Rc::new(move |cx| callback(verdict, cx)),
        }
    })
    .collect();

    let resolved_comments = total_comments.saturating_sub(unresolved_comments);
    let mut stats = Vec::new();
    if unresolved_comments > 0 {
        stats.push(ReviewPanelStatChip {
            count: unresolved_comments,
            color: colors.primary,
            label: rust_i18n::t!("inspector.filter_unresolved")
                .into_owned()
                .into(),
        });
    }
    if resolved_comments > 0 {
        stats.push(ReviewPanelStatChip {
            count: resolved_comments,
            color: colors.muted_foreground,
            label: rust_i18n::t!("inspector.filter_resolved")
                .into_owned()
                .into(),
        });
    }

    let bookmark = props.can_advance_bookmark.then(|| {
        let callback = callbacks.on_toggle_bookmark.clone();
        Button::new("review-bookmark-toggle")
            .label(
                props
                    .bookmark_label
                    .clone()
                    .unwrap_or_else(|| rust_i18n::t!("inspector.bookmark_toggle").into_owned()),
            )
            .selected(props.bookmark_advance)
            .on_click(move |_, _, cx| callback(cx))
    });

    let on_preview = callbacks.on_preview_markdown.clone();
    let on_copy = callbacks.on_copy.clone();
    let on_export = callbacks.on_export_markdown.clone();
    let on_export_multi = callbacks.on_export_multi_repo.clone();
    let on_save = callbacks.on_save.clone();
    let on_clear = callbacks.on_clear_draft.clone();
    let footer = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_1p5()
        .flex_wrap()
        .when_some(bookmark, |row, bookmark| row.child(bookmark))
        .child(div().flex_1())
        .when(props.has_content, |row| {
            row.child(
                Button::new("review-clear-draft")
                    .icon(Icon::new(AssetIconName::Trash))
                    .tooltip(rust_i18n::t!("inspector.clear_draft").into_owned())
                    .accessibility_label(rust_i18n::t!("inspector.clear_draft").into_owned())
                    .ghost()
                    .on_click(move |_, window, cx| on_clear(window, cx)),
            )
        })
        .child(
            Button::new("review-preview-md")
                .icon(Icon::new(AssetIconName::Eye))
                .tooltip(rust_i18n::t!("inspector.preview_markdown").into_owned())
                .accessibility_label(rust_i18n::t!("inspector.preview_markdown").into_owned())
                .ghost()
                .disabled(!props.has_content)
                .on_click(move |_, window, cx| on_preview(window, cx)),
        )
        .child(
            Button::new("review-copy")
                .icon(Icon::new(AssetIconName::Copy))
                .tooltip(rust_i18n::t!("inspector.copy_markdown").into_owned())
                .accessibility_label(rust_i18n::t!("inspector.copy_markdown").into_owned())
                .ghost()
                .disabled(!props.has_content)
                .on_click(move |_, _, cx| on_copy(cx)),
        )
        .child(
            Button::new("review-export-md")
                .icon(Icon::new(AssetIconName::Download))
                .tooltip(rust_i18n::t!("inspector.export_markdown").into_owned())
                .accessibility_label(rust_i18n::t!("inspector.export_markdown").into_owned())
                .ghost()
                .disabled(!props.has_content)
                .on_click(move |_, _, cx| on_export(cx)),
        )
        .child(
            Button::new("review-export-multi-repo")
                .icon(Icon::new(AssetIconName::Layers))
                .tooltip(rust_i18n::t!("inspector.multi_export_tooltip").into_owned())
                .accessibility_label(rust_i18n::t!("inspector.multi_export_tooltip").into_owned())
                .ghost()
                .on_click(move |_, window, cx| on_export_multi(window, cx)),
        )
        .child(
            Button::new("review-save")
                .label(rust_i18n::t!("inspector.save").into_owned())
                .primary()
                .on_click(move |_, window, cx| on_save(window, cx)),
        );

    render_review_finish_body(
        ReviewFinishBodyProps {
            composer_id_prefix: "review-summary-composer",
            input_debug_selector: Some("review-summary-input-box"),
            verdicts,
            stats,
            summary_input: &props.summary_input,
            extra_top: None,
            footer: footer.into_any_element(),
        },
        window,
        cx,
    )
}
