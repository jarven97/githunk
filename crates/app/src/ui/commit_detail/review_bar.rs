use std::rc::Rc;

use githunk_review_ledger::{ReviewCategory, ReviewSeverity, ReviewVerdict};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Selectable as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Window, div, relative, rems};

use crate::app::review::{category_label, severity_label, verdict_label};

pub(crate) type ReviewVerdictCallback = Rc<dyn Fn(ReviewVerdict, &mut App)>;
pub(crate) type ReviewSeverityCallback = Rc<dyn Fn(ReviewSeverity, &mut App)>;
pub(crate) type ReviewCategoryCallback = Rc<dyn Fn(ReviewCategory, &mut App)>;
pub(crate) type ReviewActionCallback = Rc<dyn Fn(&mut App)>;
pub(crate) type ReviewWindowActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct ReviewBarProps {
    pub(crate) collapsed: bool,
    pub(crate) verdict: ReviewVerdict,
    pub(crate) summary_input: Entity<TextareaState>,
    pub(crate) comment_input: Entity<TextareaState>,
    pub(crate) pending_label: Option<String>,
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
}

pub(crate) struct ReviewBarCallbacks {
    pub(crate) on_toggle_collapsed: ReviewActionCallback,
    pub(crate) on_set_verdict: ReviewVerdictCallback,
    pub(crate) on_set_severity: ReviewSeverityCallback,
    pub(crate) on_set_category: ReviewCategoryCallback,
    pub(crate) on_save_comment: ReviewWindowActionCallback,
    pub(crate) on_cancel_comment: ReviewActionCallback,
    pub(crate) on_toggle_bookmark: ReviewActionCallback,
    pub(crate) on_copy: ReviewActionCallback,
    pub(crate) on_save: ReviewWindowActionCallback,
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

pub(crate) fn render_review_bar(
    props: ReviewBarProps,
    callbacks: ReviewBarCallbacks,
    cx: &App,
) -> AnyElement {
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
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .when(!props.collapsed, |el| {
            el.border_b_1().border_color(colors.sidebar_border)
        })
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
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(colors.muted_foreground)
                .when(total_issues > 0, |row| {
                    row.child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_xs()
                            .bg(colors.info.opacity(0.14))
                            .text_color(colors.info)
                            .child(format!("{total_issues}")),
                    )
                })
                .child(progress_text),
        );

    if props.collapsed {
        return div()
            .debug_selector(|| "review-bar".into())
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(colors.sidebar)
            .text_color(colors.sidebar_foreground)
            .border_t_1()
            .border_color(colors.sidebar_border)
            .child(header)
            .into_any_element();
    }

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
        .min_h(rems(2.5))
        .w_full()
        .child(
            Textarea::new(&props.summary_input)
                .aria_label(crate::t!("review.summary_label").to_string())
                .h(relative(1.))
                .w_full(),
        );

    let composer = props.pending_label.as_ref().map(|label| {
        let severity_grid = div().w_full().grid().grid_cols(2).gap_1().children(
            SEVERITIES.into_iter().enumerate().map(|(index, severity)| {
                let selected = props.pending_severity == severity;
                let callback = callbacks.on_set_severity.clone();
                Button::new(format!("review-sev-{index}"))
                    .compact()
                    .w_full()
                    .label(severity_label(severity))
                    .selected(selected)
                    .on_click(move |_, _, cx| callback(severity, cx))
            }),
        );
        let category_grid = div().w_full().grid().grid_cols(3).gap_1().children(
            CATEGORIES.into_iter().enumerate().map(|(index, category)| {
                let selected = props.pending_category == category;
                let callback = callbacks.on_set_category.clone();
                Button::new(format!("review-cat-{index}"))
                    .compact()
                    .w_full()
                    .label(category_label(category))
                    .selected(selected)
                    .on_click(move |_, _, cx| callback(category, cx))
            }),
        );
        let on_cancel = callbacks.on_cancel_comment.clone();
        let on_save = callbacks.on_save_comment.clone();
        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(colors.info.opacity(0.4))
            .bg(colors.background.opacity(0.65))
            .child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .truncate()
                    .child(label.clone()),
            )
            .child(
                div()
                    .id("review-comment-input")
                    .h(rems(3.25))
                    .w_full()
                    .child(
                        Textarea::new(&props.comment_input)
                            .aria_label(crate::t!("review.comment_label").to_string())
                            .h_full()
                            .w_full(),
                    ),
            )
            .child(severity_grid)
            .child(category_grid)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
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
                            .label(crate::t!("review.comment_add").to_string())
                            .primary()
                            .on_click(move |_, window, cx| on_save(window, cx)),
                    ),
            )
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

    let on_copy = callbacks.on_copy.clone();
    let on_save = callbacks.on_save.clone();
    let footer = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_2()
        .when_some(bookmark, |row, bookmark| row.child(bookmark))
        .child(div().flex_1())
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
            Button::new("review-save")
                .compact()
                .label(crate::t!("review.save").to_string())
                .primary()
                .on_click(move |_, window, cx| on_save(window, cx)),
        );

    let context_row = props.context_label.clone().map(|label| {
        div()
            .flex_shrink_0()
            .text_xs()
            .text_color(colors.muted_foreground)
            .truncate()
            .child(label)
    });

    div()
        .debug_selector(|| "review-bar".into())
        .size_full()
        .min_h_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .border_t_1()
        .border_color(colors.sidebar_border)
        .child(header)
        .child(
            div()
                .id("review-bar-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_2()
                .px_3()
                .py_2()
                .children(context_row)
                .child(verdict_grid)
                .children(issues_row)
                .child(summary)
                .children(composer)
                .child(footer),
        )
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
