use githunk_plugin_review_api::{
    ReviewBarCallbacks, ReviewBarProps, ReviewComment, ReviewCommentFilter,
    ReviewInspectorRenderer, ReviewSeverity, ReviewVerdict,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, div, relative, rems};

pub(crate) struct PluginReviewInspectorRenderer;

impl ReviewInspectorRenderer for PluginReviewInspectorRenderer {
    fn render_pane_parts(
        &self,
        props: ReviewBarProps,
        callbacks: ReviewBarCallbacks,
        cx: &App,
    ) -> (AnyElement, AnyElement) {
        render_review_bar_pane_parts(props, callbacks, cx)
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
    cx: &App,
) -> (AnyElement, AnyElement) {
    let colors = cx.theme().colors;
    let on_toggle = callbacks.on_toggle_collapsed.clone();
    let total_issues = props.blockers + props.majors + props.suggestions + props.notes;

    let header = div()
        .id("review-bar-header")
        .debug_selector(|| "review-bar-header".into())
        .h_9()
        .w_full()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .cursor_pointer()
        .hover(|style| style.bg(colors.list_hover.opacity(0.45)))
        .on_click(move |_, _, cx| on_toggle(cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(
                    Icon::new(if props.collapsed {
                        AssetIconName::ChevronRight
                    } else {
                        AssetIconName::ChevronDown
                    })
                    .size_3p5()
                    .flex_none()
                    .text_color(colors.muted_foreground),
                )
                .child(
                    div()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .truncate()
                        .child(rust_i18n::t!("inspector.verdict_label").into_owned()),
                ),
        )
        .child({
            let on_toggle_visible = callbacks.on_toggle_annotations_visible.clone();
            let visible = props.annotations_visible;
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(colors.muted_foreground)
                .when(total_issues > 0, |row| {
                    row.child(
                        Button::new("review-toggle-annotations")
                            .xsmall()
                            .ghost()
                            .icon(
                                Icon::new(if visible {
                                    AssetIconName::Eye
                                } else {
                                    AssetIconName::EyeOff
                                })
                                .size_3p5(),
                            )
                            .tooltip(if visible {
                                rust_i18n::t!("inspector.hide_annotations").into_owned()
                            } else {
                                rust_i18n::t!("inspector.show_annotations").into_owned()
                            })
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                on_toggle_visible(cx);
                            }),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_xs()
                            .bg(colors.info.opacity(0.14))
                            .text_color(colors.info)
                            .child(format!("{total_issues}")),
                    )
                })
        })
        .into_any_element();

