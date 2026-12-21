use crate::accounts::ci_badge_label;
use crate::review_dialog::{decision_label, open_push_review_dialog};
use crate::{is_zh_locale, tr};
use githunk_plugin_forge_api::{ForgeProvider, ForgeRepoRef, branch_name_for_issue};
use gpui_kit::base::{Disableable as _, SelectableText, TestSupportExt as _};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    App, ClipboardItem, Context, FontWeight, InteractiveText, SharedString, StyledText, Window, div,
    px,
};
use std::cell::Cell;
use std::rc::Rc;

use super::actions::{render_mergeable_badge, render_state_badge, render_state_icon};
use super::search_query::{ParsedForgeQuery, matches_issue_query, matches_pr_query};
use super::*;

fn selectable_text_block(id: String, text: String) -> SelectableText {
    SelectableText::new(SharedString::from(id), text).in_paint_order()
}

impl ForgeSidebarPanelView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_body(
        &self,
        prefix: &str,
        provider: &Rc<dyn ForgeProvider>,
        repo: &ForgeRepoRef,
        item_count: usize,
        matched_count: usize,
        search_query: &str,
        parsed_query: &ParsedForgeQuery,
        colors: &gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        if self.creating {
            let mut form = div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_2()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    Input::new(&self.title_input).aria_label(tr("标题", "Title")),
                );
            if self.mode == ForgeSidebarMode::PullRequests {
                form = form
                    .child(
                        Input::new(&self.source_input)
                            .aria_label(tr("源分支", "Source branch")),
                    )
                    .child(
                        Input::new(&self.target_input)
                            .aria_label(tr("目标分支", "Target branch")),
                    );
            }
            form.child(
                div().h(px(120.0)).child(
                    Textarea::new(&self.body_input).aria_label(tr("描述", "Description")),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-submit-create")))
                            .primary()
                            .small()
                            .disabled(self.loading)
                            .label(match self.mode {
                                ForgeSidebarMode::PullRequests => {
                                    tr("创建 PR / MR", "Create PR / MR")
                                }
                                ForgeSidebarMode::Issues => tr("创建 Issue", "Create Issue"),
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.submit_create(cx);
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-cancel-create")))
                            .ghost()
                            .small()
                            .label(tr("取消", "Cancel"))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.creating = false;
                                view.error = None;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
        } else if self.detail_loading
            || self.selected_pr_detail.is_some()
            || self.selected_issue_detail.is_some()
        {
            self.render_inline_detail_panel(prefix, provider, repo, colors, cx)
        } else if self.loading && item_count == 0 {
            div()
                .flex_1()
                .p_3()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(match self.mode {
                    ForgeSidebarMode::PullRequests => {
                        tr("正在加载 Pull Requests...", "Loading Pull Requests...")
                    }
                    ForgeSidebarMode::Issues => tr("正在加载 Issues...", "Loading Issues..."),
                })
                .into_any_element()
        } else if item_count == 0 {
            div()
                .flex_1()
                .p_3()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(match self.mode {
                    ForgeSidebarMode::PullRequests => tr("暂无 Pull Request", "No Pull Requests"),
                    ForgeSidebarMode::Issues => tr("暂无 Issue", "No Issues"),
                })
                .into_any_element()
        } else if matched_count == 0 && parsed_query.has_local_filters() {
            let query_preview = search_query.trim().to_owned();
            div()
                .flex_1()
                .p_3()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(if is_zh_locale() {
                            format!("未找到匹配 \"{query_preview}\" 的结果")
                        } else {
                            format!("No results matching \"{query_preview}\"")
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-empty-clear-search")))
                                .secondary()
                                .xsmall()
                                .label(tr("清除搜索", "Clear search"))
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.clear_search(window, cx);
                                })),
                        )
                        .when(self.has_more && !self.loading_more, |row| {
                            row.child(
                                Button::new(SharedString::from(format!(
                                    "{prefix}-empty-load-more"
                                )))
                                .ghost()
                                .xsmall()
                                .label(tr("加载更多", "Load More"))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.load_more(cx);
                                })),
                            )
                        }),
                )
                .into_any_element()
        } else {
            let host_api = self.host.clone();
            let list_hover = colors.list_hover;
            let mut list = div()
                .id(SharedString::from(format!("{prefix}-list-scroll")))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.list_scroll)
                .on_scroll(cx.listener(|view, _, _, cx| {
                    view.maybe_load_more_on_scroll(cx);
                }))
                .p_2()
                .flex()
                .flex_col()
                .gap_1p5();

            match self.mode {
                ForgeSidebarMode::PullRequests => {
                    for pr in self
                        .prs
                        .iter()
                        .filter(|pr| matches_pr_query(pr, parsed_query))
                    {
                        let number = pr.number;
                        let url = pr.url.clone();
                        let ci_label = ci_badge_label(pr.ci_state);
                        let host_open = host_api.clone();
                        let title_text = format!("#{} {}", pr.number, pr.title);
                        let title_len = title_text.len();
                        let clicked_title = Rc::new(Cell::new(false));
                        let clicked_title_card = Rc::clone(&clicked_title);
                        let state_icon = render_state_icon(
                            format!("{prefix}-pr-{number}-state"),
                            true,
                            pr.state,
                            pr.is_draft,
                            colors,
                        );
                        let author_chip = self.render_user_chip(
                            format!("{prefix}-pr-{number}-author"),
                            repo,
                            &pr.author,
                            px(16.0),
                            false,
                            colors,
                            cx,
                        );

                        list = list.child(
                            div()
                                .id(SharedString::from(format!("{prefix}-pr-card-{number}")))
                                .test_support()
                                .px_2()
                                .py_1p5()
                                .rounded_md()
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.background.opacity(0.4))
                                .cursor_pointer()
                                .hover(move |s| s.bg(list_hover))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    if clicked_title_card.replace(false) {
                                        return;
                                    }
                                    view.open_pr_detail(number, cx);
                                }))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_start()
                                        .gap_1p5()
                                        .child(div().mt(px(2.5)).flex_shrink_0().child(state_icon))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .text_sm()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(colors.foreground)
                                                .whitespace_normal()
                                                .child(
                                                    InteractiveText::new(
                                                        SharedString::from(format!(
                                                            "{prefix}-pr-{number}-title"
                                                        )),
                                                        StyledText::new(title_text),
                                                    )
                                                    .on_click(std::iter::once(0..title_len).collect(), move |_, _, _| {
                                                        clicked_title.set(true);
                                                        if let Some(host) = host_open.as_ref() {
                                                            let _ = host.open_url(&url);
                                                        }
                                                    }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .pl(px(20.0))
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(author_chip)
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_xs()
                                                .text_color(colors.muted_foreground)
                                                .child(format!(
                                                    "{} → {}",
                                                    pr.source_branch, pr.target_branch
                                                )),
                                        )
                                        .when_some(ci_label, |el, ci| {
                                            el.child(div().text_xs().child(ci))
                                        }),
                                ),
                        );
                    }
                }
                ForgeSidebarMode::Issues => {
                    for issue in self
                        .issues
                        .iter()
                        .filter(|issue| matches_issue_query(issue, parsed_query))
                    {
                        let number = issue.number;
                        let url = issue.url.clone();
                        let host_open = host_api.clone();
                        let title_text = format!("#{} {}", issue.number, issue.title);
                        let title_len = title_text.len();
                        let clicked_title = Rc::new(Cell::new(false));
                        let clicked_title_card = Rc::clone(&clicked_title);
                        let state_icon = render_state_icon(
                            format!("{prefix}-issue-{number}-state"),
                            false,
                            issue.state,
                            false,
                            colors,
                        );
                        let author_chip = self.render_user_chip(
                            format!("{prefix}-issue-{number}-author"),
                            repo,
                            &issue.author,
                            px(16.0),
                            false,
                            colors,
                            cx,
                        );

                        list = list.child(
                            div()
                                .id(SharedString::from(format!("{prefix}-issue-card-{number}")))
                                .test_support()
                                .px_2()
                                .py_1p5()
                                .rounded_md()
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.background.opacity(0.4))
                                .cursor_pointer()
                                .hover(move |s| s.bg(list_hover))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    if clicked_title_card.replace(false) {
                                        return;
                                    }
                                    view.open_issue_detail(number, cx);
                                }))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_start()
                                        .gap_1p5()
                                        .child(div().mt(px(2.5)).flex_shrink_0().child(state_icon))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .text_sm()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(colors.foreground)
                                                .whitespace_normal()
                                                .child(
                                                    InteractiveText::new(
                                                        SharedString::from(format!(
                                                            "{prefix}-issue-{number}-title"
                                                        )),
                                                        StyledText::new(title_text),
                                                    )
                                                    .on_click(std::iter::once(0..title_len).collect(), move |_, _, _| {
                                                        clicked_title.set(true);
                                                        if let Some(host) = host_open.as_ref() {
                                                            let _ = host.open_url(&url);
                                                        }
                                                    }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .pl(px(20.0))
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(author_chip),
                                ),
                        );
                    }
                }
            }

            if self.loading_more {
                list = list.child(
                    div()
                        .py_2()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(tr("正在加载更多...", "Loading more...")),
                );
            } else if self.has_more {
                list = list.child(
                    div().py_1().flex().items_center().justify_center().child(
                        Button::new(SharedString::from(format!("{prefix}-load-more")))
                            .ghost()
                            .xsmall()
                            .label(tr("加载更多", "Load More"))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.load_more(cx);
                            })),
                    ),
                );
            } else {
                list = list.child(
                    div()
                        .py_1p5()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(if is_zh_locale() {
                            format!("已加载全部 ({item_count})")
                        } else {
                            format!("All loaded ({item_count})")
                        }),
                );
            }

            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(list)
                .vertical_scrollbar(&self.list_scroll)
                .into_any_element()
        }
    }
}

