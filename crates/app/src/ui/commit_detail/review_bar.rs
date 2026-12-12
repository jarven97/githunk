use std::rc::Rc;

use githunk_review_ledger::{ReviewCategory, ReviewComment, ReviewSeverity, ReviewVerdict};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _, DropdownButton};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Window, div, relative, rems};

use crate::app::review::{ReviewCommentFilter, category_label, severity_label, verdict_label};

pub(crate) type ReviewVerdictCallback = Rc<dyn Fn(ReviewVerdict, &mut App)>;
pub(crate) type ReviewSeverityCallback = Rc<dyn Fn(ReviewSeverity, &mut App)>;
pub(crate) type ReviewCategoryCallback = Rc<dyn Fn(ReviewCategory, &mut App)>;
pub(crate) type ReviewFilterCallback = Rc<dyn Fn(ReviewCommentFilter, &mut App)>;
pub(crate) type ReviewBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub(crate) type ReviewStringCallback = Rc<dyn Fn(String, &mut App)>;
pub(crate) type ReviewStringWindowCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub(crate) type ReviewActionCallback = Rc<dyn Fn(&mut App)>;
pub(crate) type ReviewWindowActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct ReviewBarProps {
    pub(crate) collapsed: bool,
    pub(crate) verdict: ReviewVerdict,
    pub(crate) summary_input: Entity<TextareaState>,
    pub(crate) comment_input: Entity<TextareaState>,
    pub(crate) pending_label: Option<String>,
    pub(crate) pending_in_popover: bool,
    pub(crate) add_target_label: Option<String>,
    pub(crate) pending_severity: ReviewSeverity,
    pub(crate) pending_category: ReviewCategory,
    pub(crate) blockers: usize,
    pub(crate) majors: usize,
    pub(crate) suggestions: usize,
    pub(crate) notes: usize,
    pub(crate) reviewed_files: u32,
    pub(crate) total_files: u32,
    pub(crate) can_advance_bookmark: bool,
    pub(crate) bookmark_advance: bool,
    pub(crate) bookmark_label: Option<String>,
    pub(crate) context_label: Option<String>,
    pub(crate) has_content: bool,
    pub(crate) is_editing_record: bool,
    pub(crate) update_existing_record: bool,
    pub(crate) is_editing_comment: bool,
    pub(crate) finish_tab_active: bool,
    pub(crate) comment_filter: ReviewCommentFilter,
    pub(crate) annotations_visible: bool,
    pub(crate) comments: Vec<ReviewComment>,
}

pub(crate) struct ReviewBarCallbacks {
    pub(crate) on_toggle_collapsed: ReviewActionCallback,
    pub(crate) on_set_finish_tab: ReviewBoolCallback,
    pub(crate) on_set_filter: ReviewFilterCallback,
    pub(crate) on_set_verdict: ReviewVerdictCallback,
    pub(crate) on_set_severity: ReviewSeverityCallback,
    pub(crate) on_set_category: ReviewCategoryCallback,
    pub(crate) on_save_comment: ReviewWindowActionCallback,
    pub(crate) on_cancel_comment: ReviewActionCallback,
    pub(crate) on_begin_comment: ReviewWindowActionCallback,
    pub(crate) on_jump_comment: ReviewStringWindowCallback,
    pub(crate) on_edit_comment: ReviewStringWindowCallback,
    pub(crate) on_toggle_resolved: ReviewStringCallback,
    pub(crate) on_delete_comment: ReviewStringCallback,
    pub(crate) on_toggle_bookmark: ReviewActionCallback,
    pub(crate) on_toggle_update_existing: ReviewActionCallback,
    pub(crate) on_preview_markdown: ReviewWindowActionCallback,
    pub(crate) on_copy: ReviewActionCallback,
    pub(crate) on_export_markdown: ReviewActionCallback,
    pub(crate) on_save: ReviewWindowActionCallback,
    pub(crate) on_toggle_annotations_visible: ReviewActionCallback,
}

const SEVERITIES: [ReviewSeverity; 4] = [
    ReviewSeverity::Blocker,
    ReviewSeverity::Major,
    ReviewSeverity::Suggestion,
    ReviewSeverity::Note,
];

const CATEGORIES: [ReviewCategory; 7] = [
    ReviewCategory::Bug,
    ReviewCategory::Security,
    ReviewCategory::Performance,
    ReviewCategory::Design,
    ReviewCategory::Style,
    ReviewCategory::Test,
    ReviewCategory::General,
];

