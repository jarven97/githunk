use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{ActiveRepoInfo, PluginSettingsStore};
use githunk_plugin_forge_api::{
    DeviceCodeChallenge, DevicePollOutcome, ForgeAuthMethod, ForgeProvider, ForgeRegistry,
    OAuthTokenSet,
};
use gpui_kit::base::Disableable as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardItem, FontWeight, SharedString, Window, div, px};

use crate::accounts::{
    clear_account_token_from_host, clear_token_from_host, default_host_for_provider,
    finalize_account_authentication, load_forge_config, parse_ssh_aliases_input,
    restore_token_from_host, save_forge_config, sync_custom_hosts_from_config,
};

#[allow(clippy::too_many_arguments)]
pub(crate) fn open_forge_auth_dialog(
    registry: &ForgeRegistry,
    host: &Arc<dyn githunk_platform::AppHost>,
    settings: Rc<PluginSettingsStore>,
    ssh_aliases: &BTreeMap<String, String>,
    active_repo: Option<&ActiveRepoInfo>,
    auth_revision: Rc<Cell<u64>>,
    on_changed: Option<Rc<dyn Fn(&mut App)>>,
    window: &mut Window,
    cx: &mut App,
) {
    let providers: Vec<Rc<dyn ForgeProvider>> = registry.providers().to_vec();
    if providers.is_empty() {
        return;
    }
    let initial_config = load_forge_config(&settings);
    sync_custom_hosts_from_config(registry, &initial_config);

    let active_target = active_repo.and_then(|repo| {
        registry.resolve_remotes_with_ssh_aliases(
            repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())),
            ssh_aliases,
        )
    });
    let initial_provider_idx = active_target
        .as_ref()
        .and_then(|(p, _, _)| providers.iter().position(|cand| cand.id() == p.id()))
        .unwrap_or(0);
    let initial_host = active_target
        .as_ref()
        .map(|(_, repo, _)| repo.host.clone())
        .unwrap_or_else(|| default_host_for_provider(providers[initial_provider_idx].id()));
    let initial_ssh_alias = active_target
        .as_ref()
        .and_then(|(_, _, alias)| alias.clone())
        .unwrap_or_default();
    restore_token_from_host(
        host.as_ref(),
        providers[initial_provider_idx].as_ref(),
        &initial_host,
    );

    let host_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder("github.com / gitlab.com");
        input.set_value(initial_host.clone(), window, cx);
        input
    });
    let ssh_aliases_input = cx.new(|cx| {
        let mut input =
            InputState::new(window, cx).placeholder("SSH Host 别名，如 github-work（可选，逗号分隔）");
        if !initial_ssh_alias.is_empty() {
            input.set_value(initial_ssh_alias, window, cx);
        }
        input
    });
    let pat_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Personal Access Token (ghp_... / glpat-...)")
            .masked(true)
    });

    #[derive(Clone, Default)]
    struct ForgeAuthDialogState {
        provider_idx: usize,
        device_challenge: Option<DeviceCodeChallenge>,
        status: Option<String>,
        error: Option<String>,
        busy: bool,
    }

    let state = cx.new(|_| ForgeAuthDialogState {
        provider_idx: initial_provider_idx,
        ..ForgeAuthDialogState::default()
    });
    let providers_rc = Rc::new(providers);
    let host_api = Arc::clone(host);
    let notify_auth_changed: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
        auth_revision.set(auth_revision.get().wrapping_add(1));
        if let Some(cb) = &on_changed {
            cb(cx);
        }
    });

    window.defer(cx, move |window, cx| {
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let st = state.read(cx).clone();
            let provider = Rc::clone(&providers_rc[st.provider_idx]);
            let current_host = {
                let raw = host_input.read(cx).value().trim().to_owned();
                if raw.is_empty() {
                    default_host_for_provider(provider.id())
                } else {
                    raw
                }
            };
            let config = load_forge_config(&settings);
            let host_account_count = config.accounts_for_host(provider.id(), &current_host).len();
            let is_connected = host_account_count > 0 || provider.has_token(&current_host);
            let auth_method = provider.auth_method(&current_host);

            let provider_buttons: Vec<_> = providers_rc
                .iter()
                .enumerate()
                .map(|(idx, p)| {
                    let selected = idx == st.provider_idx;
                    let state = state.clone();
                    let host_input = host_input.clone();
                    let providers_rc = Rc::clone(&providers_rc);
                    let host_api = Arc::clone(&host_api);
                    let label = p.display_name().to_owned();
                    let btn = Button::new(SharedString::from(format!("forge-auth-prov-{idx}")))
                        .small()
                        .label(label);
                    let btn = if selected {
                        btn.primary()
                    } else {
                        btn.secondary()
                    };
                    btn.on_click(move |_, window, cx| {
                        let next_host = default_host_for_provider(providers_rc[idx].id());
                        restore_token_from_host(
                            host_api.as_ref(),
                            providers_rc[idx].as_ref(),
                            &next_host,
                        );
                        host_input.update(cx, |input, cx| {
                            input.set_value(next_host, window, cx);
                        });
                        state.update(cx, |s, cx| {
                            s.provider_idx = idx;
                            s.device_challenge = None;
                            s.status = None;
                            s.error = None;
                            cx.notify();
                        });
                        window.refresh();
                    })
                })
                .collect();

            let mut body = div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(div().flex().flex_row().gap_2().children(provider_buttons))
                        .child(
                            div()
                                .text_xs()
                                .text_color(if is_connected {
                                    colors.success
                                } else {
                                    colors.muted_foreground
                                })
                                .child(if host_account_count > 0 {
                                    format!("{host_account_count} 个账号已连接 ({current_host})")
                                } else if is_connected {
                                    format!("已连接 ({current_host})")
                                } else {
                                    "未连接".to_owned()
                                }),
                        ),
                );

            if !config.accounts.is_empty() {
                let mut accounts_list = div()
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
                            .child(format!("已连接账号 ({})", config.accounts.len())),
                    );

                for (idx, acc) in config.accounts.iter().enumerate() {
                    let acc_id_default = acc.id.clone();
                    let acc_id_remove = acc.id.clone();
                    let acc_provider = acc.provider.clone();
                    let acc_host = acc.host.clone();
                    let acc_login = acc.login.clone();
                    let settings_default = Rc::clone(&settings);
                    let settings_remove = Rc::clone(&settings);
                    let notify_default = Rc::clone(&notify_auth_changed);
                    let notify_remove = Rc::clone(&notify_auth_changed);
                    let state_default = state.clone();
                    let state_remove = state.clone();
                    let providers_remove = Rc::clone(&providers_rc);
                    let host_api_remove = Arc::clone(&host_api);

                    let mut subtitle = format!("{} · {}", acc.provider, acc.host);
                    if acc.is_default {
                        subtitle.push_str(" · 默认");
                    }
                    if !acc.ssh_hosts.is_empty() {
                        subtitle.push_str(&format!(" · SSH: {}", acc.ssh_hosts.join(", ")));
                    }

                    accounts_list = accounts_list.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .py_0p5()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(colors.foreground)
                                            .child(format!("@{}", acc.login)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(colors.muted_foreground)
                                            .child(subtitle),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .when(!acc.is_default, |row| {
                                        row.child(
                                            Button::new(SharedString::from(format!(
                                                "forge-account-default-{idx}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label("设为默认")
                                            .on_click(move |_, window, cx| {
                                                let mut next = load_forge_config(&settings_default);
                                                next.set_default_account(&acc_id_default);
                                                save_forge_config(&settings_default, &next);
                                                state_default.update(cx, |s, cx| {
                                                    s.error = None;
                                                    s.status = Some(format!(
                                                        "已将 @{acc_login} 设为默认账号"
                                                    ));
                                                    cx.notify();
                                                });
                                                notify_default(cx);
                                                window.refresh();
                                            }),
                                        )
                                    })
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "forge-account-remove-{idx}"
                                        )))
                                        .danger()
                                        .xsmall()
                                        .label("断开")
                                        .on_click(move |_, window, cx| {
                                            if let Some(p) = providers_remove
                                                .iter()
                                                .find(|p| p.id() == acc_provider)
                                            {
                                                let _ = clear_account_token_from_host(
                                                    host_api_remove.as_ref(),
                                                    p.as_ref(),
                                                    &acc_host,
                                                    &acc_id_remove,
                                                );
                                            }
                                            let mut next = load_forge_config(&settings_remove);
                                            next.remove_account(&acc_id_remove);
                                            save_forge_config(&settings_remove, &next);
                                            state_remove.update(cx, |s, cx| {
                                                s.error = None;
                                                s.status = Some("已断开账号".into());
                                                cx.notify();
                                            });
                                            notify_remove(cx);
                                            window.refresh();
                                        }),
                                    ),
                            ),
                    );
                }

                body = body.child(accounts_list);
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
                                .child("Host (支持自建 GitHub Enterprise / GitLab 域名)"),
                        )
                        .child(Input::new(&host_input).small()),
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
                                .child("SSH Host 别名（可选，匹配 ~/.ssh/config Host）"),
                        )
                        .child(Input::new(&ssh_aliases_input).small()),
                );

            match &auth_method {
                ForgeAuthMethod::DeviceFlow => {
                    let prov_start = Rc::clone(&provider);
                    let host_start = current_host.clone();
                    let state_start = state.clone();
                    let mut oauth_row = div().flex().flex_row().gap_2().child(
                        Button::new("forge-device-start")
                            .primary()
                            .small()
                            .disabled(st.busy)
                            .label("Start OAuth Device Login")
                            .on_click(move |_, _window, cx| {
                                let prov = Rc::clone(&prov_start);
                                let host = host_start.clone();
                                let state = state_start.clone();
                                state.update(cx, |s, cx| {
                                    s.busy = true;
                                    s.error = None;
                                    s.status = Some("Requesting device code...".into());
                                    cx.notify();
                                });
                                cx.spawn(async move |cx| {
                                    let res = prov.start_device_flow(&host).await;
                                    let _ = cx.update(|cx| {
                                        state.update(cx, |s, cx| {
                                            s.busy = false;
                                            match res {
                                                Ok(challenge) => {
                                                    s.status = Some(format!(
                                                        "Enter code {} in your browser, then click Complete Sign-In.",
                                                        challenge.user_code
                                                    ));
                                                    s.device_challenge = Some(challenge);
                                                }
                                                Err(err) => {
                                                    s.error = Some(err.to_string());
                                                    s.status = None;
                                                }
                                            }
                                            cx.notify();
                                        });
                                    });
                                })
                                .detach();
                            }),
                    );

                    if let Some(challenge) = st.device_challenge.clone() {
                        let code_for_copy = challenge.user_code.clone();
                        let uri_for_open = challenge.verification_uri.clone();
                        let host_for_open = Arc::clone(&host_api);
                        oauth_row = oauth_row.child(
                            Button::new("forge-device-open")
                                .secondary()
                                .small()
                                .label(format!("Copy {} & Open Browser", challenge.user_code))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        code_for_copy.clone(),
                                    ));
                                    let _ = host_for_open.open_url(&uri_for_open);
                                }),
                        );

                        let prov_poll = Rc::clone(&provider);
                        let host_poll = current_host.clone();
                        let dev_code = challenge.device_code.clone();
                        let state_poll = state.clone();
                        let host_api_poll = Arc::clone(&host_api);
                        let settings_poll = Rc::clone(&settings);
                        let ssh_input_poll = ssh_aliases_input.clone();
                        let notify_poll = Rc::clone(&notify_auth_changed);
                        oauth_row = oauth_row.child(
                            Button::new("forge-device-poll")
                                .primary()
                                .small()
                                .disabled(st.busy)
                                .label("Complete Sign-In")
                                .on_click(move |_, _window, cx| {
                                    let prov = Rc::clone(&prov_poll);
                                    let host = host_poll.clone();
                                    let dev_code = dev_code.clone();
                                    let state = state_poll.clone();
                                    let host_api = Arc::clone(&host_api_poll);
                                    let settings = Rc::clone(&settings_poll);
                                    let ssh_hosts = parse_ssh_aliases_input(
                                        ssh_input_poll.read(cx).value().as_ref(),
                                    );
                                    let notify_poll = Rc::clone(&notify_poll);
                                    state.update(cx, |s, cx| {
                                        s.busy = true;
                                        s.error = None;
                                        cx.notify();
                                    });
                                    cx.spawn(async move |cx| {
                                        let res = prov.poll_device_flow(&host, &dev_code).await;
                                        match res {
                                            Ok(DevicePollOutcome::Authorized(set)) => {
                                                let saved = finalize_account_authentication(
                                                    host_api,
                                                    prov,
                                                    host,
                                                    set,
                                                    ssh_hosts,
                                                    settings,
                                                )
                                                .await;
                                                let _ = cx.update(|cx| {
                                                    let mut authed = false;
                                                    state.update(cx, |s, cx| {
                                                        s.busy = false;
                                                        match saved {
                                                            Ok(acc) => {
                                                                authed = true;
                                                                s.device_challenge = None;
                                                                s.status = Some(format!(
                                                                    "已连接账号 @{} ({})",
                                                                    acc.login, acc.host
                                                                ));
                                                            }
                                                            Err(err) => s.error = Some(err),
                                                        }
                                                        cx.notify();
                                                    });
                                                    if authed {
                                                        notify_poll(cx);
                                                    }
                                                });
                                            }
                                            other => {
                                                let _ = cx.update(|cx| {
                                                    state.update(cx, |s, cx| {
                                                        s.busy = false;
                                                        match other {
                                                            Ok(DevicePollOutcome::Pending) => {
                                                                s.status = Some(
                                                                    "Waiting for browser authorization..."
                                                                        .into(),
                                                                );
                                                            }
                                                            Ok(DevicePollOutcome::SlowDown {
                                                                next_interval_secs,
                                                            }) => {
                                                                s.status = Some(format!(
                                                                    "Please wait {next_interval_secs}s and retry."
                                                                ));
                                                            }
                                                            Ok(DevicePollOutcome::Denied) => {
                                                                s.device_challenge = None;
                                                                s.error = Some(
                                                                    "Authorization was denied."
                                                                        .into(),
                                                                );
                                                            }
                                                            Ok(DevicePollOutcome::Expired) => {
                                                                s.device_challenge = None;
                                                                s.error = Some(
                                                                    "Device code expired. Start again."
                                                                        .into(),
                                                                );
                                                            }
                                                            Err(err) => {
                                                                s.error = Some(err.to_string())
                                                            }
                                                            Ok(DevicePollOutcome::Authorized(_)) => {
                                                                unreachable!()
                                                            }
                                                        }
                                                        cx.notify();
                                                    });
                                                });
                                            }
                                        }
                                    })
                                    .detach();
                                }),
                        );
                    }
                    body = body.child(oauth_row);
                }
                ForgeAuthMethod::PkceLoopback => {
                    #[cfg(not(target_family = "wasm"))]
                    {
                        let prov_pkce = Rc::clone(&provider);
                        let host_pkce = current_host.clone();
                        let state_pkce = state.clone();
                        let host_api_pkce = Arc::clone(&host_api);
                        let settings_pkce = Rc::clone(&settings);
                        let ssh_input_pkce = ssh_aliases_input.clone();
                        let notify_pkce = Rc::clone(&notify_auth_changed);
                        body = body.child(
                            Button::new("forge-pkce-start")
                                .primary()
                                .small()
                                .disabled(st.busy)
                                .label(format!(
                                    "Sign in with {} (Browser OAuth PKCE)",
                                    provider.display_name()
                                ))
                                .on_click(move |_, _window, cx| {
                                    let prov = Rc::clone(&prov_pkce);
                                    let host = host_pkce.clone();
                                    let state = state_pkce.clone();
                                    let host_api = Arc::clone(&host_api_pkce);
                                    let settings = Rc::clone(&settings_pkce);
                                    let ssh_hosts = parse_ssh_aliases_input(
                                        ssh_input_pkce.read(cx).value().as_ref(),
                                    );
                                    let notify_pkce = Rc::clone(&notify_pkce);
                                    let pkce = githunk_plugin_forge_api::PkceChallenge::generate();
                                    let listener = match githunk_plugin_forge_api::auth::LoopbackOAuthListener::bind() {
                                        Ok(l) => l,
                                        Err(err) => {
                                            state.update(cx, |s, cx| {
                                                s.error = Some(err.to_string());
                                                cx.notify();
                                            });
                                            return;
                                        }
                                    };
                                    let redirect_uri = listener.redirect_uri().to_owned();
                                    let auth_url = match prov.build_pkce_authorize_url(
                                        &host,
                                        &redirect_uri,
                                        &pkce,
                                    ) {
                                        Ok(url) => url,
                                        Err(err) => {
                                            state.update(cx, |s, cx| {
                                                s.error = Some(err.to_string());
                                                cx.notify();
                                            });
                                            return;
                                        }
                                    };
                                    if let Err(err) = host_api.open_url(&auth_url) {
                                        state.update(cx, |s, cx| {
                                            s.error = Some(err.to_string());
                                            cx.notify();
                                        });
                                        return;
                                    }
                                    state.update(cx, |s, cx| {
                                        s.busy = true;
                                        s.error = None;
                                        s.status = Some(
                                            "Waiting for browser OAuth callback...".into(),
                                        );
                                        cx.notify();
                                    });
                                    let expected_state = pkce.state.clone();
                                    let verifier = pkce.verifier.clone();
                                    cx.spawn(async move |cx| {
                                        let code_res = cx
                                            .background_executor()
                                            .spawn(async move {
                                                listener.wait_for_code(
                                                    &expected_state,
                                                    std::time::Duration::from_secs(180),
                                                )
                                            })
                                            .await;
                                        let token_res = match code_res {
                                            Ok(code) => {
                                                prov.exchange_pkce_code(
                                                    &host,
                                                    &redirect_uri,
                                                    &code,
                                                    &verifier,
                                                )
                                                .await
                                            }
                                            Err(err) => Err(err),
                                        };
                                        let saved = match token_res {
                                            Ok(set) => {
                                                finalize_account_authentication(
                                                    host_api,
                                                    prov,
                                                    host,
                                                    set,
                                                    ssh_hosts,
                                                    settings,
                                                )
                                                .await
                                            }
                                            Err(err) => Err(err.to_string()),
                                        };
                                        let _ = cx.update(|cx| {
                                            let mut authed = false;
                                            state.update(cx, |s, cx| {
                                                s.busy = false;
                                                match saved {
                                                    Ok(acc) => {
                                                        authed = true;
                                                        s.status = Some(format!(
                                                            "已连接账号 @{} ({})",
                                                            acc.login, acc.host
                                                        ));
                                                    }
                                                    Err(err) => {
                                                        s.error = Some(err);
                                                        s.status = None;
                                                    }
                                                }
                                                cx.notify();
                                            });
                                            if authed {
                                                notify_pkce(cx);
                                            }
                                        });
                                    })
                                    .detach();
                                }),
                        );
                    }
                    #[cfg(target_family = "wasm")]
                    {
                        body = body.child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child("Local loopback OAuth is desktop-only; use a Personal Access Token below in Web mode."),
                        );
                    }
                }
                ForgeAuthMethod::PatFallback { create_token_url } => {
                    let url = create_token_url.clone();
                    let host_open = Arc::clone(&host_api);
                    body = body.child(
                        Button::new("forge-open-pat-url")
                            .secondary()
                            .small()
                            .label("Create Personal Access Token in Browser")
                            .on_click(move |_, _, _| {
                                let _ = host_open.open_url(&url);
                            }),
                    );
                }
            }

            let prov_save = Rc::clone(&provider);
            let host_save = current_host.clone();
            let pat_save = pat_input.clone();
            let ssh_save = ssh_aliases_input.clone();
            let state_save = state.clone();
            let host_api_save = Arc::clone(&host_api);
            let settings_save = Rc::clone(&settings);
            let notify_save = Rc::clone(&notify_auth_changed);

            let prov_clear = Rc::clone(&provider);
            let host_clear = current_host.clone();
            let state_clear = state.clone();
            let host_api_clear = Arc::clone(&host_api);
            let notify_clear = Rc::clone(&notify_auth_changed);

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
                                .child("Personal Access Token (Self-Hosted / Multi-Account)"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(div().flex_1().child(Input::new(&pat_input).small()))
                                .child(
                                    Button::new("forge-pat-save")
                                        .secondary()
                                        .small()
                                        .disabled(st.busy)
                                        .label("添加 / 保存账号")
                                        .on_click(move |_, window, cx| {
                                            let token =
                                                pat_save.read(cx).value().trim().to_owned();
                                            if token.is_empty() {
                                                state_save.update(cx, |s, cx| {
                                                    s.error =
                                                        Some("Token cannot be empty.".into());
                                                    cx.notify();
                                                });
                                                return;
                                            }
                                            let ssh_hosts = parse_ssh_aliases_input(
                                                ssh_save.read(cx).value().as_ref(),
                                            );
                                            let set = OAuthTokenSet {
                                                access_token: token,
                                                refresh_token: None,
                                                token_type: "bearer".into(),
                                                scope: None,
                                                expires_at_unix: None,
                                            };
                                            pat_save.update(cx, |input, cx| {
                                                input.set_value("", window, cx);
                                            });
                                            state_save.update(cx, |s, cx| {
                                                s.busy = true;
                                                s.error = None;
                                                s.status = Some("正在验证账号信息...".into());
                                                cx.notify();
                                            });
                                            let prov = Rc::clone(&prov_save);
                                            let host = host_save.clone();
                                            let host_api = Arc::clone(&host_api_save);
                                            let settings = Rc::clone(&settings_save);
                                            let state = state_save.clone();
                                            let notify = Rc::clone(&notify_save);
                                            cx.spawn(async move |cx| {
                                                let saved = finalize_account_authentication(
                                                    host_api,
                                                    prov,
                                                    host,
                                                    set,
                                                    ssh_hosts,
                                                    settings,
                                                )
                                                .await;
                                                let _ = cx.update(|cx| {
                                                    let mut ok = false;
                                                    state.update(cx, |s, cx| {
                                                        s.busy = false;
                                                        match saved {
                                                            Ok(acc) => {
                                                                ok = true;
                                                                s.error = None;
                                                                s.status = Some(format!(
                                                                    "已保存账号 @{} ({})",
                                                                    acc.login, acc.host
                                                                ));
                                                            }
                                                            Err(err) => {
                                                                s.error = Some(err);
                                                                s.status = None;
                                                            }
                                                        }
                                                        cx.notify();
                                                    });
                                                    if ok {
                                                        notify(cx);
                                                    }
                                                });
                                            })
                                            .detach();
                                        }),
                                ),
                        ),
                )
                .when(is_connected && host_account_count == 0, |el| {
                    el.child(
                        Button::new("forge-disconnect")
                            .danger()
                            .small()
                            .label(format!("Disconnect {current_host}"))
                            .on_click(move |_, window, cx| {
                                let res = clear_token_from_host(
                                    host_api_clear.as_ref(),
                                    prov_clear.as_ref(),
                                    &host_clear,
                                );
                                let ok = res.is_ok();
                                state_clear.update(cx, |s, cx| {
                                    match res {
                                        Ok(()) => {
                                            s.error = None;
                                            s.status = Some("Disconnected.".into());
                                        }
                                        Err(err) => s.error = Some(err),
                                    }
                                    cx.notify();
                                });
                                if ok {
                                    notify_clear(cx);
                                }
                                window.refresh();
                            }),
                    )
                })
                .when_some(st.status, |el, msg| {
                    el.child(div().text_xs().text_color(colors.success).child(msg))
                })
                .when_some(st.error, |el, msg| {
                    el.child(div().text_xs().text_color(colors.danger).child(msg))
                });

            dialog
                .width(px(580.0))
                .title("管理 GitHub / GitLab 多账号")
                .child(body)
                .footer(
                    DialogFooter::new().child(DialogClose::new().trigger(|b| b.label("Close"))),
                )
        });
    });
}

