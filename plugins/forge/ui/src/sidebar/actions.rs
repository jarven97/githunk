use crate::accounts::{is_access_denied_error, is_auth_recoverable_error, state_badge_label};
use crate::auth_dialog::open_forge_auth_dialog;
use githunk_plugin_forge_api::{
    AccountAuthStatus, CreateIssueRequest, CreatePrRequest, ForgeError, ForgeItemState,
    ForgeStateFilter, ListIssueQuery, ListPrQuery,
};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, FontWeight, Window, div, px};
use rust_i18n::t;
use std::rc::Rc;

use super::*;

impl ForgeSidebarPanelView {
    pub(super) fn close_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.detail_gen = self.detail_gen.wrapping_add(1);
        self.comment_submit_gen = self.comment_submit_gen.wrapping_add(1);
        self.comment_submitting = false;
        self.detail_loading = false;
        self.selected_pr_detail = None;
        self.pr_commits.clear();
        self.selected_issue_detail = None;
        self.detail_comment_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        cx.notify();
    }

    pub(super) fn open_pr_detail(
        &mut self,
        number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        self.resolve_and_restore_active_account();
        self.ensure_mentionable_users_loaded(cx);
        self.detail_gen = self.detail_gen.wrapping_add(1);
        self.comment_submit_gen = self.comment_submit_gen.wrapping_add(1);
        self.comment_submitting = false;
        let detail_gen = self.detail_gen;
        self.creating = false;
        self.detail_loading = true;
        self.selected_pr_detail = None;
        self.pr_commits.clear();
        self.selected_issue_detail = None;
        self.error = None;
        self.detail_comment_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        cx.notify();
        let prov_commits = Rc::clone(&provider);
        let repo_commits = repo.clone();
        cx.spawn(async move |this, cx| {
            let res = provider.get_pull_request(&repo, number).await;
            let _ = this.update(cx, |view, cx| {
                if view.detail_gen != detail_gen {
                    return;
                }
                view.detail_loading = false;
                match res {
                    Ok(detail) => view.selected_pr_detail = Some(detail),
                    Err(err) => view.record_forge_error(&err),
                }
                cx.notify();
            });
            let commits_res = prov_commits
                .list_pull_request_commits(&repo_commits, number)
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.detail_gen != detail_gen {
                    return;
                }
                if let Ok(commits) = commits_res {
                    view.pr_commits = commits;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn open_issue_detail(
        &mut self,
        number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        self.resolve_and_restore_active_account();
        self.ensure_mentionable_users_loaded(cx);
        self.detail_gen = self.detail_gen.wrapping_add(1);
        self.comment_submit_gen = self.comment_submit_gen.wrapping_add(1);
        self.comment_submitting = false;
        let detail_gen = self.detail_gen;
        self.creating = false;
        self.detail_loading = true;
        self.selected_pr_detail = None;
        self.pr_commits.clear();
        self.selected_issue_detail = None;
        self.error = None;
        self.detail_comment_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = provider.get_issue(&repo, number).await;
            let _ = this.update(cx, |view, cx| {
                if view.detail_gen != detail_gen {
                    return;
                }
                view.detail_loading = false;
                match res {
                    Ok(detail) => view.selected_issue_detail = Some(detail),
                    Err(err) => view.record_forge_error(&err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn fetch_branch_ci(&mut self, cx: &mut Context<Self>) {
        if self.mode != ForgeSidebarMode::PullRequests {
            return;
        }
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        let Some(branch) = self
            .active_repo
            .as_ref()
            .and_then(|r| r.head_branch.clone())
            .filter(|b| !b.is_empty())
        else {
            self.branch_ci = None;
            return;
        };
        self.ci_gen = self.ci_gen.wrapping_add(1);
        let ci_gen = self.ci_gen;
        cx.spawn(async move |this, cx| {
            let res = provider.get_branch_ci_status(&repo, &branch).await;
            let _ = this.update(cx, |view, cx| {
                if view.ci_gen != ci_gen {
                    return;
                }
                if let Ok(summary) = res {
                    view.branch_ci = Some((branch, summary));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn fetch_page(&mut self, page: u32, append: bool, cx: &mut Context<Self>) {
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        self.resolve_and_restore_active_account();
        if !append {
            self.fetch_branch_ci(cx);
        }
        let cache_key = self.current_cache_key();
        self.load_gen = self.load_gen.wrapping_add(1);
        let load_gen = self.load_gen;
        let filter = self.filter;
        let mode = self.mode;
        let issues_endpoint_includes_prs = provider.issues_endpoint_includes_prs();
        if append {
            self.loading_more = true;
        } else {
            self.loading = true;
            self.loading_more = false;
        }
        self.error = None;
        self.error_needs_auth = false;
        self.error_is_access_denied = false;
        cx.notify();

        cx.spawn(async move |this, cx| match mode {
            ForgeSidebarMode::PullRequests => {
                let res = provider
                    .list_pull_requests(
                        &repo,
                        ListPrQuery {
                            state: filter,
                            page,
                            per_page: PAGE_SIZE,
                        },
                    )
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.load_gen != load_gen {
                        return;
                    }
                    view.loading = false;
                    view.loading_more = false;
                    match res {
                        Ok(items) => {
                            let fetched_len = items.len();
                            let added = if append {
                                merge_paginated_items_by_number(&mut view.prs, items, |pr| {
                                    pr.number
                                })
                            } else {
                                view.prs.clear();
                                merge_paginated_items_by_number(&mut view.prs, items, |pr| {
                                    pr.number
                                })
                            };
                            view.page = page;
                            view.refresh_search_suggestion_catalog();
                            view.has_more = compute_has_more(
                                issues_endpoint_includes_prs,
                                mode,
                                page,
                                fetched_len,
                                added,
                            );
                            view.error = None;
                            view.error_needs_auth = false;
                            view.error_is_access_denied = false;
                            if let Some(key) = cache_key {
                                view.pr_cache.insert(
                                    key,
                                    SidebarListCacheEntry {
                                        items: view.prs.clone(),
                                        page: view.page,
                                        has_more: view.has_more,
                                    },
                                );
                            }
                        }
                        Err(err) => view.record_forge_error(&err),
                    }
                    cx.notify();
                });
            }
            ForgeSidebarMode::Issues => {
                let res = provider
                    .list_issues(
                        &repo,
                        ListIssueQuery {
                            state: filter,
                            page,
                            per_page: PAGE_SIZE,
                        },
                    )
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.load_gen != load_gen {
                        return;
                    }
                    view.loading = false;
                    view.loading_more = false;
                    match res {
                        Ok(items) => {
                            let fetched_len = items.len();
                            let added = if append {
                                merge_paginated_items_by_number(&mut view.issues, items, |issue| {
                                    issue.number
                                })
                            } else {
                                view.issues.clear();
                                merge_paginated_items_by_number(&mut view.issues, items, |issue| {
                                    issue.number
                                })
                            };
                            view.page = page;
                            view.refresh_search_suggestion_catalog();
                            view.has_more = compute_has_more(
                                issues_endpoint_includes_prs,
                                mode,
                                page,
                                fetched_len,
                                added,
                            );
                            view.error = None;
                            view.error_needs_auth = false;
                            view.error_is_access_denied = false;
                            if let Some(key) = cache_key {
                                view.issue_cache.insert(
                                    key,
                                    SidebarListCacheEntry {
                                        items: view.issues.clone(),
                                        page: view.page,
                                        has_more: view.has_more,
                                    },
                                );
                            }
                        }
                        Err(err) => view.record_forge_error(&err),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn open_auth(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = self.host.as_ref() else {
            return;
        };
        let settings = self.settings.clone();
        let this = cx.weak_entity();
        let nav_for_change = self.navigator.clone();
        let on_changed: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            if let Some(nav) = nav_for_change.as_ref() {
                nav.persist_plugin_settings(cx);
            }
            this.update(cx, |view, cx| {
                view.last_auth_revision = view.auth_revision.get();
                view.pr_cache.clear();
                view.issue_cache.clear();
                view.restore_from_cache_or_load(true, cx);
            })
            .ok();
        });
        open_forge_auth_dialog(
            &self.registry,
            host,
            settings,
            self.active_repo.as_ref(),
            Rc::clone(&self.auth_revision),
            Some(on_changed),
            self.navigator.clone(),
            window,
            cx,
        );
    }

    pub(super) fn submit_create(&mut self, cx: &mut Context<Self>) {
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        let title = self.title_input.read(cx).value().trim().to_owned();
        let body = self.body_input.read(cx).value().to_string();
        if title.is_empty() {
            self.error = Some(t!("forge.sidebar.title_empty").to_string());
            self.error_needs_auth = false;
            cx.notify();
            return;
        }
        match self.mode {
            ForgeSidebarMode::PullRequests => {
                let source = self.source_input.read(cx).value().trim().to_owned();
                let target = self.target_input.read(cx).value().trim().to_owned();
                if source.is_empty() || target.is_empty() {
                    self.error = Some(t!("forge.sidebar.branches_empty").to_string());
                    self.error_needs_auth = false;
                    cx.notify();
                    return;
                }
                self.submit_gen = self.submit_gen.wrapping_add(1);
                let submit_gen = self.submit_gen;
                self.loading = true;
                self.error = None;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let res = provider
                        .create_pull_request(
                            &repo,
                            CreatePrRequest {
                                title,
                                body,
                                source_branch: source,
                                target_branch: target,
                                draft: false,
                            },
                        )
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        if view.submit_gen != submit_gen {
                            return;
                        }
                        view.loading = false;
                        match res {
                            Ok(pr) => {
                                view.creating = false;
                                view.status = Some(
                                    t!("forge.sidebar.created_pr", number = pr.number).to_string(),
                                );
                                view.error = None;
                                view.error_needs_auth = false;
                                view.pr_cache.clear();
                                view.filter = ForgeStateFilter::Open;
                                view.restore_from_cache_or_load(true, cx);
                            }
                            Err(err) => {
                                view.record_forge_error(&err);
                                cx.notify();
                            }
                        }
                    });
                })
                .detach();
            }
            ForgeSidebarMode::Issues => {
                self.submit_gen = self.submit_gen.wrapping_add(1);
                let submit_gen = self.submit_gen;
                self.loading = true;
                self.error = None;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let res = provider
                        .create_issue(
                            &repo,
                            CreateIssueRequest {
                                title,
                                body,
                                labels: Vec::new(),
                            },
                        )
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        if view.submit_gen != submit_gen {
                            return;
                        }
                        view.loading = false;
                        match res {
                            Ok(issue) => {
                                view.creating = false;
                                view.status = Some(
                                    t!("forge.sidebar.created_issue", number = issue.number)
                                        .to_string(),
                                );
                                view.error = None;
                                view.error_needs_auth = false;
                                view.issue_cache.clear();
                                view.filter = ForgeStateFilter::Open;
                                view.restore_from_cache_or_load(true, cx);
                            }
                            Err(err) => {
                                view.record_forge_error(&err);
                                cx.notify();
                            }
                        }
                    });
                })
                .detach();
            }
        }
    }

    /// Records a Forge API error on the sidebar view. On HTTP 401 (`Unauthorized`),
    /// marks the active resolved account's status as [`AccountAuthStatus::TokenExpired`]
    /// non-destructively (preserving `repo_account_bindings` and account metadata).
    pub(super) fn record_forge_error(&mut self, err: &ForgeError) {
        self.error_needs_auth = is_auth_recoverable_error(err);
        self.error_is_access_denied = is_access_denied_error(err);
        self.error = Some(err.to_string());

        if self.authenticated
            && matches!(err, ForgeError::Unauthenticated(_))
            && let Some((acc, _)) = self.resolved_account.as_mut()
            && acc.auth_status == AccountAuthStatus::Active
        {
            acc.auth_status = AccountAuthStatus::TokenExpired;
            let account_id = acc.id.clone();
            let mut config = load_forge_config(&self.settings);
            if config.mark_account_token_expired(&account_id) {
                save_forge_config(&self.settings, &config);
            }
            if let Some(host_acc) = self.host_accounts.iter_mut().find(|a| a.id == account_id) {
                host_acc.auth_status = AccountAuthStatus::TokenExpired;
            }
        }
    }
}

pub(super) fn state_badge_icon(
    is_pr: bool,
    state: ForgeItemState,
    _is_draft: bool,
) -> gpui_kit::assets::IconName {
    use gpui_kit::assets::IconName as AssetIconName;
    if is_pr {
        match state {
            ForgeItemState::Open => AssetIconName::GitPullRequest,
            ForgeItemState::Merged => AssetIconName::GitMerge,
            ForgeItemState::Closed => AssetIconName::CircleX,
        }
    } else {
        match state {
            ForgeItemState::Open => AssetIconName::CircleAlert,
            ForgeItemState::Merged | ForgeItemState::Closed => AssetIconName::CircleX,
        }
    }
}

pub(super) fn state_badge_colors(
    state: ForgeItemState,
    is_draft: bool,
    colors: &gpui_kit::component::ThemeColor,
) -> (gpui_kit::Hsla, gpui_kit::Hsla, gpui_kit::Hsla) {
    if is_draft && state == ForgeItemState::Open {
        (
            colors.secondary,
            colors.muted_foreground,
            colors.border.opacity(0.8),
        )
    } else {
        match state {
            ForgeItemState::Open => (
                colors.success.opacity(0.14),
                colors.success,
                colors.success.opacity(0.38),
            ),
            ForgeItemState::Merged => (
                colors.magenta.opacity(0.18),
                colors.magenta,
                colors.magenta.opacity(0.45),
            ),
            ForgeItemState::Closed => (
                colors.danger.opacity(0.14),
                colors.danger,
                colors.danger.opacity(0.38),
            ),
        }
    }
}

/// Compact 14px semantic state icon for list cards, with hover tooltip.
pub(super) fn render_state_icon(
    id: impl Into<gpui_kit::SharedString>,
    is_pr: bool,
    state: ForgeItemState,
    is_draft: bool,
    colors: &gpui_kit::component::ThemeColor,
) -> gpui_kit::AnyElement {
    let label = state_badge_label(state, is_draft);
    let (_, fg, _) = state_badge_colors(state, is_draft, colors);
    let icon = state_badge_icon(is_pr, state, is_draft);
    div()
        .id(id.into())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .text_color(fg)
        .hoverable_tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
        })
        .child(gpui_kit::component::Icon::new(icon).size_3p5())
        .into_any_element()
}

/// Compact micro-pill state badge for detail headers.
pub(super) fn render_state_badge(
    is_pr: bool,
    state: ForgeItemState,
    is_draft: bool,
    colors: &gpui_kit::component::ThemeColor,
) -> gpui_kit::AnyElement {
    let label = state_badge_label(state, is_draft);
    let (bg, fg, border) = state_badge_colors(state, is_draft, colors);
    let icon = state_badge_icon(is_pr, state, is_draft);
    div()
        .flex()
        .items_center()
        .gap_1()
        .px(px(5.0))
        .py(px(1.0))
        .rounded_sm()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(gpui_kit::rems(11.0 / 16.0))
        .text_color(fg)
        .font_weight(FontWeight::MEDIUM)
        .child(gpui_kit::component::Icon::new(icon).size(px(11.0)))
        .child(label)
        .into_any_element()
}

pub(super) fn render_mergeable_badge(
    mergeable: bool,
    colors: &gpui_kit::component::ThemeColor,
) -> gpui_kit::AnyElement {
    let (label, color) = if mergeable {
        (t!("forge.sidebar.mergeable").to_string(), colors.success)
    } else {
        (t!("forge.sidebar.conflicts").to_string(), colors.danger)
    };
    div()
        .px(px(5.0))
        .py(px(1.0))
        .rounded_sm()
        .border_1()
        .border_color(color.opacity(0.38))
        .bg(color.opacity(0.14))
        .text_size(gpui_kit::rems(11.0 / 16.0))
        .text_color(color)
        .font_weight(FontWeight::MEDIUM)
        .child(label)
        .into_any_element()
}
