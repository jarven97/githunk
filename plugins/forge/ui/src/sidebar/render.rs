use crate::accounts::{account_auth_status_label, account_badge_label, ci_badge_label};
use githunk_plugin_forge_api::{AccountAuthStatus, AccountMatchReason, CiState, ForgeAccountRecord};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{Disableable as _, TestSupportExt as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InlineTokenClickEvent, Input};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, Context, FontWeight, Render, SharedString, Window, div, px};
use rust_i18n::t;

use super::*;

impl Render for ForgeSidebarPanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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

        let active_auth_status = self
            .resolved_account
            .as_ref()
            .map(|(acc, _)| acc.auth_status);
        let auth_status_dot_color = match active_auth_status {
            Some(AccountAuthStatus::TokenExpired) => colors.danger,
            Some(AccountAuthStatus::SignedOut) => colors.warning,
            _ if self.authenticated => colors.success,
            _ => colors.warning,
        };

        let header_account_badge = self.resolved_account.as_ref().map(|(acc, reason)| {
            let status_text = account_badge_label(*reason, acc.auth_status);
            let badge_color = match acc.auth_status {
                AccountAuthStatus::TokenExpired => colors.danger,
                AccountAuthStatus::SignedOut => colors.warning,
                AccountAuthStatus::Active => colors.muted_foreground,
            };
            div()
                .id(SharedString::from(format!("{prefix}-header-account")))
                .test_support()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_1()
                .px_1p5()
                .py(px(1.0))
                .rounded_sm()
                .bg(match acc.auth_status {
                    AccountAuthStatus::TokenExpired => colors.danger.opacity(0.12),
                    AccountAuthStatus::SignedOut => colors.warning.opacity(0.12),
                    AccountAuthStatus::Active => colors.muted.opacity(0.45),
                })
                .text_xs()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(format!("@{}", acc.login)),
                )
                .child(div().text_color(badge_color).child(status_text))
        });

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
                    .when_some(header_account_badge, |row, badge| row.child(badge))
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
                            let ci_tip = t!(
                                "forge.sidebar.branch_ci_tooltip",
                                branch = branch.as_str(),
                                badge = badge,
                                passed = ci.passed_count,
                                total = ci.total_count
                            )
                            .to_string();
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
                                    t!(
                                        "forge.sidebar.auth_connected_tooltip",
                                        provider = provider_name.as_str()
                                    )
                                    .to_string()
                                } else {
                                    t!("forge.sidebar.auth_disconnected_tooltip").to_string()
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
                            .child({
                                let create_label = if self.creating {
                                    t!("forge.common.back").to_string()
                                } else {
                                    t!("forge.common.new").to_string()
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
                                    .tooltip(create_label.clone())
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
                                            view.ensure_mentionable_users_loaded(cx);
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
                            })
                            .child({
                                let refresh_label = t!("forge.common.refresh").to_string();
                                Button::new(SharedString::from(format!("{prefix}-refresh")))
                                    .icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                                    .ghost()
                                    .xsmall()
                                    .p_0p5()
                                    .disabled(self.loading)
                                    .tooltip(refresh_label.clone())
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
                                .child(t!("forge.sidebar.no_remote").to_string()),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-connect-empty")))
                                .secondary()
                                .small()
                                .icon(Icon::new(AssetIconName::Globe).size_3p5())
                                .label(t!("forge.hub.accounts").to_string())
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.open_auth(window, cx);
                                })),
                        ),
                );
        };

        let active_account_id = self
            .resolved_account
            .as_ref()
            .map(|(acc, _)| acc.id.clone());
        let is_explicitly_bound = self
            .resolved_account
            .as_ref()
            .is_some_and(|(_, reason)| *reason == AccountMatchReason::ExplicitRepoBinding);


        // Unified Remote + Account switcher bar (P0):
        // Left: remote pills (when multiple/unsupported remotes) or compact remote label.
        // Right: account dropdown with 3 fixed action groups:
        //   1. Switch to @other (sorted via sort_accounts_for_repo_picker, writes binding)
        //   2. Restore default account (clears explicit binding)
        //   3. Manage accounts
        let unified_switcher_bar = {
            let mut remote_group = div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1();
            if self.all_remotes.len() >= 2
                || (!self.all_remotes.is_empty() && !self.unsupported_remotes.is_empty())
            {
                for remote in &self.all_remotes {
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
                    let mut btn = Button::new(SharedString::from(format!(
                        "{prefix}-remote-{}",
                        remote.remote_name
                    )))
                    .xsmall()
                    .label(label)
                    .tooltip(tooltip)
                    .aria_selected(is_selected);
                    if let Some(icon_path) = remote.provider.icon_path() {
                        btn = btn.icon(Icon::empty().path(SharedString::from(icon_path)).size_3());
                    }
                    let btn = if is_selected {
                        btn.secondary().selected(true)
                    } else {
                        btn.ghost()
                    };
                    remote_group = remote_group.child(btn.on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.select_remote(&remote_name, cx);
                        },
                    )));
                }
                if !self.unsupported_remotes.is_empty() {
                    let names = self.unsupported_remotes.join(", ");
                    remote_group = remote_group.child(
                        div()
                            .px_1p5()
                            .py(px(1.0))
                            .rounded_sm()
                            .bg(colors.muted.opacity(0.45))
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(
                                t!("forge.sidebar.unsupported_remotes", names = names.as_str())
                                    .to_string(),
                            ),
                    );
                }
            } else if let Some(remote_name) = self.selected_remote_name.as_deref() {
                let mut label_row = div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(colors.muted_foreground);
                if let Some(icon_path) = provider.icon_path() {
                    label_row = label_row.child(
                        Icon::empty()
                            .path(SharedString::from(icon_path))
                            .size_3()
                            .flex_shrink_0(),
                    );
                }
                label_row = label_row.child(div().truncate().child(remote_name.to_owned()));
                remote_group = remote_group.child(label_row);
            }

            let (account_btn_label, account_btn_tooltip, account_btn_color) =
                if let Some((acc, reason)) = self.resolved_account.as_ref() {
                    let status_text = account_badge_label(*reason, acc.auth_status);
                    let label = format!("@{} · {}", acc.login, status_text);
                    let tip = t!(
                        "forge.sidebar.account_picker_tooltip",
                        login = acc.login.as_str(),
                        status = status_text.as_str()
                    )
                    .to_string();
                    let color = match acc.auth_status {
                        AccountAuthStatus::TokenExpired => colors.danger,
                        AccountAuthStatus::SignedOut => colors.warning,
                        AccountAuthStatus::Active => colors.foreground,
                    };
                    (label, tip, color)
                } else {
                    (
                        t!("forge.sidebar.account_picker_empty").to_string(),
                        t!("forge.sidebar.auth_disconnected_tooltip").to_string(),
                        colors.muted_foreground,
                    )
                };

            let weak_view = cx.weak_entity();
            let menu_accounts = self.host_accounts.clone();
            let menu_active_id = active_account_id.clone();
            let account_menu_btn =
                Button::new(SharedString::from(format!("{prefix}-account-menu")))
                    .ghost()
                    .xsmall()
                    .flex_shrink_0()
                    .label(account_btn_label)
                    .text_color(account_btn_color)
                    .tooltip(account_btn_tooltip)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                        // Group 1: Switch to @other (writes explicit binding)
                        for acc in &menu_accounts {
                            let is_active = menu_active_id.as_deref() == Some(acc.id.as_str());
                            let mut item_label = format!("@{}", acc.login);
                            if let Some(status) = account_auth_status_label(acc.auth_status) {
                                item_label.push_str(&format!(" ({status})"));
                            }
                            let acc_id = acc.id.clone();
                            let weak = weak_view.clone();
                            menu = menu.item(
                                PopupMenuItem::new(item_label)
                                    .checked(is_active)
                                    .on_click(move |_, _, cx| {
                                        let _ = weak.update(cx, |view, cx| {
                                            view.switch_account(&acc_id, cx);
                                        });
                                    }),
                            );
                        }
                        // Group 2: Restore default account (clears explicit binding)
                        if is_explicitly_bound {
                            if !menu_accounts.is_empty() {
                                menu = menu.separator();
                            }
                            let weak = weak_view.clone();
                            menu = menu.item(
                                PopupMenuItem::new(
                                    t!("forge.sidebar.restore_default_account").to_string(),
                                )
                                .on_click(move |_, _, cx| {
                                    let _ = weak.update(cx, |view, cx| {
                                        view.clear_account_binding(cx);
                                    });
                                }),
                            );
                        }
                        // Group 3: Manage accounts
                        if !menu_accounts.is_empty() || is_explicitly_bound {
                            menu = menu.separator();
                        }
                        let weak = weak_view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t!("forge.sidebar.manage_accounts").to_string())
                                .on_click(move |_, window, cx| {
                                    let _ = weak.update(cx, |view, cx| {
                                        view.open_auth(window, cx);
                                    });
                                }),
                        );
                        menu
                    });

            div()
                .id(SharedString::from(format!("{prefix}-unified-switcher-bar")))
                .test_support()
                .flex_none()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .flex()
                .items_center()
                .justify_between()
                .gap_1p5()
                .child(remote_group)
                .child(account_menu_btn)
        };

        let search_query = self.search_query(cx);
        let parsed_query = search_query::parse_forge_query(self.mode, &search_query);
        let search_active = parsed_query.has_local_filters();
        let total_count = match self.mode {
            ForgeSidebarMode::PullRequests => self.prs.len(),
            ForgeSidebarMode::Issues => self.issues.len(),
        };
        let matched_count = if search_active {
            match self.mode {
                ForgeSidebarMode::PullRequests => self
                    .prs
                    .iter()
                    .filter(|pr| search_query::matches_pr_query(pr, &parsed_query))
                    .count(),
                ForgeSidebarMode::Issues => self
                    .issues
                    .iter()
                    .filter(|issue| search_query::matches_issue_query(issue, &parsed_query))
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

        let show_search_bar = !self.creating
            && !self.detail_loading
            && self.selected_pr_detail.is_none()
            && self.selected_issue_detail.is_none();
        let search_bar = show_search_bar.then(|| {
            let search_aria_label = match self.mode {
                ForgeSidebarMode::PullRequests => t!("forge.sidebar.search_prs").to_string(),
                ForgeSidebarMode::Issues => t!("forge.sidebar.search_issues").to_string(),
            };
            let token_colors = colors;
            div()
                .flex_none()
                .min_w_0()
                .w_full()
                .px_2()
                .py_1p5()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(
                    Input::new(&self.search_input)
                        .id(SharedString::from(format!("{prefix}-search-input")))
                        .w_full()
                        .aria_label(search_aria_label)
                        .prefix(
                            Icon::new(AssetIconName::Search)
                                .size_3p5()
                                .text_color(colors.muted_foreground),
                        )
                        .list(&self.search_suggestions)
                        .token(move |token_ctx, _window, _cx| {
                            search_query::render_search_token(token_ctx, &token_colors)
                        })
                        .on_token_click(cx.listener(
                            |view, ev: &InlineTokenClickEvent, window, cx| {
                                view.handle_search_token_click(ev, window, cx);
                            },
                        ))
                        .suffix(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(count_label),
                        )
                        .cleanable(true),
                )
        });

        let other_host_accounts: Vec<ForgeAccountRecord> = self
            .host_accounts
            .iter()
            .filter(|acc| active_account_id.as_deref() != Some(acc.id.as_str()))
            .cloned()
            .collect();

        let auth_banner = if self.error_is_access_denied && !other_host_accounts.is_empty() {
            let switch_buttons: Vec<_> = other_host_accounts
                .into_iter()
                .map(|acc| {
                    let acc_id = acc.id.clone();
                    Button::new(SharedString::from(format!(
                        "{prefix}-quick-switch-{}",
                        acc.id
                    )))
                    .primary()
                    .xsmall()
                    .label(
                        t!("forge.sidebar.switch_account", login = acc.login.as_str()).to_string(),
                    )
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
                            .child(t!("forge.sidebar.no_access_title").to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(t!("forge.sidebar.no_access_desc").to_string()),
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
                            .child(
                                t!(
                                    "forge.sidebar.rate_limit_title",
                                    provider = provider_name.as_str()
                                )
                                .to_string(),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(t!("forge.sidebar.rate_limit_desc").to_string()),
                    )
                    .when_some(self.error.clone(), |box_el, detail| {
                        box_el.child(div().text_xs().text_color(colors.danger).child(detail))
                    })
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-connect-ratelimit")))
                            .primary()
                            .xsmall()
                            .icon(Icon::new(AssetIconName::Globe).size_3())
                            .label(t!("forge.sidebar.sign_in_now").to_string())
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
            &parsed_query,
            &colors,
            window,
            cx,
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(colors.sidebar)
            .child(header)
            .child(unified_switcher_bar)
            .when_some(search_bar, |panel, bar| panel.child(bar))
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

#[cfg(test)]
mod tests {
    #[test]
    fn icon_only_forge_sidebar_buttons_carry_accessibility_labels() {
        let forge_sidebar = include_str!("render.rs");
        let prod_part = forge_sidebar
            .split("#[cfg(test)]")
            .next()
            .unwrap_or(forge_sidebar);
        for expected in [
            ".accessibility_label(auth_tooltip)",
            ".accessibility_label(create_label)",
            ".aria_expanded(self.creating)",
            ".accessibility_label(refresh_label)",
        ] {
            assert!(
                prod_part.contains(expected),
                "Forge sidebar render.rs is missing `{expected}`"
            );
        }
    }
}