impl ForgeSidebarPanelView {
    pub(super) fn render_inline_detail_panel(
        &self,
        prefix: &str,
        provider: &Rc<dyn ForgeProvider>,
        repo: &ForgeRepoRef,
        colors: &gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let back_btn = Button::new(SharedString::from(format!("{prefix}-detail-back")))
            .ghost()
            .xsmall()
            .label(tr("← 返回列表", "← Back"))
            .on_click(cx.listener(|view, _, _, cx| {
                view.close_detail(cx);
            }));

        if self.detail_loading {
            return div()
                .flex_1()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().flex().items_center().child(back_btn))
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(tr("正在加载详情...", "Loading details...")),
                )
                .into_any_element();
        }

        let host_api = self.host.clone();
        let mut content = div()
            .id(SharedString::from(format!("{prefix}-detail-scroll")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_2p5()
            .flex()
            .flex_col()
            .gap_2();

        if let Some(detail) = &self.selected_pr_detail {
            let number = detail.summary.number;
            let url = detail.summary.url.clone();
            let prov_rev = Rc::clone(provider);
            let repo_rev = repo.clone();
            let pr_for_review = detail.summary.clone();
            let header_row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_1()
                .child(back_btn)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-detail-review-pr")))
                                .ghost()
                                .xsmall()
                                .label("Push Review")
                                .tooltip(tr(
                                    "向远端 PR / MR 提交代码评审（评论 / 批准 / 请求修改）",
                                    "Submit a review (Comment / Approve / Request Changes) to this PR / MR",
                                ))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    let this_auth = cx.weak_entity();
                                    #[allow(clippy::type_complexity)]
                                    let on_open_auth: Rc<dyn Fn(&mut Window, &mut App)> =
                                        Rc::new(move |window, cx| {
                                            let _ = this_auth.update(cx, |v, cx| {
                                                v.open_auth(window, cx);
                                            });
                                        });
                                    let this_done = cx.weak_entity();
                                    #[allow(clippy::type_complexity)]
                                    let on_submitted: Rc<
                                        dyn Fn(
                                            u64,
                                            githunk_plugin_forge_api::ReviewDecision,
                                            &mut App,
                                        ),
                                    > = Rc::new(move |pr_num, decision, cx| {
                                        let _ = this_done.update(cx, |v, cx| {
                                            v.status = Some(if is_zh_locale() {
                                                format!(
                                                    "已向 #{pr_num} 提交评审（{}）",
                                                    decision_label(decision)
                                                )
                                            } else {
                                                format!(
                                                    "Submitted review to #{pr_num} ({})",
                                                    decision_label(decision)
                                                )
                                            });
                                            v.error = None;
                                            v.error_needs_auth = false;
                                            cx.notify();
                                        });
                                    });
                                    open_push_review_dialog(
                                        Rc::clone(&prov_rev),
                                        repo_rev.clone(),
                                        pr_for_review.clone(),
                                        view.authenticated,
                                        on_open_auth,
                                        on_submitted,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-detail-open-pr")))
                                .secondary()
                                .xsmall()
                                .label(tr("在浏览器打开", "Open in Browser"))
                                .on_click(move |_, _, _| {
                                    if let Some(host) = host_api.as_ref() {
                                        let _ = host.open_url(&url);
                                    }
                                }),
                        ),
                );
            let author_chip = self.render_user_chip(
                format!("{prefix}-detail-pr-{number}-author"),
                repo,
                &detail.summary.author,
                px(18.0),
                true,
                colors,
                cx,
            );
            let body_text = if detail.body.trim().is_empty() {
                tr("（无描述）", "(No description)").to_owned()
            } else {
                detail.body.clone()
            };
            content = content
                .child(header_row)
                .child(
                    div()
                        .cursor_text()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .whitespace_normal()
                        .child(selectable_text_block(
                            format!("{prefix}-detail-pr-{number}-title"),
                            format!("#{} {}", detail.summary.number, detail.summary.title),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(render_state_badge(
                            true,
                            detail.summary.state,
                            detail.summary.is_draft,
                            colors,
                        ))
                        .child(author_chip)
                        .child(div().cursor_text().child(selectable_text_block(
                            format!("{prefix}-detail-pr-{number}-branch"),
                            format!(
                                "{} → {}",
                                detail.summary.source_branch, detail.summary.target_branch
                            ),
                        )))
                        .when_some(detail.mergeable, |row, mergeable| {
                            row.child(render_mergeable_badge(mergeable, colors))
                        }),
                )
                .child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(colors.sidebar_border)
                        .bg(colors.background.opacity(0.45))
                        .cursor_text()
                        .text_sm()
                        .text_color(colors.foreground)
                        .whitespace_normal()
                        .child(selectable_text_block(
                            format!("{prefix}-detail-pr-{number}-body"),
                            body_text,
                        )),
                );
            if !detail.comments.is_empty() {
                content = content.child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.muted_foreground)
                        .child(if is_zh_locale() {
                            format!("评论 ({})", detail.comments.len())
                        } else {
                            format!("Comments ({})", detail.comments.len())
                        }),
                );
                for (idx, comment) in detail.comments.iter().enumerate() {
                    let comment_author = self.render_user_chip(
                        format!("{prefix}-detail-pr-{number}-comment-{idx}-author"),
                        repo,
                        &comment.author,
                        px(18.0),
                        true,
                        colors,
                        cx,
                    );
                    content = content.child(
                        div()
                            .p_2()
                            .rounded_sm()
                            .border_1()
                            .border_color(colors.sidebar_border)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(comment_author)
                            .child(
                                div()
                                    .cursor_text()
                                    .text_sm()
                                    .text_color(colors.foreground)
                                    .whitespace_normal()
                                    .child(selectable_text_block(
                                        format!("{prefix}-detail-pr-{number}-comment-{idx}-body"),
                                        comment.body.clone(),
                                    )),
                            ),
                    );
                }
            }
        } else if let Some(detail) = &self.selected_issue_detail {
            let number = detail.summary.number;
            let url = detail.summary.url.clone();
            let branch_cmd = format!(
                "git checkout -b {}",
                branch_name_for_issue(number, &detail.summary.title, "issue")
            );
            let header_row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_1()
                .child(back_btn)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new(SharedString::from(format!(
                                "{prefix}-detail-branch-issue"
                            )))
                            .ghost()
                            .xsmall()
                            .label("Copy Branch")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    branch_cmd.clone(),
                                ));
                                view.status = Some(if is_zh_locale() {
                                    format!("已复制 #{number} 分支命令")
                                } else {
                                    format!("Copied branch command for #{number}")
                                });
                                cx.notify();
                            })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-detail-open-issue")))
                                .secondary()
                                .xsmall()
                                .label(tr("在浏览器打开", "Open in Browser"))
                                .on_click(move |_, _, _| {
                                    if let Some(host) = host_api.as_ref() {
                                        let _ = host.open_url(&url);
                                    }
                                }),
                        ),
                );
            let author_chip = self.render_user_chip(
                format!("{prefix}-detail-issue-{number}-author"),
                repo,
                &detail.summary.author,
                px(18.0),
                true,
                colors,
                cx,
            );
            let body_text = if detail.body.trim().is_empty() {
                tr("（无描述）", "(No description)").to_owned()
            } else {
                detail.body.clone()
            };
            content = content
                .child(header_row)
                .child(
                    div()
                        .cursor_text()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .whitespace_normal()
                        .child(selectable_text_block(
                            format!("{prefix}-detail-issue-{number}-title"),
                            format!("#{} {}", detail.summary.number, detail.summary.title),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(render_state_badge(
                            false,
                            detail.summary.state,
                            false,
                            colors,
                        ))
                        .child(author_chip),
                )
                .child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(colors.sidebar_border)
                        .bg(colors.background.opacity(0.45))
                        .cursor_text()
                        .text_sm()
                        .text_color(colors.foreground)
                        .whitespace_normal()
                        .child(selectable_text_block(
                            format!("{prefix}-detail-issue-{number}-body"),
                            body_text,
                        )),
                );
            if !detail.comments.is_empty() {
                content = content.child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.muted_foreground)
                        .child(if is_zh_locale() {
                            format!("评论 ({})", detail.comments.len())
                        } else {
                            format!("Comments ({})", detail.comments.len())
                        }),
                );
                for (idx, comment) in detail.comments.iter().enumerate() {
                    let comment_author = self.render_user_chip(
                        format!("{prefix}-detail-issue-{number}-comment-{idx}-author"),
                        repo,
                        &comment.author,
                        px(18.0),
                        true,
                        colors,
                        cx,
                    );
                    content = content.child(
                        div()
                            .p_2()
                            .rounded_sm()
                            .border_1()
                            .border_color(colors.sidebar_border)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(comment_author)
                            .child(
                                div()
                                    .cursor_text()
                                    .text_sm()
                                    .text_color(colors.foreground)
                                    .whitespace_normal()
                                    .child(selectable_text_block(
                                        format!(
                                            "{prefix}-detail-issue-{number}-comment-{idx}-body"
                                        ),
                                        comment.body.clone(),
                                    )),
                            ),
                    );
                }
            }
        } else {
            content = content.child(back_btn);
        }

        content.into_any_element()
    }
}
