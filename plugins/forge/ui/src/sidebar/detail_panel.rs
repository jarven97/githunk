use crate::pr_review::{open_pr_review_workspace, render_pr_commit_card};
use crate::review_dialog::decision_label;
use githunk_comment_ui::{
    CommentComposerCallbacks, CommentComposerLabels, CommentComposerProps,
    CommentMarkdownCallbacks, CommentMarkdownLabels, CommentMarkdownProps,
    DEFAULT_COMPOSER_MAX_ROWS, DEFAULT_COMPOSER_MIN_ROWS, render_comment_composer,
    render_comment_markdown,
};
use githunk_plugin_forge_api::{ForgeProvider, ForgeRepoRef, branch_name_for_issue};
use gpui_kit::base::{Disableable as _, SelectableText};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::list::List;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, FontWeight, SharedString, Window, div, px,
};
use rust_i18n::t;
use std::rc::Rc;

use super::actions::{render_mergeable_badge, render_state_badge};
use super::detail_comments::{linkify_forge_markdown, render_quote_reply_button};
use super::search_query::{ParsedForgeQuery, matches_issue_query, matches_pr_query};
use super::*;

fn selectable_text_block(id: String, text: String) -> SelectableText {
    SelectableText::new(SharedString::from(id), text).in_paint_order()
}

