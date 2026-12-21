use std::rc::Rc;

use githunk_plugin_forge_api::{
    ForgeProvider, ForgeRepoRef, PullRequestSummary, ReviewDecision, SubmitReviewRequest,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{App, FontWeight, SharedString, Window, div, px};

use crate::accounts::{build_submit_review_request_from_comments, is_auth_recoverable_error};
use crate::{is_zh_locale, tr};

pub(crate) fn decision_label(decision: ReviewDecision) -> &'static str {
    match decision {
        ReviewDecision::Comment => tr("评论", "Comment"),
        ReviewDecision::Approve => tr("批准", "Approve"),
        ReviewDecision::RequestChanges => tr("请求修改", "Request Changes"),
    }
}

/// Validates user review inputs and constructs a [`SubmitReviewRequest`].
///
/// `Approve` allows an empty summary body, while `Comment` and `RequestChanges`
/// require non-empty review feedback so GitHub / GitLab APIs do not reject the
/// submission.
pub(crate) fn validate_and_build_push_review(
    decision: ReviewDecision,
    raw_body: &str,
) -> Result<SubmitReviewRequest, &'static str> {
    let trimmed = raw_body.trim();
    if trimmed.is_empty() && !matches!(decision, ReviewDecision::Approve) {
        return Err(tr(
            "提交评论或请求修改时，评审说明不能为空。",
            "Review comment cannot be empty for Comment or Request Changes.",
        ));
    }
    Ok(build_submit_review_request_from_comments(
        trimmed.to_owned(),
        decision,
        None,
        &[],
    ))
}

#[derive(Clone)]
struct PushReviewDialogState {
    decision: ReviewDecision,
    submitting: bool,
    error: Option<String>,
    error_needs_auth: bool,
}

impl Default for PushReviewDialogState {
    fn default() -> Self {
        Self {
            decision: ReviewDecision::Comment,
            submitting: false,
            error: None,
            error_needs_auth: false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::type_complexity)]
pub(crate) fn open_push_review_dialog(
    provider: Rc<dyn ForgeProvider>,
    repo: ForgeRepoRef,
    pr: PullRequestSummary,
    authenticated: bool,
    on_open_auth: Rc<dyn Fn(&mut Window, &mut App)>,
    on_submitted: Rc<dyn Fn(u64, ReviewDecision, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    let body_input = cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder(tr(
                "输入评审总结或修改建议（选择「批准」时可留空）...",
                "Enter review summary or feedback (optional when approving)...",
            ))
            .soft_wrap(true)
    });
    let state = cx.new(|_| PushReviewDialogState::default());

    window.defer(cx, move |window, cx| {
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let st = state.read(cx).clone();
            let pr_number = pr.number;

            let decision_buttons: Vec<_> = [
                (ReviewDecision::Comment, tr("评论 (Comment)", "Comment")),
                (ReviewDecision::Approve, tr("批准 (Approve)", "Approve")),
                (
                    ReviewDecision::RequestChanges,
                    tr("请求修改 (Request Changes)", "Request Changes"),
                ),
            ]
            .into_iter()
            .enumerate()
            .map(|(idx, (decision, label))| {
                let is_selected = st.decision == decision;
                let state_click = state.clone();
                let btn = Button::new(SharedString::from(format!("forge-review-decision-{idx}")))
                    .small()
                    .disabled(st.submitting)
                    .label(label)
                    .aria_selected(is_selected);
                let btn = if is_selected {
                    btn.primary()
                } else {
                    btn.secondary()
                };
                btn.on_click(move |_, window, cx| {
                    state_click.update(cx, |s, cx| {
                        s.decision = decision;
                        s.error = None;
                        cx.notify();
                    });
                    window.refresh();
                })
            })
            .collect();

            let mut body = div().flex().flex_col().gap(px(10.0)).child(
                div()
                    .p_2p5()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.muted.opacity(0.35))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(format!("#{} {}", pr.number, pr.title)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(repo.full_name())
                            .child(format!("{} → {}", pr.source_branch, pr.target_branch)),
                    ),
            );

            if !authenticated {
                let on_open_auth_banner = Rc::clone(&on_open_auth);
                body = body.child(
                    div()
                        .p_2p5()
                        .rounded_md()
                        .border_1()
                        .border_color(colors.warning.opacity(0.4))
                        .bg(colors.warning.opacity(0.12))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_xs()
                                .text_color(colors.foreground)
                                .child(tr(
                                    "当前未登录账号，提交评审需要先连接对应平台账号。",
                                    "Not signed in. Connect an account for this host to submit a review.",
                                )),
                        )
                        .child(
                            Button::new("forge-review-open-auth")
                                .primary()
                                .xsmall()
                                .icon(Icon::new(AssetIconName::Globe).size_3())
                                .label(tr("账号管理", "Accounts"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    (on_open_auth_banner)(window, cx);
                                }),
                        ),
                );
            }

