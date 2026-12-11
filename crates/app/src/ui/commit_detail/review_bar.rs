use std::rc::Rc;

use githunk_review_ledger::{ReviewCategory, ReviewSeverity, ReviewVerdict};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Window, div};

use crate::app::review::{category_label, severity_label, verdict_label};

pub(crate) type ReviewVerdictCallback = Rc<dyn Fn(ReviewVerdict, &mut App)>;
pub(crate) type ReviewSeverityCallback = Rc<dyn Fn(ReviewSeverity, &mut App)>;
pub(crate) type ReviewCategoryCallback = Rc<dyn Fn(ReviewCategory, &mut App)>;
pub(crate) type ReviewActionCallback = Rc<dyn Fn(&mut App)>;
pub(crate) type ReviewWindowActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct ReviewBarProps {
    pub(crate) verdict: ReviewVerdict,
    pub(crate) summary_input: Entity<InputState>,
    pub(crate) comment_input: Entity<InputState>,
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
    let verdict_row = div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(crate::t!("review.verdict_label").to_string()),
        )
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
                    .label(verdict_label(verdict))
                    .selected(selected)
                    .on_click(move |_, _, cx| callback(verdict, cx))
            }),
        );

    let stats_row = div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap_2()
        .text_xs()
        .text_color(colors.muted_foreground)
        .children([
            stat_chip(
                props.blockers,
                colors.danger,
                crate::t!("review.severity.blocker").to_string(),
            ),
            stat_chip(
                props.majors,
                colors.warning,
                crate::t!("review.severity.major").to_string(),
            ),
            stat_chip(
                props.suggestions,
                colors.info,
                crate::t!("review.severity.suggestion").to_string(),
            ),
            stat_chip(
                props.notes,
                colors.muted_foreground,
                crate::t!("review.severity.note").to_string(),
            ),
        ])
        .child(div().flex_1())
        .child(
            crate::t!(
                "review.progress",
                reviewed = props.reviewed_files,
                total = props.total_files
            )
            .to_string(),
        );

    let summary = div().flex_shrink_0().child(
        Input::new(&props.summary_input)
            .id("review-summary-input")
            .aria_label(crate::t!("review.summary_label").to_string())
            .small()
            .w_full(),
    );

    let composer = props.pending_label.as_ref().map(|label| {
        let severity_row = div().flex().items_center().flex_wrap().gap_1().children(
            SEVERITIES.into_iter().enumerate().map(|(index, severity)| {
                let selected = props.pending_severity == severity;
                let callback = callbacks.on_set_severity.clone();
                Button::new(format!("review-sev-{index}"))
                    .compact()
                    .label(severity_label(severity))
                    .selected(selected)
                    .on_click(move |_, _, cx| callback(severity, cx))
            }),
        );
        let category_row = div().flex().items_center().flex_wrap().gap_1().children(
            CATEGORIES.into_iter().enumerate().map(|(index, category)| {
                let selected = props.pending_category == category;
                let callback = callbacks.on_set_category.clone();
                Button::new(format!("review-cat-{index}"))
                    .compact()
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
            .gap_1()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(colors.info.opacity(0.4))
            .child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(label.clone()),
            )
            .child(
                Input::new(&props.comment_input)
                    .id("review-comment-input")
                    .aria_label(crate::t!("review.comment_label").to_string())
                    .small()
                    .w_full(),
            )
            .child(severity_row)
            .child(category_row)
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
        .flex()
        .items_center()
        .gap_2()
        .when_some(bookmark, |row, bookmark| row.child(bookmark))
        .child(div().flex_1())
        .child(
            Button::new("review-copy")
                .compact()
                .label(crate::t!("review.copy_markdown").to_string())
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
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(label)
    });

    div()
        .flex_shrink_0()
        .border_b_1()
        .border_color(colors.sidebar_border)
        .p_2()
        .flex()
        .flex_col()
        .gap_2()
        .children(context_row)
        .child(verdict_row)
        .child(stats_row)
        .child(summary)
        .children(composer)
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
