use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::PluginSettingsScope;
use githunk_plugin_forge_api::{DevicePollOutcome, ForgeAuthMethod, ForgeProvider, OAuthTokenSet};
use gpui_kit::base::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClipboardItem, Entity, div};

use crate::accounts::{finalize_account_authentication, parse_ssh_aliases_input};
use crate::{is_zh_locale, tr};

use super::ForgeAuthDialogState;

pub(super) struct OAuthFlowCtx<'a> {
    pub(super) provider: &'a Rc<dyn ForgeProvider>,
    pub(super) current_host: &'a str,
    pub(super) state: &'a Entity<ForgeAuthDialogState>,
    pub(super) st: &'a ForgeAuthDialogState,
    pub(super) host_api: &'a Arc<dyn githunk_platform::AppHost>,
    pub(super) settings: &'a PluginSettingsScope,
    pub(super) ssh_aliases_input: &'a Entity<InputState>,
    pub(super) pat_input: &'a Entity<InputState>,
    pub(super) notify_auth_changed: &'a Rc<dyn Fn(&mut App)>,
    pub(super) colors: ThemeColor,
}

pub(super) fn render_auth_method_section(
    auth_method: &ForgeAuthMethod,
    ctx: &OAuthFlowCtx<'_>,
) -> AnyElement {
    match auth_method {
        ForgeAuthMethod::DeviceFlow => render_device_flow(ctx),
        ForgeAuthMethod::PkceLoopback => render_pkce_flow(ctx),
        ForgeAuthMethod::PatFallback { create_token_url } => {
            let url = create_token_url.clone();
            let host_open = Arc::clone(ctx.host_api);
            Button::new("forge-open-pat-url")
                .secondary()
                .small()
                .label(tr(
                    "在浏览器中创建 Personal Access Token",
                    "Create Personal Access Token in Browser",
                ))
                .on_click(move |_, _, _| {
                    let _ = host_open.open_url(&url);
                })
                .into_any_element()
        }
    }
}

