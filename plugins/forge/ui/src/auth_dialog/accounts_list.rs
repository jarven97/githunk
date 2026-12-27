use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::PluginSettingsScope;
use githunk_plugin_forge_api::{
    AccountAuthStatus, AccountMatchReason, ForgePluginConfig, ForgeProvider, ForgeRepoRef,
    resolve_account_for_repo,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, FontWeight, SharedString, div, px, rems};
use rust_i18n::t;

use crate::accounts::{
    account_auth_status_label, clear_account_token_from_host, load_forge_config,
    match_reason_label, repo_binding_key, save_forge_config,
};

use super::{ForgeAuthDialogState, UpdatingAccountTarget};

pub(super) struct AccountsSectionCtx<'a> {
    pub(super) config: &'a ForgePluginConfig,
    pub(super) active_repo: Option<&'a ForgeRepoRef>,
    pub(super) settings: &'a PluginSettingsScope,
    pub(super) providers_rc: &'a Rc<Vec<Rc<dyn ForgeProvider>>>,
    pub(super) host_api: &'a Arc<dyn githunk_platform::AppHost>,
    pub(super) host_input: &'a Entity<InputState>,
    pub(super) state: &'a Entity<ForgeAuthDialogState>,
    pub(super) updating_account_id: Option<&'a str>,
    pub(super) notify_auth_changed: &'a Rc<dyn Fn(&mut App)>,
    pub(super) colors: ThemeColor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DialogActiveRepoState {
    pub(crate) binding_key: String,
    pub(crate) resolved_account_id: Option<String>,
    pub(crate) resolved_reason: Option<AccountMatchReason>,
    pub(crate) explicitly_bound_account_id: Option<String>,
}

/// Computes which account is currently active and/or explicitly bound for `active_repo`.
pub(crate) fn resolve_dialog_active_repo_state(
    config: &ForgePluginConfig,
    active_repo: &ForgeRepoRef,
) -> DialogActiveRepoState {
    let binding_key = repo_binding_key(active_repo);
    let resolved = resolve_account_for_repo(config, active_repo, &[binding_key.as_str()]);
    let explicitly_bound_account_id = config.bound_account_id(&binding_key).map(str::to_owned);
    DialogActiveRepoState {
        binding_key,
        resolved_account_id: resolved.as_ref().map(|r| r.account.id.clone()),
        resolved_reason: resolved.as_ref().map(|r| r.reason),
        explicitly_bound_account_id,
    }
}

/// Binds `binding_key` to `account_id` in `config` and persists it.
pub(crate) fn apply_bind_repo(
    settings: &PluginSettingsScope,
    binding_key: &str,
    account_id: &str,
) -> ForgePluginConfig {
    let mut next = load_forge_config(settings);
    next.bind_repo(binding_key.to_owned(), account_id);
    save_forge_config(settings, &next);
    next
}

/// Removes any explicit repo binding for `binding_key` in `config` and persists it.
pub(crate) fn apply_unbind_repo(
    settings: &PluginSettingsScope,
    binding_key: &str,
) -> ForgePluginConfig {
    let mut next = load_forge_config(settings);
    next.unbind_repo(binding_key);
    save_forge_config(settings, &next);
    next
}

/// Non-destructive sign-out: clears token from host keychain and marks account as
/// [`AccountAuthStatus::SignedOut`] while preserving `repo_account_bindings`.
pub(crate) fn apply_sign_out_account(
    settings: &PluginSettingsScope,
    account_id: &str,
) -> ForgePluginConfig {
    let mut next = load_forge_config(settings);
    next.sign_out_account(account_id);
    save_forge_config(settings, &next);
    next
}

/// Shared keychain-clear helper used by both non-destructive Sign Out and full Remove.
fn clear_token_for_account(
    providers: &[Rc<dyn ForgeProvider>],
    host_api: &dyn githunk_platform::AppHost,
    provider_id: &str,
    host: &str,
    account_id: &str,
    login: &str,
    action_label: &str,
) -> Option<String> {
    let provider = providers.iter().find(|p| p.id() == provider_id)?;
    match clear_account_token_from_host(host_api, provider.as_ref(), host, account_id) {
        Ok(()) => None,
        Err(err) => {
            log::warn!("Could not clear stored token on {action_label} for @{login}: {err}");
            Some(err)
        }
    }
}