    let comments_tab_label = if total_issues > 0 {
        format!(
            "{} ({total_issues})",
            rust_i18n::t!("inspector.comments_tab")
        )
    } else {
        rust_i18n::t!("inspector.comments_tab").into_owned()
    };
    let show_finish = props.finish_tab_active;
    let on_tab = callbacks.on_set_finish_tab.clone();
    let tab_bar = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            TabBar::new("review-bar-tabs")
                .segmented()
                .small()
                .selected_index(usize::from(show_finish))
                .on_click(move |index, _, cx| on_tab(*index == 1, cx))
                .child(Tab::new().label(comments_tab_label))
                .child(Tab::new().label(rust_i18n::t!("inspector.finish_tab").into_owned())),
        )
        .when_some(props.context_label.clone(), |row, label| {
            row.child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .truncate()
                    .child(label),
            )
        });

    let inner_body: AnyElement = if show_finish {
        render_finish_tab(&props, &callbacks, total_issues, cx)
    } else {
        render_comments_tab(&props, &callbacks, cx)
    };

    let body = div()
        .id("review-bar-body")
        .debug_selector(|| "review-bar".into())
        .size_full()
        .min_h_0()
        .overflow_y_scroll()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .flex()
        .flex_col()
        .gap_2()
        .px_3()
        .py_2()
        .child(tab_bar)
        .child(inner_body)
        .into_any_element();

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
            ReviewCommentFilter::Blockers,
            "review-filter-blockers",
            rust_i18n::t!("inspector.filter_blockers").into_owned(),
        ),
        (
            ReviewCommentFilter::Majors,
            "review-filter-majors",
            rust_i18n::t!("inspector.filter_majors").into_owned(),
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
                    .xsmall()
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
            ReviewCommentFilter::Blockers => comment.severity == ReviewSeverity::Blocker,
            ReviewCommentFilter::Majors => comment.severity == ReviewSeverity::Major,
        })
        .collect();

    let list_body: AnyElement =
        if filtered.is_empty() {
            div()
                .py_3()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(rust_i18n::t!("inspector.comments_empty").into_owned())
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .children(filtered.into_iter().map(|comment| {
                    let sev_color = match comment.severity {
                        ReviewSeverity::Blocker => colors.danger,
                        ReviewSeverity::Major => colors.warning,
                        ReviewSeverity::Suggestion => colors.info,
                        ReviewSeverity::Note => colors.muted_foreground,
                    };
                    let line_label = match (comment.start_line, comment.end_line) {
                        (Some(s), Some(e)) if e > s => format!("L{s}–L{e}"),
                        (Some(s), _) => format!("L{s}"),
                        _ => String::new(),
                    };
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
                        .cursor_pointer()
                        .hover(|s| s.bg(colors.list_hover.opacity(0.6)))
                        .on_click(move |_, window, cx| {
                            on_jump(comment_id_for_jump.clone(), window, cx)
                        })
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
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .size_2()
                                                .rounded_full()
                                                .flex_shrink_0()
                                                .bg(sev_color),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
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
                                            .xsmall()
                                            .ghost()
                                            .icon(Icon::new(AssetIconName::Copy).size_3())
                                            .tooltip(
                                                rust_i18n::t!("inspector.comment_copy")
                                                    .into_owned(),
                                            )
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                on_copy(id_for_copy.clone(), cx);
                                            }),
                                        )
                                        .child(
                                            Button::new(ElementId::Name(
                                                format!("review-nav-resolve:{}", comment.id).into(),
                                            ))
                                            .xsmall()
                                            .ghost()
                                            .icon(Icon::new(AssetIconName::Check).size_3())
                                            .tooltip(resolve_tip)
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                on_resolve(id_for_resolve.clone(), cx);
                                            }),
                                        )
                                        .child(
                                            Button::new(ElementId::Name(
                                                format!("review-nav-edit:{}", comment.id).into(),
                                            ))
                                            .xsmall()
                                            .ghost()
                                            .icon(Icon::new(AssetIconName::Pencil).size_3())
                                            .tooltip(
                                                rust_i18n::t!("inspector.comment_edit")
                                                    .into_owned(),
                                            )
                                            .on_click(move |_, window, cx| {
                                                cx.stop_propagation();
                                                on_edit(id_for_edit.clone(), window, cx);
                                            }),
                                        )
                                        .child(
                                            Button::new(ElementId::Name(
                                                format!("review-nav-del:{}", comment.id).into(),
                                            ))
                                            .xsmall()
                                            .ghost()
                                            .icon(Icon::new(AssetIconName::Trash).size_3())
                                            .tooltip(
                                                rust_i18n::t!("inspector.comment_delete")
                                                    .into_owned(),
                                            )
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                on_delete(id_for_delete.clone(), cx);
                                            }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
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
    total_issues: usize,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;

    let verdict_grid = div()
        .flex_shrink_0()
        .w_full()
        .grid()
        .grid_cols(3)
        .gap_1()
        .children(
            [
                ReviewVerdict::Approved,
                ReviewVerdict::Commented,
                ReviewVerdict::ChangesRequested,
            ]
            .into_iter()
            .map(|verdict| {
                let selected = props.verdict == verdict;
                let callback = callbacks.on_set_verdict.clone();
                Button::new(format!("review-verdict-{verdict:?}"))
                    .compact()
                    .w_full()
                    .label(verdict_label(verdict))
                    .selected(selected)
                    .on_click(move |_, _, cx| callback(verdict, cx))
            }),
        );

    let active_issues = [
        (
            props.blockers,
            colors.danger,
            rust_i18n::t!("inspector.severity_blocker").into_owned(),
        ),
        (
            props.majors,
            colors.warning,
            rust_i18n::t!("inspector.severity_major").into_owned(),
        ),
        (
            props.suggestions,
            colors.info,
            rust_i18n::t!("inspector.severity_suggestion").into_owned(),
        ),
        (
            props.notes,
            colors.muted_foreground,
            rust_i18n::t!("inspector.severity_note").into_owned(),
        ),
    ];
    let issues_row = (total_issues > 0).then(|| {
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .text_xs()
            .text_color(colors.muted_foreground)
            .children(
                active_issues
                    .into_iter()
                    .filter(|(count, _, _)| *count > 0)
                    .map(|(count, color, label)| stat_chip(count, color, label)),
            )
    });

    let summary = div()
        .id("review-summary-input")
        .flex_1()
        .min_h(rems(3.25))
        .w_full()
        .child(
            Textarea::new(&props.summary_input)
                .aria_label(rust_i18n::t!("inspector.summary_label").into_owned())
                .h(relative(1.))
                .w_full(),
        );

    let bookmark = props.can_advance_bookmark.then(|| {
        let callback = callbacks.on_toggle_bookmark.clone();
        Button::new("review-bookmark-toggle")
            .compact()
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
    let footer = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_1p5()
        .flex_wrap()
        .when_some(bookmark, |row, bookmark| row.child(bookmark))
        .child(div().flex_1())
        .child(
            Button::new("review-preview-md")
                .compact()
                .icon(Icon::new(AssetIconName::Eye).size_3())
                .tooltip(rust_i18n::t!("inspector.preview_markdown").into_owned())
                .accessibility_label(rust_i18n::t!("inspector.preview_markdown").into_owned())
                .ghost()
                .disabled(!props.has_content)
                .on_click(move |_, window, cx| on_preview(window, cx)),
        )
        .child(
            Button::new("review-copy")
                .compact()
                .icon(Icon::new(AssetIconName::Copy).size_3())
                .tooltip(rust_i18n::t!("inspector.copy_markdown").into_owned())
                .accessibility_label(rust_i18n::t!("inspector.copy_markdown").into_owned())
                .ghost()
                .disabled(!props.has_content)
                .on_click(move |_, _, cx| on_copy(cx)),
        )
        .child(
            Button::new("review-export-md")
                .compact()
                .icon(Icon::new(AssetIconName::Download).size_3())
                .tooltip(rust_i18n::t!("inspector.export_markdown").into_owned())
                .accessibility_label(rust_i18n::t!("inspector.export_markdown").into_owned())
                .ghost()
                .disabled(!props.has_content)
                .on_click(move |_, _, cx| on_export(cx)),
        )
        .child(
            Button::new("review-export-multi-repo")
                .compact()
                .icon(Icon::new(AssetIconName::Layers).size_3())
                .tooltip(rust_i18n::t!("inspector.multi_export_tooltip").into_owned())
                .accessibility_label(rust_i18n::t!("inspector.multi_export_tooltip").into_owned())
                .ghost()
                .on_click(move |_, window, cx| on_export_multi(window, cx)),
        )
        .child(
            Button::new("review-save")
                .compact()
                .label(rust_i18n::t!("inspector.save").into_owned())
                .primary()
                .on_click(move |_, window, cx| on_save(window, cx)),
        );

    div()
        .flex_1()
        .flex()
        .flex_col()
        .gap_2()
        .child(verdict_grid)
        .children(issues_row)
        .child(summary)
        .child(footer)
        .into_any_element()
}

fn stat_chip(count: usize, color: gpui_kit::Hsla, label: String) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(div().text_color(color).child(format!("{count}")))
        .child(div().child(label))
        .into_any_element()
}