fn render_device_flow(ctx: &OAuthFlowCtx<'_>) -> AnyElement {
    let prov_start = Rc::clone(ctx.provider);
    let host_start = ctx.current_host.to_owned();
    let state_start = ctx.state.clone();
    let mut oauth_row = div().flex().flex_row().flex_wrap().gap_2().child(
        Button::new("forge-device-start")
            .primary()
            .small()
            .disabled(ctx.st.busy)
            .label(tr("浏览器 OAuth 登录", "Sign In via Browser OAuth"))
            .on_click(move |_, _window, cx| {
                let prov = Rc::clone(&prov_start);
                let host = host_start.clone();
                let state = state_start.clone();
                state.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    s.status = Some(tr("正在请求设备授权码...", "Requesting device code...").into());
                    cx.notify();
                });
                cx.spawn(async move |cx| {
                    let res = prov.start_device_flow(&host).await;
                    cx.update(|cx| {
                        state.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(challenge) => {
                                    s.status = Some(if is_zh_locale() {
                                        format!(
                                            "请在浏览器中输入授权码 {}，完成后点击「完成登录」。",
                                            challenge.user_code
                                        )
                                    } else {
                                        format!(
                                            "Enter code {} in your browser, then click Complete Sign In.",
                                            challenge.user_code
                                        )
                                    });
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

    if let Some(challenge) = ctx.st.device_challenge.clone() {
        let code_for_copy = challenge.user_code.clone();
        let uri_for_open = challenge.verification_uri.clone();
        let host_for_open = Arc::clone(ctx.host_api);
        oauth_row = oauth_row.child(
            Button::new("forge-device-open")
                .secondary()
                .small()
                .label(if is_zh_locale() {
                    format!("复制 {} 并打开浏览器", challenge.user_code)
                } else {
                    format!("Copy {} & Open Browser", challenge.user_code)
                })
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code_for_copy.clone()));
                    let _ = host_for_open.open_url(&uri_for_open);
                }),
        );

        let prov_poll = Rc::clone(ctx.provider);
        let host_poll = ctx.current_host.to_owned();
        let dev_code = challenge.device_code.clone();
        let state_poll = ctx.state.clone();
        let host_api_poll = Arc::clone(ctx.host_api);
        let settings_poll = ctx.settings.clone();
        let ssh_input_poll = ctx.ssh_aliases_input.clone();
        let notify_poll = Rc::clone(ctx.notify_auth_changed);
        oauth_row = oauth_row.child(
            Button::new("forge-device-poll")
                .primary()
                .small()
                .disabled(ctx.st.busy)
                .label(tr("完成登录", "Complete Sign In"))
                .on_click(move |_, _window, cx| {
                    let prov = Rc::clone(&prov_poll);
                    let host = host_poll.clone();
                    let dev_code = dev_code.clone();
                    let state = state_poll.clone();
                    let host_api = Arc::clone(&host_api_poll);
                    let settings = settings_poll.clone();
                    let ssh_hosts =
                        parse_ssh_aliases_input(ssh_input_poll.read(cx).value().as_ref());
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
                                    host_api, prov, host, set, ssh_hosts, settings,
                                )
                                .await;
                                cx.update(|cx| {
                                    let mut authed = false;
                                    state.update(cx, |s, cx| {
                                        s.busy = false;
                                        match saved {
                                            Ok(acc) => {
                                                authed = true;
                                                s.device_challenge = None;
                                                s.status = Some(if is_zh_locale() {
                                                    format!(
                                                        "已添加账号 @{} ({})",
                                                        acc.login, acc.host
                                                    )
                                                } else {
                                                    format!(
                                                        "Added account @{} ({})",
                                                        acc.login, acc.host
                                                    )
                                                });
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
                                cx.update(|cx| {
                                    state.update(cx, |s, cx| {
                                        s.busy = false;
                                        match other {
                                            Ok(DevicePollOutcome::Pending) => {
                                                s.status = Some(
                                                    tr(
                                                        "等待浏览器完成授权...",
                                                        "Waiting for browser authorization...",
                                                    )
                                                    .into(),
                                                );
                                            }
                                            Ok(DevicePollOutcome::SlowDown {
                                                next_interval_secs,
                                            }) => {
                                                s.status = Some(if is_zh_locale() {
                                                    format!(
                                                        "请等待 {next_interval_secs} 秒后重试。"
                                                    )
                                                } else {
                                                    format!(
                                                        "Please wait {next_interval_secs} seconds before retrying."
                                                    )
                                                });
                                            }
                                            Ok(DevicePollOutcome::Denied) => {
                                                s.device_challenge = None;
                                                s.error = Some(
                                                    tr(
                                                        "授权已被拒绝。",
                                                        "Authorization was denied.",
                                                    )
                                                    .into(),
                                                );
                                            }
                                            Ok(DevicePollOutcome::Expired) => {
                                                s.device_challenge = None;
                                                s.error = Some(
                                                    tr(
                                                        "授权码已过期，请重新开始。",
                                                        "Device code expired. Please try again.",
                                                    )
                                                    .into(),
                                                );
                                            }
                                            Err(err) => s.error = Some(err.to_string()),
                                            Ok(DevicePollOutcome::Authorized(_)) => unreachable!(),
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

    oauth_row.into_any_element()
}

fn render_pkce_flow(ctx: &OAuthFlowCtx<'_>) -> AnyElement {
    #[cfg(not(target_family = "wasm"))]
    {
        let prov_pkce = Rc::clone(ctx.provider);
        let host_pkce = ctx.current_host.to_owned();
        let state_pkce = ctx.state.clone();
        let host_api_pkce = Arc::clone(ctx.host_api);
        let settings_pkce = ctx.settings.clone();
        let ssh_input_pkce = ctx.ssh_aliases_input.clone();
        let notify_pkce = Rc::clone(ctx.notify_auth_changed);
        Button::new("forge-pkce-start")
            .primary()
            .small()
            .disabled(ctx.st.busy)
            .label(if is_zh_locale() {
                format!(
                    "使用 {} 浏览器登录 (OAuth PKCE)",
                    ctx.provider.display_name()
                )
            } else {
                format!(
                    "Sign In with {} in Browser (OAuth PKCE)",
                    ctx.provider.display_name()
                )
            })
            .on_click(move |_, _window, cx| {
                let prov = Rc::clone(&prov_pkce);
                let host = host_pkce.clone();
                let state = state_pkce.clone();
                let host_api = Arc::clone(&host_api_pkce);
                let settings = settings_pkce.clone();
                let ssh_hosts = parse_ssh_aliases_input(ssh_input_pkce.read(cx).value().as_ref());
                let notify_pkce = Rc::clone(&notify_pkce);
                let pkce = match githunk_plugin_forge_api::PkceChallenge::try_generate() {
                    Ok(pkce) => pkce,
                    Err(err) => {
                        state.update(cx, |s, cx| {
                            s.error = Some(err.to_string());
                            cx.notify();
                        });
                        return;
                    }
                };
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
                let auth_url = match prov.build_pkce_authorize_url(&host, &redirect_uri, &pkce) {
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
                        tr(
                            "等待浏览器 OAuth 回调...",
                            "Waiting for browser OAuth callback...",
                        )
                        .into(),
                    );
                    cx.notify();
                });
                let expected_state = pkce.state.clone();
                let verifier = pkce.verifier.clone();
                cx.spawn(async move |cx| {
                    let code_res = cx
                        .background_executor()
                        .spawn(async move {
                            listener
                                .wait_for_code(&expected_state, std::time::Duration::from_secs(180))
                        })
                        .await;
                    let token_res = match code_res {
                        Ok(code) => {
                            prov.exchange_pkce_code(&host, &redirect_uri, &code, &verifier)
                                .await
                        }
                        Err(err) => Err(err),
                    };
                    let saved = match token_res {
                        Ok(set) => {
                            finalize_account_authentication(
                                host_api, prov, host, set, ssh_hosts, settings,
                            )
                            .await
                        }
                        Err(err) => Err(err.to_string()),
                    };
                    cx.update(|cx| {
                        let mut authed = false;
                        state.update(cx, |s, cx| {
                            s.busy = false;
                            match saved {
                                Ok(acc) => {
                                    authed = true;
                                    s.status = Some(if is_zh_locale() {
                                        format!("已添加账号 @{} ({})", acc.login, acc.host)
                                    } else {
                                        format!("Added account @{} ({})", acc.login, acc.host)
                                    });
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
            })
            .into_any_element()
    }
    #[cfg(target_family = "wasm")]
    {
        div()
            .text_xs()
            .text_color(ctx.colors.muted_foreground)
            .child(tr(
                "Web 模式下不支持本地 OAuth 回调，请使用下方 Personal Access Token 添加账号。",
                "Local OAuth callback is unavailable in Web mode. Use a Personal Access Token below.",
            ))
            .into_any_element()
    }
}

pub(super) fn render_pat_section(ctx: &OAuthFlowCtx<'_>) -> AnyElement {
    let prov_save = Rc::clone(ctx.provider);
    let host_save = ctx.current_host.to_owned();
    let pat_save = ctx.pat_input.clone();
    let ssh_save = ctx.ssh_aliases_input.clone();
    let state_save = ctx.state.clone();
    let host_api_save = Arc::clone(ctx.host_api);
    let settings_save = ctx.settings.clone();
    let notify_save = Rc::clone(ctx.notify_auth_changed);

    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(ctx.colors.muted_foreground)
                .child(tr(
                    "Personal Access Token（支持自建域名与多账号）",
                    "Personal Access Token (supports self-hosted domains & multiple accounts)",
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(ctx.pat_input).aria_label("Personal Access Token")),
                )
                .child(
                    Button::new("forge-pat-save")
                        .secondary()
                        .disabled(ctx.st.busy)
                        .label(tr("添加账号", "Add Account"))
                        .on_click(move |_, window, cx| {
                            let token = pat_save.read(cx).value().trim().to_owned();
                            if token.is_empty() {
                                state_save.update(cx, |s, cx| {
                                    s.error = Some(
                                        tr("Token 不能为空。", "Token cannot be empty.").into(),
                                    );
                                    cx.notify();
                                });
                                return;
                            }
                            let ssh_hosts =
                                parse_ssh_aliases_input(ssh_save.read(cx).value().as_ref());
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
                                s.status =
                                    Some(tr("正在验证账号信息...", "Verifying account...").into());
                                cx.notify();
                            });
                            let prov = Rc::clone(&prov_save);
                            let host = host_save.clone();
                            let host_api = Arc::clone(&host_api_save);
                            let settings = settings_save.clone();
                            let state = state_save.clone();
                            let notify = Rc::clone(&notify_save);
                            cx.spawn(async move |cx| {
                                let saved = finalize_account_authentication(
                                    host_api, prov, host, set, ssh_hosts, settings,
                                )
                                .await;
                                cx.update(|cx| {
                                    let mut ok = false;
                                    state.update(cx, |s, cx| {
                                        s.busy = false;
                                        match saved {
                                            Ok(acc) => {
                                                ok = true;
                                                s.error = None;
                                                s.status = Some(if is_zh_locale() {
                                                    format!(
                                                        "已添加账号 @{} ({})",
                                                        acc.login, acc.host
                                                    )
                                                } else {
                                                    format!(
                                                        "Added account @{} ({})",
                                                        acc.login, acc.host
                                                    )
                                                });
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
        )
        .into_any_element()
}
