use crate::accounts::ci_badge_label;
use crate::review_dialog::{decision_label, open_push_review_dialog};
use crate::{is_zh_locale, tr};
use githunk_plugin_forge_api::{ForgeProvider, ForgeRepoRef, branch_name_for_issue};
use gpui_kit::base::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardItem, Context, FontWeight, SharedString, Window, div, px};
use std::rc::Rc;

use super::actions::render_state_badge;
use super::*;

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
                    Input::new(&self.title_input)
                        .small()
                        .aria_label(tr("标题", "Title")),
                );
            if self.mode == ForgeSidebarMode::PullRequests {
                form = form
                    .child(
                        Input::new(&self.source_input)
                            .small()
                            .aria_label(tr("源分支", "Source branch")),
                    )
                    .child(
                        Input::new(&self.target_input)
                            .small()
                            .aria_label(tr("目标分支", "Target branch")),
                    );
            }
            form.child(
                div().h(px(120.0)).child(
                    Textarea::new(&self.body_input)
                        .aria_label(tr("描述", "Description")),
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
            self.render_inline_detail_panel(prefix, colors, cx)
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
        } else if matched_count == 0 && !search_query.trim().is_empty() {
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
                                Button::new(SharedString::from(format!("{prefix}-empty-load-more")))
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
            let remote_name_for_fetch = self
                .selected_remote_name
                .as_deref()
                .unwrap_or("origin")
                .to_owned();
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
                        .filter(|pr| matches_pr_search(pr, search_query))
                    {
                        let number = pr.number;
                        let url = pr.url.clone();
                        let refspec = provider.pr_fetch_refspec(number);
                        let fetch_cmd =
                            format!("git fetch {remote_name_for_fetch} {refspec}:pr-{number}");
                        let ci_label = ci_badge_label(pr.ci_state);
                        let prov_rev = Rc::clone(provider);
                        let repo_rev = repo.clone();
                        let pr_for_review = pr.clone();
                        let host_open = host_api.clone();

                        list = list.child(
                            div()
                                .p_2()
                                .rounded_md()
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.background.opacity(0.4))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(format!("#{} {}", pr.number, pr.title)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(render_state_badge(pr.state, pr.is_draft, colors))
                                        .when_some(ci_label, |el, ci| el.child(ci))
                                        .child(format!("@{}", pr.author.login)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(colors.muted_foreground)
                                        .child(format!(
                                            "{} → {}",
                                            pr.source_branch, pr.target_branch
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-fetch-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label("Copy Fetch")
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    fetch_cmd.clone(),
                                                ));
                                                view.status =
                                                    Some(if is_zh_locale() { format!("已复制 #{number} 拉取命令") } else { format!("Copied fetch command for #{number}") });
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-review-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label("Push Review")
                                            .tooltip(tr("向远端 PR / MR 提交代码评审（评论 / 批准 / 请求修改）", "Submit a review (Comment / Approve / Request Changes) to this PR / MR"))
                                            .on_click(cx.listener(move |view, _, window, cx| {
                                                let this_auth = cx.weak_entity();
                                                #[allow(clippy::type_complexity)]
let on_open_auth:
                                                    Rc<dyn Fn(&mut Window, &mut App)> =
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
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-detail-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label(tr("详情", "Details"))
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.open_pr_detail(number, cx);
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-open-{number}"
                                            )))
                                            .secondary()
                                            .xsmall()
                                            .label(tr("打开", "Open"))
                                            .on_click(move |_, _, _| {
                                                if let Some(host) = host_open.as_ref() {
                                                    let _ = host.open_url(&url);
                                                }
                                            }),
                                        ),
                                ),
                        );
                    }
                }
                ForgeSidebarMode::Issues => {
                    for issue in self
                        .issues
                        .iter()
                        .filter(|issue| matches_issue_search(issue, search_query))
                    {
                        let number = issue.number;
                        let url = issue.url.clone();
                        let branch_cmd = format!(
                            "git checkout -b {}",
                            branch_name_for_issue(number, &issue.title, "issue")
                        );
                        let host_open = host_api.clone();

                        list = list.child(
                            div()
                                .p_2()
                                .rounded_md()
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.background.opacity(0.4))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(format!("#{} {}", issue.number, issue.title)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(render_state_badge(issue.state, false, colors))
                                        .child(format!("@{}", issue.author.login)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-branch-{number}"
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
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-detail-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label(tr("详情", "Details"))
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.open_issue_detail(number, cx);
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-open-{number}"
                                            )))
                                            .secondary()
                                            .xsmall()
                                            .label(tr("打开", "Open"))
                                            .on_click(move |_, _, _| {
                                                if let Some(host) = host_open.as_ref() {
                                                    let _ = host.open_url(&url);
                                                }
                                            }),
                                        ),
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
            let url = detail.summary.url.clone();
            let header_row = div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(back_btn)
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
                );
            content = content
                .child(header_row)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(format!(
                            "#{} {}",
                            detail.summary.number, detail.summary.title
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
                            detail.summary.state,
                            detail.summary.is_draft,
                            colors,
                        ))
                        .child(format!("@{}", detail.summary.author.login))
                        .child(format!(
                            "{} → {}",
                            detail.summary.source_branch, detail.summary.target_branch
                        ))
                        .when_some(detail.mergeable, |row, mergeable| {
                            row.child(if mergeable {
                                tr("可合并", "Mergeable")
                            } else {
                                tr("存在冲突", "Conflicts")
                            })
                        }),
                )
                .child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(colors.sidebar_border)
                        .bg(colors.background.opacity(0.45))
                        .text_xs()
                        .text_color(colors.foreground)
                        .whitespace_normal()
                        .child(if detail.body.trim().is_empty() {
                            tr("（无描述）", "(No description)").to_owned()
                        } else {
                            detail.body.clone()
                        }),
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
                for comment in &detail.comments {
                    content = content.child(
                        div()
                            .p_2()
                            .rounded_sm()
                            .border_1()
                            .border_color(colors.sidebar_border)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.muted_foreground)
                                    .child(format!("@{}", comment.author.login)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.foreground)
                                    .whitespace_normal()
                                    .child(comment.body.clone()),
                            ),
                    );
                }
            }
        } else if let Some(detail) = &self.selected_issue_detail {
            let url = detail.summary.url.clone();
            let header_row = div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(back_btn)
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
                );
            content = content
                .child(header_row)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(format!(
                            "#{} {}",
                            detail.summary.number, detail.summary.title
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
                        .child(render_state_badge(detail.summary.state, false, colors))
                        .child(format!("@{}", detail.summary.author.login)),
                )
                .child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(colors.sidebar_border)
                        .bg(colors.background.opacity(0.45))
                        .text_xs()
                        .text_color(colors.foreground)
                        .whitespace_normal()
                        .child(if detail.body.trim().is_empty() {
                            tr("（无描述）", "(No description)").to_owned()
                        } else {
                            detail.body.clone()
                        }),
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
                for comment in &detail.comments {
                    content = content.child(
                        div()
                            .p_2()
                            .rounded_sm()
                            .border_1()
                            .border_color(colors.sidebar_border)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.muted_foreground)
                                    .child(format!("@{}", comment.author.login)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.foreground)
                                    .whitespace_normal()
                                    .child(comment.body.clone()),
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