#[derive(Clone)]
struct AccountRowActions {
    account_id: String,
    provider: String,
    host: String,
    login: String,
    settings: PluginSettingsScope,
    providers: Rc<Vec<Rc<dyn ForgeProvider>>>,
    host_api: Arc<dyn githunk_platform::AppHost>,
    host_input: Entity<InputState>,
    state: Entity<ForgeAuthDialogState>,
    notify_auth_changed: Rc<dyn Fn(&mut App)>,
}

pub(super) fn render_accounts_section(ctx: AccountsSectionCtx<'_>) -> AnyElement {
    let AccountsSectionCtx {
        config,
        active_repo,
        settings,
        providers_rc,
        host_api,
        host_input,
        state,
        updating_account_id,
        notify_auth_changed,
        colors,
    } = ctx;

    if config.accounts.is_empty() {
        return div()
            .p_2p5()
            .rounded_md()
            .border_1()
            .border_color(colors.border)
            .bg(colors.muted.opacity(0.3))
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(t!("forge.auth.empty").to_string())
            .into_any_element();
    }

    let active_repo_state =
        active_repo.map(|repo| resolve_dialog_active_repo_state(config, repo));

    let mut rows = div().flex().flex_col().gap_1p5();
    for acc in &config.accounts {
        let is_active_for_repo = active_repo_state
            .as_ref()
            .and_then(|s| s.resolved_account_id.as_deref())
            == Some(acc.id.as_str());
        let active_reason = is_active_for_repo
            .then(|| active_repo_state.as_ref().and_then(|s| s.resolved_reason))
            .flatten();
        let matches_active_repo_host = active_repo.is_some_and(|repo| {
            acc.provider.eq_ignore_ascii_case(&repo.provider_id)
                && acc.host.eq_ignore_ascii_case(&repo.host)
        });
        let is_explicitly_bound_here = active_repo_state
            .as_ref()
            .and_then(|s| s.explicitly_bound_account_id.as_deref())
            == Some(acc.id.as_str());
        let is_updating_this = updating_account_id == Some(acc.id.as_str());

        let actions = AccountRowActions {
            account_id: acc.id.clone(),
            provider: acc.provider.clone(),
            host: acc.host.clone(),
            login: acc.login.clone(),
            settings: settings.clone(),
            providers: Rc::clone(providers_rc),
            host_api: Arc::clone(host_api),
            host_input: host_input.clone(),
            state: state.clone(),
            notify_auth_changed: Rc::clone(notify_auth_changed),
        };
        let matched_provider = providers_rc.iter().find(|p| p.id() == acc.provider);
        let icon_path = matched_provider.and_then(|p| p.icon_path());
        let provider_label = matched_provider
            .map(|p| p.display_name())
            .unwrap_or(acc.provider.as_str());
        let mut subtitle = format!("{provider_label} · {}", acc.host);
        if acc.is_default {
            subtitle.push_str(&t!("forge.auth.default_suffix"));
        }

        let status_badge = account_auth_status_label(acc.auth_status).map(|label| {
            let color = match acc.auth_status {
                AccountAuthStatus::TokenExpired => colors.danger,
                AccountAuthStatus::SignedOut => colors.warning,
                AccountAuthStatus::Active => colors.muted_foreground,
            };
            div()
                .flex_shrink_0()
                .px_1p5()
                .py(px(1.0))
                .rounded_sm()
                .bg(color.opacity(0.14))
                .text_xs()
                .text_color(color)
                .child(label)
        });

        let active_repo_badge = is_active_for_repo.then(|| {
            let mut label = t!("forge.auth.active_for_repo").to_string();
            if let Some(reason) = active_reason {
                label.push_str(&format!(" · {}", match_reason_label(reason)));
            }
            div()
                .flex_shrink_0()
                .px_1p5()
                .py(px(1.0))
                .rounded_sm()
                .bg(colors.accent.opacity(0.24))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.accent_foreground)
                .child(label)
        });

        let binding_key_for_btn = active_repo_state.as_ref().map(|s| s.binding_key.clone());

        rows = rows.child(
            div()
                .id(SharedString::from(format!("forge-account-row-{}", acc.id)))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded_sm()
                .border_1()
                .border_color(if is_active_for_repo {
                    colors.accent.opacity(0.55)
                } else if is_updating_this {
                    colors.warning.opacity(0.55)
                } else {
                    colors.border.opacity(0.35)
                })
                .when(is_active_for_repo, |row| {
                    row.bg(colors.accent.opacity(0.12))
                })
                .when(!is_active_for_repo, |row| {
                    row.hover(|s| s.bg(colors.list_hover))
                })
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when_some(icon_path, |row, path| {
                            row.child(
                                Icon::empty()
                                    .path(SharedString::from(path))
                                    .size_4()
                                    .flex_shrink_0(),
                            )
                        })
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(colors.foreground)
                                                .child(format!("@{}", acc.login)),
                                        )
                                        .when_some(active_repo_badge, |row, badge| row.child(badge))
                                        .when_some(status_badge, |row, badge| row.child(badge)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(colors.muted_foreground)
                                        .child(subtitle),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_end()
                        .gap_1()
                        .when_some(
                            matches_active_repo_host
                                .then_some(binding_key_for_btn)
                                .flatten(),
                            |row, binding_key| {
                                let act = actions.clone();
                                let label = if is_explicitly_bound_here {
                                    t!("forge.auth.unbind_repo").to_string()
                                } else {
                                    t!("forge.auth.bind_repo").to_string()
                                };
                                let btn_id = if is_explicitly_bound_here {
                                    format!("forge-account-unbind-{}", act.account_id)
                                } else {
                                    format!("forge-account-bind-{}", act.account_id)
                                };
                                let btn = Button::new(SharedString::from(btn_id))
                                    .xsmall()
                                    .label(label);
                                let btn = if is_explicitly_bound_here {
                                    btn.secondary()
                                } else {
                                    btn.ghost()
                                };
                                row.child(btn.on_click(move |_, window, cx| {
                                    if is_explicitly_bound_here {
                                        apply_unbind_repo(&act.settings, &binding_key);
                                        act.state.update(cx, |s, cx| {
                                            s.error = None;
                                            s.status = Some(
                                                t!("forge.auth.unbind_repo_done").to_string(),
                                            );
                                            cx.notify();
                                        });
                                    } else {
                                        apply_bind_repo(
                                            &act.settings,
                                            &binding_key,
                                            &act.account_id,
                                        );
                                        act.state.update(cx, |s, cx| {
                                            s.error = None;
                                            s.status = Some(
                                                t!(
                                                    "forge.auth.bind_repo_done",
                                                    login = act.login.as_str()
                                                )
                                                .to_string(),
                                            );
                                            cx.notify();
                                        });
                                    }
                                    (act.notify_auth_changed)(cx);
                                    window.refresh();
                                }))
                            },
                        )
                        .when(!acc.is_default, |row| {
                            let act = actions.clone();
                            row.child(
                                Button::new(SharedString::from(format!(
                                    "forge-account-default-{}",
                                    act.account_id
                                )))
                                .ghost()
                                .xsmall()
                                .label(t!("forge.auth.set_default").to_string())
                                .on_click(
                                    move |_, window, cx| {
                                        let mut next = load_forge_config(&act.settings);
                                        next.set_default_account(&act.account_id);
                                        save_forge_config(&act.settings, &next);
                                        act.state.update(cx, |s, cx| {
                                            s.error = None;
                                            s.status = Some(
                                                t!(
                                                    "forge.auth.set_default_done",
                                                    login = act.login.as_str()
                                                )
                                                .to_string(),
                                            );
                                            cx.notify();
                                        });
                                        (act.notify_auth_changed)(cx);
                                        window.refresh();
                                    },
                                ),
                            )
                        })
                        .child({
                            let act = actions.clone();
                            Button::new(SharedString::from(format!(
                                "forge-account-update-token-{}",
                                act.account_id
                            )))
                            .ghost()
                            .xsmall()
                            .label(t!("forge.auth.update_token").to_string())
                            .on_click(move |_, window, cx| {
                                let target_provider_idx = act
                                    .providers
                                    .iter()
                                    .position(|p| p.id() == act.provider);
                                act.host_input.update(cx, |input, cx| {
                                    input.set_value(act.host.clone(), window, cx);
                                });
                                act.state.update(cx, |s, cx| {
                                    if let Some(idx) = target_provider_idx {
                                        s.provider_idx = idx;
                                    }
                                    s.device_challenge = None;
                                    s.error = None;
                                    s.status = None;
                                    s.updating_account = Some(UpdatingAccountTarget {
                                        account_id: act.account_id.clone(),
                                        provider: act.provider.clone(),
                                        host: act.host.clone(),
                                        login: act.login.clone(),
                                    });
                                    cx.notify();
                                });
                            })
                        })
                        .when(acc.is_active(), |row| {
                            let act = actions.clone();
                            row.child(
                                Button::new(SharedString::from(format!(
                                    "forge-account-signout-{}",
                                    act.account_id
                                )))
                                .ghost()
                                .xsmall()
                                .label(t!("forge.auth.sign_out").to_string())
                                .on_click(move |_, window, cx| {
                                    let token_clear_err = clear_token_for_account(
                                        &act.providers,
                                        act.host_api.as_ref(),
                                        &act.provider,
                                        &act.host,
                                        &act.account_id,
                                        &act.login,
                                        "sign-out",
                                    );
                                    apply_sign_out_account(&act.settings, &act.account_id);
                                    act.state.update(cx, |s, cx| {
                                        s.error = token_clear_err.map(|err| {
                                            t!(
                                                "forge.auth.sign_out_token_error",
                                                error = err.as_str()
                                            )
                                            .to_string()
                                        });
                                        s.status = Some(
                                            t!(
                                                "forge.auth.signed_out_done",
                                                login = act.login.as_str()
                                            )
                                            .to_string(),
                                        );
                                        cx.notify();
                                    });
                                    (act.notify_auth_changed)(cx);
                                    window.refresh();
                                }),
                            )
                        })
                        .child({
                            let act = actions;
                            Button::new(SharedString::from(format!(
                                "forge-account-remove-{}",
                                act.account_id
                            )))
                            .danger()
                            .xsmall()
                            .label(t!("forge.common.remove").to_string())
                            .on_click(move |_, window, cx| {
                                let token_clear_err = clear_token_for_account(
                                    &act.providers,
                                    act.host_api.as_ref(),
                                    &act.provider,
                                    &act.host,
                                    &act.account_id,
                                    &act.login,
                                    "remove",
                                );
                                let mut next = load_forge_config(&act.settings);
                                next.remove_account(&act.account_id);
                                save_forge_config(&act.settings, &next);
                                act.state.update(cx, |s, cx| {
                                    if s.updating_account
                                        .as_ref()
                                        .is_some_and(|t| t.account_id == act.account_id)
                                    {
                                        s.updating_account = None;
                                    }
                                    s.error = token_clear_err.map(|err| {
                                        t!(
                                            "forge.auth.remove_token_error",
                                            error = err.as_str()
                                        )
                                        .to_string()
                                    });
                                    s.status = Some(
                                        t!(
                                            "forge.auth.removed_done",
                                            login = act.login.as_str()
                                        )
                                        .to_string(),
                                    );
                                    cx.notify();
                                });
                                (act.notify_auth_changed)(cx);
                                window.refresh();
                            })
                        }),
                ),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(colors.border)
        .bg(colors.muted.opacity(0.35))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.muted_foreground)
                .child(
                    t!(
                        "forge.auth.connected_accounts",
                        count = config.accounts.len()
                    )
                    .to_string(),
                ),
        )
        .child(div().max_h(rems(13.5)).overflow_y_scrollbar().child(rows))
        .into_any_element()
}