            body = body
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(tr("评审结论", "Verdict")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1p5()
                                .children(decision_buttons),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(tr("评审说明", "Review Summary")),
                        )
                        .child(
                            div().h(px(140.0)).child(
                                Textarea::new(&body_input)
                                    .aria_label(tr("评审说明", "Review Summary")),
                            ),
                        ),
                );

            if let Some(err_msg) = st.error.clone() {
                let on_open_auth_err = Rc::clone(&on_open_auth);
                body = body.child(
                    div()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(colors.danger.opacity(0.35))
                        .bg(colors.danger.opacity(0.1))
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(div().text_xs().text_color(colors.danger).child(err_msg))
                        .when(st.error_needs_auth, |el| {
                            el.child(
                                Button::new("forge-review-error-auth")
                                    .secondary()
                                    .xsmall()
                                    .icon(Icon::new(AssetIconName::Globe).size_3())
                                    .label(tr("前往登录账号", "Sign In"))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        (on_open_auth_err)(window, cx);
                                    }),
                            )
                        }),
                );
            }

            let state_submit = state.clone();
            let body_input_submit = body_input.clone();
            let prov_submit = Rc::clone(&provider);
            let repo_submit = repo.clone();
            let on_submitted_cb = Rc::clone(&on_submitted);
            let decision_to_submit = st.decision;

            let submit_label = if st.submitting {
                tr("提交中...", "Submitting...")
            } else {
                tr("提交评审", "Submit Review")
            };

            let title = if is_zh_locale() {
                format!("提交评审 (Push Review) · #{pr_number}")
            } else {
                format!("Push Review · #{pr_number}")
            };

            dialog
                .width(px(520.0))
                .title(title)
                .child(body)
                .footer(
                    DialogFooter::new()
                        .child(
                            DialogClose::new()
                                .trigger(|b| b.label(tr("取消", "Cancel")).disabled(st.submitting)),
                        )
                        .child(
                            Button::new("forge-review-submit")
                                .primary()
                                .small()
                                .disabled(st.submitting || !authenticated)
                                .label(submit_label)
                                .on_click(move |_, window, cx| {
                                    let raw_body = body_input_submit.read(cx).value().to_string();
                                    let req = match validate_and_build_push_review(
                                        decision_to_submit,
                                        &raw_body,
                                    ) {
                                        Ok(req) => req,
                                        Err(msg) => {
                                            state_submit.update(cx, |s, cx| {
                                                s.error = Some(msg.to_owned());
                                                s.error_needs_auth = false;
                                                cx.notify();
                                            });
                                            window.refresh();
                                            return;
                                        }
                                    };

                                    state_submit.update(cx, |s, cx| {
                                        s.submitting = true;
                                        s.error = None;
                                        s.error_needs_auth = false;
                                        cx.notify();
                                    });
                                    window.refresh();

                                    let prov = Rc::clone(&prov_submit);
                                    let repo = repo_submit.clone();
                                    let state_done = state_submit.clone();
                                    let on_done = Rc::clone(&on_submitted_cb);
                                    window
                                        .spawn(cx, async move |cx| {
                                            let res =
                                                prov.submit_review(&repo, pr_number, req).await;
                                            let _ = cx.update(|window, cx| match res {
                                                Ok(()) => {
                                                    window.close_dialog(cx);
                                                    (on_done)(pr_number, decision_to_submit, cx);
                                                }
                                                Err(err) => {
                                                    state_done.update(cx, |s, cx| {
                                                        s.submitting = false;
                                                        s.error_needs_auth =
                                                            is_auth_recoverable_error(&err);
                                                        s.error = Some(err.to_string());
                                                        cx.notify();
                                                    });
                                                    window.refresh();
                                                }
                                            });
                                        })
                                        .detach();
                                }),
                        ),
                )
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_and_request_changes_require_non_empty_body() {
        assert!(validate_and_build_push_review(ReviewDecision::Comment, "   ").is_err());
        assert!(validate_and_build_push_review(ReviewDecision::RequestChanges, "\n\t ").is_err());
    }

    #[test]
    fn approve_allows_empty_body() {
        let req = validate_and_build_push_review(ReviewDecision::Approve, "   ")
            .expect("Approve should allow empty body");
        assert_eq!(req.decision, ReviewDecision::Approve);
        assert!(req.body.is_empty());
        assert!(req.inline_comments.is_empty());
    }

    #[test]
    fn valid_review_trims_body_and_preserves_decision() {
        let req = validate_and_build_push_review(
            ReviewDecision::RequestChanges,
            "  Please add unit tests for pagination.  ",
        )
        .expect("non-empty body should succeed");
        assert_eq!(req.decision, ReviewDecision::RequestChanges);
        assert_eq!(req.body, "Please add unit tests for pagination.");
    }

    #[test]
    fn decision_label_and_validation_error_follow_locale() {
        let _guard = crate::lock_locale_for_test();
        rust_i18n::set_locale("en");
        assert_eq!(decision_label(ReviewDecision::Approve), "Approve");
        assert_eq!(
            decision_label(ReviewDecision::RequestChanges),
            "Request Changes"
        );
        let en_err = validate_and_build_push_review(ReviewDecision::Comment, " ").unwrap_err();
        assert!(en_err.contains("cannot be empty"));

        rust_i18n::set_locale("zh-CN");
        assert_eq!(decision_label(ReviewDecision::Approve), "批准");
        let zh_err = validate_and_build_push_review(ReviewDecision::Comment, " ").unwrap_err();
        assert!(zh_err.contains("不能为空"));
    }
}
