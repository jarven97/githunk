use crate::accounts::{ci_badge_label, match_reason_label};
use crate::provider_icon_path;
use crate::{is_zh_locale, tr};
use githunk_plugin_forge_api::{CiState, ForgeAccountRecord, ForgeStateFilter};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{Context, FontWeight, Render, SharedString, Window, div, px};

use super::*;

impl Render for ForgeSidebarPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let prefix = self.mode.id_prefix();
        let slug = self
            .target
            .as_ref()
            .map(|(_, repo)| repo.full_name())
            .unwrap_or_default();
        let provider_name = self
            .target
            .as_ref()
            .map(|(p, _)| p.display_name().to_owned())
            .unwrap_or_else(|| "Forge".to_owned());

        let auth_status_dot_color = if self.authenticated {
            colors.success
        } else {
            colors.warning
        };

        let header = div()
            .flex_none()
            .h_8()
            .px_2p5()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(self.mode.title()),
                    )
                    .when(!slug.is_empty(), |row| {
                        row.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(slug.clone()),
                        )
                    })
                    .when_some(
                        self.branch_ci
                            .as_ref()
                            .filter(|(_, ci)| ci.state != CiState::Unknown)
                            .cloned(),
                        |row, (branch, ci)| {
                            let host_for_ci = self.host.clone();
                            let ci_url = ci.target_url.clone();
                            let badge = ci_badge_label(ci.state).unwrap_or("CI");
                            let ci_label = format!("{badge} {branch}");
                            let ci_tip = if is_zh_locale() {
                                format!(
                                    "分支 {branch} CI: {badge} ({}/{} 通过)",
                                    ci.passed_count, ci.total_count
                                )
                            } else {
                                format!(
                                    "Branch {branch} CI: {badge} ({}/{} passed)",
                                    ci.passed_count, ci.total_count
                                )
                            };
                            let ci_color = match ci.state {
                                CiState::Success => colors.success,
                                CiState::Failure => colors.danger,
                                CiState::Pending => colors.warning,
                                CiState::Neutral | CiState::Unknown => colors.muted_foreground,
                            };
                            row.child(
                                Button::new(SharedString::from(format!("{prefix}-branch-ci")))
                                    .ghost()
                                    .xsmall()
                                    .label(ci_label)
                                    .text_color(ci_color)
                                    .tooltip(ci_tip)
                                    .on_click(move |_, _, _| {
                                        if let (Some(host), Some(url)) =
                                            (host_for_ci.as_ref(), ci_url.as_deref())
                                        {
                                            let _ = host.open_url(url);
                                        }
                                    }),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(
                        div()
                            .relative()
                            .child({
                                let auth_tooltip = if self.authenticated {
                                    if is_zh_locale() {
                                        format!("账号管理（已连接 {provider_name}）")
                                    } else {
                                        format!("Accounts ({provider_name} connected)")
                                    }
                                } else {
                                    tr(
                                        "账号管理（未连接，点击登录或添加账号）",
                                        "Accounts (not connected, click to sign in)",
                                    )
                                    .to_owned()
                                };
                                Button::new(SharedString::from(format!("{prefix}-auth")))
                                    .icon(Icon::new(AssetIconName::Globe).size_3p5())
                                    .ghost()
                                    .xsmall()
                                    .p_0p5()
                                    .tooltip(auth_tooltip.clone())
                                    .accessibility_label(auth_tooltip)
                                    .text_color(if self.authenticated {
                                        colors.foreground
                                    } else {
                                        colors.muted_foreground
                                    })
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.open_auth(window, cx);
                                    }))
                            })
                            .child(
                                div()
                                    .absolute()
                                    .right(px(1.0))
                                    .bottom(px(1.0))
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(auth_status_dot_color)
                                    .border_1()
                                    .border_color(colors.sidebar),
                            ),
                    )
                    .when(self.target.is_some(), |actions| {
                        actions
                            .child(
                                {
                                    let create_label = if self.creating {
                                        tr("返回列表", "Back")
                                    } else {
                                        tr("新建", "New")
                                    };
                                    Button::new(SharedString::from(format!("{prefix}-create-toggle")))
                                        .icon(
                                            Icon::new(if self.creating {
                                                AssetIconName::X
                                            } else {
                                                AssetIconName::Plus
                                            })
                                            .size_3p5(),
                                        )
                                        .ghost()
                                        .xsmall()
                                        .p_0p5()
                                        .tooltip(create_label)
                                        .accessibility_label(create_label)
                                        .aria_expanded(self.creating)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.creating = !view.creating;
                                        view.error = None;
                                        view.template_gen = view.template_gen.wrapping_add(1);
                                        if view.creating {
                                            view.selected_pr_detail = None;
                                            view.selected_issue_detail = None;
                                            view.detail_loading = false;
                                            if view.mode == ForgeSidebarMode::PullRequests
                                                && view
                                                    .body_input
                                                    .read(cx)
                                                    .value()
                                                    .trim()
                                                    .is_empty()
                                                && let Some(repo) = view.active_repo.as_ref()
                                            {
                                                let worktree = repo.worktree_path.clone();
                                                let template_gen = view.template_gen;
                                                let window_handle = window.window_handle();
                                                cx.spawn(async move |this, cx| {
                                                    let tpl = cx
                                                        .background_executor()
                                                        .spawn(async move {
                                                            load_pr_template_from_worktree(
                                                                &worktree,
                                                            )
                                                        })
                                                        .await;
                                                    let Some(tpl) = tpl else {
                                                        return;
                                                    };
                                                    let _ = window_handle.update(
                                                        cx,
                                                        |_, window, cx| {
                                                            let _ = this.update(cx, |view, cx| {
                                                                if !view.creating
                                                                    || view.template_gen
                                                                        != template_gen
                                                                    || !view
                                                                        .body_input
                                                                        .read(cx)
                                                                        .value()
                                                                        .trim()
                                                                        .is_empty()
                                                                {
                                                                    return;
                                                                }
                                                                view.body_input.update(
                                                                    cx,
                                                                    |input, cx| {
                                                                        input.set_value(
                                                                            tpl, window, cx,
                                                                        );
                                                                    },
                                                                );
                                                            });
                                                        },
                                                    );
                                                })
                                                .detach();
                                            }
                                        }
                                        cx.notify();
                                        }))
                                }
                            )
                            .child({
                                let refresh_label = tr("刷新", "Refresh");
                                Button::new(SharedString::from(format!("{prefix}-refresh")))
                                    .icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                                    .ghost()
                                    .xsmall()
                                    .p_0p5()
                                    .disabled(self.loading)
                                    .tooltip(refresh_label)
                                    .accessibility_label(refresh_label)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.restore_from_cache_or_load(true, cx);
                                    }))
                            })
                    }),
            );

        let Some((provider, repo)) = self.target.clone() else {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .bg(colors.sidebar)
                .child(header)
                .child(
                    div()
                        .flex_1()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(tr(
                                    "当前仓库未检测到 GitHub / GitLab 远程地址。",
                                    "No GitHub or GitLab remote detected for this repository.",
                                )),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-connect-empty")))
                                .secondary()
                                .small()
                                .icon(Icon::new(AssetIconName::Globe).size_3p5())
                                .label(tr("账号管理", "Accounts"))
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.open_auth(window, cx);
                                })),
                        ),
                );
        };

        let remote_switcher = if self.all_remotes.len() >= 2
            || (!self.all_remotes.is_empty() && !self.unsupported_remotes.is_empty())
        {
            let mut pills = div().flex().flex_wrap().items_center().gap_1();
            for (idx, remote) in self.all_remotes.iter().enumerate() {
                let is_selected = self
                    .selected_remote_name
                    .as_deref()
                    .is_some_and(|n| n == remote.remote_name);
                let remote_name = remote.remote_name.clone();
                let label = format!("{} · {}", remote.remote_name, remote.repo.full_name());
                let tooltip = format!(
                    "{} ({}/{})",
                    remote.provider.display_name(),
                    remote.repo.host,
                    remote.repo.full_name()
                );
                let mut btn = Button::new(SharedString::from(format!("{prefix}-remote-{idx}")))
                    .xsmall()
                    .label(label)
                    .tooltip(tooltip)
                    .aria_selected(is_selected);
                if let Some(icon_path) = provider_icon_path(remote.provider.id()) {
                    btn = btn.icon(Icon::empty().path(SharedString::from(icon_path)).size_3());
                }
                let btn = if is_selected {
                    btn.primary()
                } else {
                    btn.ghost()
                };
                pills = pills.child(btn.on_click(cx.listener(move |view, _, _, cx| {
                    view.select_remote(&remote_name, cx);
                })));
            }
            if !self.unsupported_remotes.is_empty() {
                let names = self.unsupported_remotes.join(", ");
                pills = pills.child(
                    div()
                        .px_1p5()
                        .py(px(1.0))
                        .rounded_sm()
                        .bg(colors.muted.opacity(0.45))
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(if is_zh_locale() {
                            format!("未支持: {names}")
                        } else {
                            format!("Unsupported: {names}")
                        }),
                );
            }
            Some(
                div()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(colors.sidebar_border)
                    .child(pills),
            )
        } else {
            None
        };

        let search_query = self.search_query(cx);
        let search_active = !search_query.trim().is_empty();
        let total_count = match self.mode {
            ForgeSidebarMode::PullRequests => self.prs.len(),
            ForgeSidebarMode::Issues => self.issues.len(),
        };
        let matched_count = if search_active {
            match self.mode {
                ForgeSidebarMode::PullRequests => self
                    .prs
                    .iter()
                    .filter(|pr| matches_pr_search(pr, &search_query))
                    .count(),
                ForgeSidebarMode::Issues => self
                    .issues
                    .iter()
                    .filter(|issue| matches_issue_search(issue, &search_query))
                    .count(),
            }
        } else {
            total_count
        };

        let count_label = if search_active {
            if self.has_more && total_count > 0 {
                format!("{matched_count}/{total_count}+")
            } else {
                format!("{matched_count}/{total_count}")
            }
        } else if self.has_more && total_count > 0 {
            format!("{total_count}+")
        } else {
            format!("{total_count}")
        };

        let filter_bar = div()
            .flex_none()
            .px_2()
            .py_1p5()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                div().flex().items_center().gap_1().children(
                    [
                        (ForgeStateFilter::Open, "Open"),
                        (ForgeStateFilter::Closed, "Closed"),
                        (ForgeStateFilter::All, "All"),
                    ]
                    .into_iter()
                    .map(|(f, label)| {
                        let btn =
                            Button::new(SharedString::from(format!("{prefix}-filter-{label}")))
                                .xsmall()
                                .label(label)
                                .aria_selected(self.filter == f);
                        let btn = if self.filter == f {
                            btn.primary()
                        } else {
                            btn.ghost()
                        };
                        btn.on_click(cx.listener(move |view, _, _, cx| {
                            if view.filter != f || view.error.is_some() {
                                let force = view.filter == f && view.error.is_some();
                                view.filter = f;
                                view.creating = false;
                                view.restore_from_cache_or_load(force, cx);
                            }
                        }))
                    }),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(count_label),
            );

        let show_search_bar = !self.creating
            && !self.detail_loading
            && self.selected_pr_detail.is_none()
            && self.selected_issue_detail.is_none();
        let search_bar = show_search_bar.then(|| {
            let clear_label = tr("清除搜索", "Clear search");
            div()
                .flex_none()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&self.search_input)
                            .small()
                            .aria_label(match self.mode {
                                ForgeSidebarMode::PullRequests => {
                                    tr("搜索 Pull Requests", "Search Pull Requests")
                                }
                                ForgeSidebarMode::Issues => tr("搜索 Issues", "Search Issues"),
                            }),
                    ),
                )
                .when(search_active, |row| {
                    row.child(
                        Button::new(SharedString::from(format!("{prefix}-search-clear")))
                            .icon(Icon::new(AssetIconName::X).size_3())
                            .ghost()
                            .xsmall()
                            .p_0p5()
                            .tooltip(clear_label)
                            .accessibility_label(clear_label)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.clear_search(window, cx);
                            })),
                    )
                })
        });

        let active_account_id = self
            .resolved_account
            .as_ref()
            .map(|(acc, _)| acc.id.clone());
        let account_bar = if !self.host_accounts.is_empty() {
            let mut switcher = div().flex().flex_wrap().items_center().gap_1();
            if self.host_accounts.len() >= 2 {
                for (idx, acc) in self.host_accounts.iter().enumerate() {
                    let is_active = active_account_id.as_deref() == Some(acc.id.as_str());
                    let acc_id = acc.id.clone();
                    let btn =
                        Button::new(SharedString::from(format!("{prefix}-switch-account-{idx}")))
                            .xsmall()
                            .label(format!("@{}", acc.login))
                            .aria_selected(is_active);
                    let btn = if is_active {
                        btn.primary()
                    } else {
                        btn.ghost()
                    };
                    switcher = switcher.child(btn.on_click(cx.listener(move |view, _, _, cx| {
                        view.switch_account(&acc_id, cx);
                    })));
                }
            } else if let Some((acc, _)) = self.resolved_account.as_ref() {
                switcher = switcher.child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(format!("@{}", acc.login)),
                );
            }
            let reason_text = self
                .resolved_account
                .as_ref()
                .map(|(_, reason)| match_reason_label(*reason))
                .unwrap_or("");
            Some(
                div()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(colors.sidebar_border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(switcher)
                    .when(!reason_text.is_empty(), |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(reason_text),
                        )
                    }),
            )
        } else {
            None
        };

        let other_host_accounts: Vec<(usize, ForgeAccountRecord)> = self
            .host_accounts
            .iter()
            .enumerate()
            .filter(|(_, acc)| active_account_id.as_deref() != Some(acc.id.as_str()))
            .map(|(idx, acc)| (idx, acc.clone()))
            .collect();

        let auth_banner = if self.error_is_access_denied && !other_host_accounts.is_empty() {
            let switch_buttons: Vec<_> = other_host_accounts
                .into_iter()
                .map(|(idx, acc)| {
                    let acc_id = acc.id.clone();
                    Button::new(SharedString::from(format!("{prefix}-quick-switch-{idx}")))
                        .primary()
                        .xsmall()
                        .label(if is_zh_locale() {
                            format!("切换到 @{}", acc.login)
                        } else {
                            format!("Switch to @{}", acc.login)
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.switch_account(&acc_id, cx);
                        }))
                })
                .collect();
            Some(
                div()
                    .flex_none()
                    .mx_2()
                    .mt_2()
                    .p_2()
                    .rounded_md()
                    .bg(colors.warning.opacity(0.12))
                    .border_1()
                    .border_color(colors.warning.opacity(0.35))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child(tr("当前账号无权访问此仓库", "Current account does not have access to this repository")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(tr("检测到该主机存在其他已连接账号，点击一键切换并绑定当前仓库：", "Other connected accounts exist for this host. Click to switch and bind this repository:")),
                    )
                    .when_some(self.error.clone(), |box_el, detail| {
                        box_el.child(div().text_xs().text_color(colors.danger).child(detail))
                    })
                    .child(div().flex().flex_wrap().gap_1().children(switch_buttons)),
            )
        } else if self.error_needs_auth {
            Some(
                div()
                    .flex_none()
                    .mx_2()
                    .mt_2()
                    .p_2()
                    .rounded_md()
                    .bg(colors.warning.opacity(0.12))
                    .border_1()
                    .border_color(colors.warning.opacity(0.35))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child(if is_zh_locale() { format!("{provider_name} API 请求受限") } else { format!("{provider_name} API rate limit reached") }),
                    )
                    .child(div().text_xs().text_color(colors.muted_foreground).child(
                        tr("未登录请求受限于公共 IP 速率配额，登录账号后可提升额度并访问私有仓库。", "Unauthenticated requests are limited by public IP quota. Sign in to raise limits and access private repos."),
                    ))
                    .when_some(self.error.clone(), |box_el, detail| {
                        box_el.child(div().text_xs().text_color(colors.danger).child(detail))
                    })
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-connect-ratelimit")))
                            .primary()
                            .xsmall()
                            .icon(Icon::new(AssetIconName::Globe).size_3())
                            .label(tr("立即登录账号", "Sign In Now"))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.open_auth(window, cx);
                            })),
                    ),
            )
        } else {
            None
        };

        let body = self.render_body(
            prefix,
            &provider,
            &repo,
            total_count,
            matched_count,
            &search_query,
            &colors,
            cx,
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(colors.sidebar)
            .child(header)
            .when_some(remote_switcher, |panel, bar| panel.child(bar))
            .child(filter_bar)
            .when_some(search_bar, |panel, bar| panel.child(bar))
            .when_some(account_bar, |panel, bar| panel.child(bar))
            .when_some(auth_banner, |panel, banner| panel.child(banner))
            .child(body)
            .when_some(self.status.clone(), |panel, msg| {
                panel.child(
                    div()
                        .flex_none()
                        .px_2p5()
                        .py_1()
                        .border_t_1()
                        .border_color(colors.sidebar_border)
                        .text_xs()
                        .text_color(colors.success)
                        .child(msg),
                )
            })
            .when(!self.error_needs_auth, |panel| {
                panel.when_some(self.error.clone(), |panel, msg| {
                    panel.child(
                        div()
                            .flex_none()
                            .px_2p5()
                            .py_1()
                            .border_t_1()
                            .border_color(colors.sidebar_border)
                            .text_xs()
                            .text_color(colors.danger)
                            .child(msg),
                    )
                })
            })
    }
}