pub(crate) fn render_review_bar_pane_parts(
    props: ReviewBarProps,
    callbacks: ReviewBarCallbacks,
    cx: &App,
) -> (AnyElement, AnyElement) {
    let colors = cx.theme().colors;
    let on_toggle = callbacks.on_toggle_collapsed.clone();
    let total_issues = props.blockers + props.majors + props.suggestions + props.notes;
    let progress_text = crate::t!(
        "review.progress",
        reviewed = props.reviewed_files,
        total = props.total_files
    )
    .to_string();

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
                        .child(crate::t!("review.verdict_label").to_string()),
                )
                .when(props.is_editing_record, |row| {
                    row.child(
                        Tag::info()
                            .small()
                            .child(crate::t!("review.restored_badge").to_string()),
                    )
                }),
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
                                crate::t!("review.hide_annotations").to_string()
                            } else {
                                crate::t!("review.show_annotations").to_string()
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
                .child(progress_text)
        })
        .into_any_element();

    let comments_tab_label = if total_issues > 0 {
        format!("{} ({total_issues})", crate::t!("review.comments_tab"))
    } else {
        crate::t!("review.comments_tab").to_string()
    };
    let show_finish = props.finish_tab_active && props.pending_label.is_none();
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
                .child(Tab::new().label(crate::t!("review.finish_tab").to_string())),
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

    let add_label = match props.add_target_label.as_deref() {
        Some(target) => format!("{} · {target}", crate::t!("review.comment_add")),
        None => crate::t!("review.comment_add").to_string(),
    };
    let on_begin_comment = callbacks.on_begin_comment.clone();
    let add_button = Button::new("review-bar-add-comment")
        .debug_selector(|| "review-bar-add-comment".into())
        .secondary()
        .compact()
        .w_full()
        .icon(Icon::new(AssetIconName::Plus).size_3())
        .label(add_label)
        .on_click(move |_, window, cx| on_begin_comment(window, cx));

    let composer = (!props.pending_in_popover)
        .then(|| props.pending_label.as_ref())
        .flatten()
        .map(|label| {
        let on_sev = callbacks.on_set_severity.clone();
        let sev_dropdown = DropdownButton::new("review-sev-dropdown")
            .outline()
            .xsmall()
            .button(
                Button::new("review-sev-btn")
                    .xsmall()
                    .label(severity_label(props.pending_severity)),
            )
            .dropdown_menu(move |menu, _, _| {
                SEVERITIES.into_iter().fold(menu, |menu, severity| {
                    let cb = on_sev.clone();
                    menu.item(
                        PopupMenuItem::new(severity_label(severity))
                            .on_click(move |_, _, cx| cb(severity, cx)),
                    )
                })
            });

        let on_cat = callbacks.on_set_category.clone();
        let cat_dropdown = DropdownButton::new("review-cat-dropdown")
            .outline()
            .xsmall()
            .button(
                Button::new("review-cat-btn")
                    .xsmall()
                    .label(category_label(props.pending_category)),
            )
            .dropdown_menu(move |menu, _, _| {
                CATEGORIES.into_iter().fold(menu, |menu, category| {
                    let cb = on_cat.clone();
                    menu.item(
                        PopupMenuItem::new(category_label(category))
                            .on_click(move |_, _, cx| cb(category, cx)),
                    )
                })
            });

        let on_cancel = callbacks.on_cancel_comment.clone();
        let on_save = callbacks.on_save_comment.clone();
        let save_label = if props.is_editing_comment {
            crate::t!("review.comment_update").to_string()
        } else {
            crate::t!("review.comment_add").to_string()
        };

        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(colors.info.opacity(0.45))
            .bg(colors.background.opacity(0.75))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .truncate()
                            .child(label.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(sev_dropdown)
                            .child(cat_dropdown),
                    ),
            )
            .child(
                div()
                    .id("review-comment-input")
                    .h(rems(3.5))
                    .w_full()
                    .child(
                        Textarea::new(&props.comment_input)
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
                    .child(
                        Button::new("review-comment-cancel")
                            .compact()
                            .label(crate::t!("review.comment_cancel").to_string())
                            .ghost()
                            .on_click(move |_, _, cx| on_cancel(cx)),
                    )
                    .child(
                        Button::new("review-comment-save")
                            .compact()
                            .label(save_label)
                            .primary()
                            .on_click(move |_, window, cx| on_save(window, cx)),
                    ),
            )
    });

    let filters = [
        (
            ReviewCommentFilter::All,
            "review-filter-all",
            crate::t!("review.filter.all").to_string(),
        ),
        (
            ReviewCommentFilter::Unresolved,
            "review-filter-open",
            crate::t!("review.filter.unresolved").to_string(),
        ),
        (
            ReviewCommentFilter::Blockers,
            "review-filter-blockers",
            crate::t!("review.filter.blockers").to_string(),
        ),
        (
            ReviewCommentFilter::Majors,
            "review-filter-majors",
            crate::t!("review.filter.majors").to_string(),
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

    let list_body: AnyElement = if filtered.is_empty() {
        div()
            .py_3()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(crate::t!("review.comments_empty").to_string())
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
                let id_for_edit = comment.id.clone();
                let id_for_resolve = comment.id.clone();
                let id_for_delete = comment.id.clone();
                let on_jump = callbacks.on_jump_comment.clone();
                let on_edit = callbacks.on_edit_comment.clone();
                let on_resolve = callbacks.on_toggle_resolved.clone();
                let on_delete = callbacks.on_delete_comment.clone();
                let resolve_tip = if comment.resolved {
                    crate::t!("review.comment_unresolve").to_string()
                } else {
                    crate::t!("review.comment_resolve").to_string()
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
                    .bg(colors.background.opacity(if comment.resolved { 0.35 } else { 0.65 }))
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
                                        .tooltip(crate::t!("review.comment_edit").to_string())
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
                                        .tooltip(crate::t!("review.comment_delete").to_string())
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
        .child(add_button)
        .children(composer)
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
            crate::t!("review.severity.blocker").to_string(),
        ),
        (
            props.majors,
            colors.warning,
            crate::t!("review.severity.major").to_string(),
        ),
        (
            props.suggestions,
            colors.info,
            crate::t!("review.severity.suggestion").to_string(),
        ),
        (
            props.notes,
            colors.muted_foreground,
            crate::t!("review.severity.note").to_string(),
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
                .aria_label(crate::t!("review.summary_label").to_string())
                .h(relative(1.))
                .w_full(),
        );

    let update_toggle = props.is_editing_record.then(|| {
        let on_toggle_update = callbacks.on_toggle_update_existing.clone();
        let label = if props.update_existing_record {
            crate::t!("review.update_existing").to_string()
        } else {
            crate::t!("review.save_as_new").to_string()
        };
        Button::new("review-update-existing-toggle")
            .compact()
            .label(label)
            .selected(props.update_existing_record)
            .on_click(move |_, _, cx| on_toggle_update(cx))
    });

    let bookmark = props.can_advance_bookmark.then(|| {
        let callback = callbacks.on_toggle_bookmark.clone();
        Button::new("review-bookmark-toggle")
            .compact()
            .label(
                props
                    .bookmark_label
                    .clone()
                    .unwrap_or_else(|| crate::t!("review.bookmark.toggle").to_string()),
            )
            .selected(props.bookmark_advance)
            .on_click(move |_, _, cx| callback(cx))
    });

    let on_preview = callbacks.on_preview_markdown.clone();
    let on_copy = callbacks.on_copy.clone();
    let on_export = callbacks.on_export_markdown.clone();
    let on_save = callbacks.on_save.clone();
    let footer = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_1p5()
        .flex_wrap()
        .when_some(bookmark, |row, bookmark| row.child(bookmark))
        .when_some(update_toggle, |row, toggle| row.child(toggle))
        .child(div().flex_1())
        .child(
            Button::new("review-preview-md")
                .compact()
                .icon(Icon::new(AssetIconName::Eye).size_3())
                .tooltip(crate::t!("review.preview_markdown").to_string())
                .accessibility_label(crate::t!("review.preview_markdown").to_string())
                .ghost()
                .disabled(!props.has_content)
                .on_click(move |_, window, cx| on_preview(window, cx)),
        )
        .child(
            Button::new("review-copy")
                .compact()
                .icon(Icon::new(AssetIconName::Copy).size_3())
                .tooltip(crate::t!("review.copy_markdown").to_string())
                .accessibility_label(crate::t!("review.copy_markdown").to_string())
                .ghost()
                .disabled(!props.has_content)
                .on_click(move |_, _, cx| on_copy(cx)),
        )
        .child(
            Button::new("review-export-md")
                .compact()
                .icon(Icon::new(AssetIconName::Download).size_3())
                .tooltip(crate::t!("review.export_markdown").to_string())
                .accessibility_label(crate::t!("review.export_markdown").to_string())
                .ghost()
                .disabled(!props.has_content)
                .on_click(move |_, _, cx| on_export(cx)),
        )
        .child(
            Button::new("review-save")
                .compact()
                .label(crate::t!("review.save").to_string())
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