pub(super) fn render_markdown_body(
    id_prefix: String,
    body: &str,
    colors: gpui_kit::component::ThemeColor,
    mono_font: &SharedString,
    md_labels: &CommentMarkdownLabels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_comment_markdown(
        CommentMarkdownProps {
            id_prefix: &id_prefix,
            body,
            original_lines: &[],
            mono_font,
            colors,
            labels: md_labels,
            apply_disabled: true,
        },
        &CommentMarkdownCallbacks::default(),
        window,
        cx,
    )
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
        window: &mut Window,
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
                    Input::new(&self.title_input).aria_label(t!("forge.common.title").to_string()),
                );
            if self.mode == ForgeSidebarMode::PullRequests {
                form = form
                    .child(
                        Input::new(&self.source_input)
                            .aria_label(t!("forge.common.source_branch").to_string()),
                    )
                    .child(
                        Input::new(&self.target_input)
                            .aria_label(t!("forge.common.target_branch").to_string()),
                    );
            }
            let mono_font = cx.theme().mono_font_family.clone();
            let composer_labels = CommentComposerLabels::default();
            let is_gitlab = provider.id().eq_ignore_ascii_case("gitlab");
            let autocomplete = self.build_composer_autocomplete(provider, repo);
            let repo_preview = repo.clone();
            let preview_transform =
                Rc::new(move |raw: &str| linkify_forge_markdown(raw, &repo_preview, is_gitlab));
            let composer = render_comment_composer(
                CommentComposerProps {
                    id_prefix: &format!("{prefix}-create-composer"),
                    input: &self.body_input,
                    suggestion_source: None,
                    original_lines: &[],
                    mono_font: &mono_font,
                    colors: *colors,
                    labels: &composer_labels,
                    submit_disabled: false,
                    min_rows: DEFAULT_COMPOSER_MIN_ROWS,
                    max_rows: DEFAULT_COMPOSER_MAX_ROWS,
                    embedded: false,
                    input_debug_selector: None,
                    submit_debug_selector: None,
                    cancel_debug_selector: None,
                    autocomplete: Some(&autocomplete),
                },
                &CommentComposerCallbacks {
                    on_submit: None,
                    on_cancel: None,
                    preview_transform: Some(preview_transform),
                },
                window,
                cx,
            );
            form.child(composer)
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
                                        t!("forge.sidebar.create_pr").to_string()
                                    }
                                    ForgeSidebarMode::Issues => {
                                        t!("forge.sidebar.create_issue").to_string()
                                    }
                                })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.submit_create(cx);
                                })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-cancel-create")))
                                .ghost()
                                .small()
                                .label(t!("forge.common.cancel").to_string())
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
            self.render_inline_detail_panel(prefix, provider, repo, colors, window, cx)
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
                    ForgeSidebarMode::PullRequests => t!("forge.sidebar.loading_prs").to_string(),
                    ForgeSidebarMode::Issues => t!("forge.sidebar.loading_issues").to_string(),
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
                    ForgeSidebarMode::PullRequests => t!("forge.sidebar.empty_prs").to_string(),
                    ForgeSidebarMode::Issues => t!("forge.sidebar.empty_issues").to_string(),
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
                    div().text_xs().text_color(colors.muted_foreground).child(
                        t!(
                            "forge.sidebar.no_search_results",
                            query = query_preview.as_str()
                        )
                        .to_string(),
                    ),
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
                                .label(t!("forge.sidebar.clear_search").to_string())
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
                                .label(t!("forge.common.load_more").to_string())
                                .on_click(cx.listener(
                                    |view, _, _, cx| {
                                        view.load_more(cx);
                                    },
                                )),
                            )
                        }),
                )
                .into_any_element()
        } else {
            let entries: Vec<items_list::ForgeListEntry> = match self.mode {
                ForgeSidebarMode::PullRequests => self
                    .prs
                    .iter()
                    .filter(|pr| matches_pr_query(pr, parsed_query))
                    .cloned()
                    .map(items_list::ForgeListEntry::Pr)
                    .collect(),
                ForgeSidebarMode::Issues => self
                    .issues
                    .iter()
                    .filter(|issue| matches_issue_query(issue, parsed_query))
                    .cloned()
                    .map(items_list::ForgeListEntry::Issue)
                    .collect(),
            };
            self.items_list.update(cx, |list, _| {
                list.delegate_mut().update_state(
                    entries,
                    Some(repo.clone()),
                    self.has_more,
                    self.loading_more,
                    self.error.is_some(),
                );
            });

            let footer = if self.loading_more {
                div()
                    .flex_none()
                    .py_1p5()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(t!("forge.common.loading_more").to_string())
            } else if self.has_more {
                div()
                    .flex_none()
                    .py_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-load-more")))
                            .ghost()
                            .xsmall()
                            .label(t!("forge.common.load_more").to_string())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.load_more(cx);
                            })),
                    )
            } else {
                div()
                    .flex_none()
                    .py_1p5()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(t!("forge.common.all_loaded", count = item_count).to_string())
            };

            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_hidden()
                        .child(List::new(&self.items_list).size_full()),
                )
                .child(footer)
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let back_btn = Button::new(SharedString::from(format!("{prefix}-detail-back")))
            .ghost()
            .xsmall()
            .label(t!("forge.sidebar.back_to_list").to_string())
            .on_click(cx.listener(|view, _, window, cx| {
                view.close_detail(window, cx);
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
                        .child(t!("forge.common.loading_details").to_string()),
                )
                .into_any_element();
        }

        let host_api = self.host.clone();
        let mono_font = cx.theme().mono_font_family.clone();
        let md_labels = CommentMarkdownLabels::default();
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
            let head_sha_rev = detail.head_sha.clone();
            let node_id_rev = detail.node_id.clone();
            let prov_ws = Rc::clone(provider);
            let repo_ws = repo.clone();
            let pr_for_ws = detail.summary.clone();
            let head_sha_ws = detail.head_sha.clone();
            let node_id_ws = detail.node_id.clone();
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
                                "{prefix}-detail-review-files"
                            )))
                            .secondary()
                            .xsmall()
                            .label(t!("forge.sidebar.review_files").to_string())
                            .tooltip(t!("forge.sidebar.review_files_tooltip").to_string())
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    let this_auth = cx.weak_entity();
                                    #[allow(clippy::type_complexity)]
                                    let on_open_auth: Rc<
                                        dyn Fn(&mut Window, &mut App),
                                    > = Rc::new(move |window, cx| {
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
                                            let dec_label = decision_label(decision);
                                            v.status = Some(
                                                t!(
                                                    "forge.review.submitted_status",
                                                    number = pr_num,
                                                    decision = dec_label.as_str()
                                                )
                                                .to_string(),
                                            );
                                            v.error = None;
                                            v.error_needs_auth = false;
                                            cx.notify();
                                        });
                                    });
                                    open_pr_review_workspace(
                                        Rc::clone(&prov_ws),
                                        repo_ws.clone(),
                                        pr_for_ws.clone(),
                                        head_sha_ws.clone(),
                                        node_id_ws.clone(),
                                        view.authenticated,
                                        on_open_auth,
                                        on_submitted,
                                        view.navigator.clone(),
                                        view.diff_host.clone(),
                                        false,
                                        window,
                                        cx,
                                    );
                                },
                            )),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-detail-review-pr")))
                                .ghost()
                                .xsmall()
                                .label(t!("forge.detail.push_review").to_string())
                                .tooltip(t!("forge.detail.push_review_tooltip").to_string())
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    let this_auth = cx.weak_entity();
                                    #[allow(clippy::type_complexity)]
                                    let on_open_auth: Rc<
                                        dyn Fn(&mut Window, &mut App),
                                    > = Rc::new(move |window, cx| {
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
                                            let dec_label = decision_label(decision);
                                            v.status = Some(
                                                t!(
                                                    "forge.review.submitted_status",
                                                    number = pr_num,
                                                    decision = dec_label.as_str()
                                                )
                                                .to_string(),
                                            );
                                            v.error = None;
                                            v.error_needs_auth = false;
                                            cx.notify();
                                        });
                                    });
                                    open_pr_review_workspace(
                                        Rc::clone(&prov_rev),
                                        repo_rev.clone(),
                                        pr_for_review.clone(),
                                        head_sha_rev.clone(),
                                        node_id_rev.clone(),
                                        view.authenticated,
                                        on_open_auth,
                                        on_submitted,
                                        view.navigator.clone(),
                                        view.diff_host.clone(),
                                        true,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-detail-open-pr")))
                                .secondary()
                                .xsmall()
                                .label(t!("forge.common.open_in_browser").to_string())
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
            let is_gitlab = provider.id().eq_ignore_ascii_case("gitlab");
            let quote_body_btn = (!detail.body.trim().is_empty()).then(|| {
                let raw = detail.body.clone();
                render_quote_reply_button(
                    format!("{prefix}-detail-pr-{number}-body-quote"),
                    t!("forge.detail.quote_reply").to_string().into(),
                    move |view, window, cx| {
                        view.quote_into_detail_comment(&raw, window, cx);
                    },
                    colors,
                    cx,
                )
            });
            let body_el = if detail.body.trim().is_empty() {
                div()
                    .text_color(colors.muted_foreground)
                    .child(t!("forge.common.no_description").to_string())
                    .into_any_element()
            } else {
                let linkified = linkify_forge_markdown(&detail.body, repo, is_gitlab);
                render_markdown_body(
                    format!("{prefix}-detail-pr-{number}-body"),
                    &linkified,
                    *colors,
                    &mono_font,
                    &md_labels,
                    window,
                    cx,
                )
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
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when_some(quote_body_btn, |box_el, btn| {
                            box_el.child(div().flex().justify_end().child(btn))
                        })
                        .child(div().cursor_text().child(body_el)),
                );
            if !self.pr_commits.is_empty() {
                let collapsed = self.pr_commits_collapsed;
                let commit_count = self.pr_commits.len();
                let commits_header = div()
                    .id(SharedString::from(format!(
                        "{prefix}-detail-pr-{number}-commits-header"
                    )))
                    .flex()
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted_foreground)
                    .hover(|s| s.text_color(colors.foreground))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.pr_commits_collapsed = !view.pr_commits_collapsed;
                        cx.notify();
                    }))
                    .child(gpui_kit::component::Icon::new(if collapsed {
                        gpui_kit::assets::IconName::ChevronRight
                    } else {
                        gpui_kit::assets::IconName::ChevronDown
                    }))
                    .child(t!("forge.detail.commits", count = commit_count).to_string());
                content = content.child(commits_header);
                if !collapsed {
                    let open_url_cb = self.host.clone().map(|h| {
                        Rc::new(move |url: String, _: &mut App| {
                            let _ = h.open_url(&url);
                        }) as Rc<dyn Fn(String, &mut App)>
                    });
                    let mut cards = Vec::with_capacity(self.pr_commits.len());
                    for commit in &self.pr_commits {
                        let url = commit.html_url.clone();
                        let host_for_click = self.host.clone();
                        cards.push(render_pr_commit_card(
                            &format!("{prefix}-detail-pr-{number}"),
                            repo,
                            commit,
                            false,
                            Rc::new(move |_, _| {
                                if let (Some(h), Some(u)) = (host_for_click.as_ref(), url.as_ref())
                                {
                                    let _ = h.open_url(u);
                                }
                            }),
                            open_url_cb.clone(),
                            *colors,
                            cx,
                        ));
                    }
                    content = content.child(div().flex().flex_col().gap_1p5().children(cards));
                }
            }
            let comments_el = self.render_detail_comments_and_composer(
                prefix,
                "pr",
                number,
                &detail.comments,
                provider,
                repo,
                colors,
                &mono_font,
                &md_labels,
                window,
                cx,
            );
            content = content.child(comments_el);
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
                            .label(t!("forge.detail.copy_branch").to_string())
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        branch_cmd.clone(),
                                    ));
                                    view.status = Some(
                                        t!("forge.detail.branch_copied", number = number)
                                            .to_string(),
                                    );
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-detail-open-issue")))
                                .secondary()
                                .xsmall()
                                .label(t!("forge.common.open_in_browser").to_string())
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
            let is_gitlab = provider.id().eq_ignore_ascii_case("gitlab");
            let quote_body_btn = (!detail.body.trim().is_empty()).then(|| {
                let raw = detail.body.clone();
                render_quote_reply_button(
                    format!("{prefix}-detail-issue-{number}-body-quote"),
                    t!("forge.detail.quote_reply").to_string().into(),
                    move |view, window, cx| {
                        view.quote_into_detail_comment(&raw, window, cx);
                    },
                    colors,
                    cx,
                )
            });
            let body_el = if detail.body.trim().is_empty() {
                div()
                    .text_color(colors.muted_foreground)
                    .child(t!("forge.common.no_description").to_string())
                    .into_any_element()
            } else {
                let linkified = linkify_forge_markdown(&detail.body, repo, is_gitlab);
                render_markdown_body(
                    format!("{prefix}-detail-issue-{number}-body"),
                    &linkified,
                    *colors,
                    &mono_font,
                    &md_labels,
                    window,
                    cx,
                )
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
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when_some(quote_body_btn, |box_el, btn| {
                            box_el.child(div().flex().justify_end().child(btn))
                        })
                        .child(div().cursor_text().child(body_el)),
                );
            let comments_el = self.render_detail_comments_and_composer(
                prefix,
                "issue",
                number,
                &detail.comments,
                provider,
                repo,
                colors,
                &mono_font,
                &md_labels,
                window,
                cx,
            );
            content = content.child(comments_el);
        } else {
            content = content.child(back_btn);
        }

        content.into_any_element()
    }
}
