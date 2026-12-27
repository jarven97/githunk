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

use rust_i18n::t;

use crate::accounts::{finalize_account_authentication, update_account_token_in_place};

use super::{ForgeAuthDialogState, UpdatingAccountTarget};

pub(super) struct OAuthFlowCtx<'a> {
    pub(super) provider: &'a Rc<dyn ForgeProvider>,
    pub(super) current_host: &'a str,
    pub(super) state: &'a Entity<ForgeAuthDialogState>,
    pub(super) st: &'a ForgeAuthDialogState,
    pub(super) host_api: &'a Arc<dyn githunk_platform::AppHost>,
    pub(super) settings: &'a PluginSettingsScope,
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
                .label(t!("forge.auth.create_pat_browser").to_string())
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
            .label(t!("forge.auth.device_start").to_string())
            .on_click(move |_, _window, cx| {
                let prov = Rc::clone(&prov_start);
                let host = host_start.clone();
                let state = state_start.clone();
                state.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    s.status = Some(t!("forge.auth.device_requesting").to_string());
                    cx.notify();
                });
                cx.spawn(async move |cx| {
                    let res = prov.start_device_flow(&host).await;
                    cx.update(|cx| {
                        state.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(challenge) => {
                                    s.status = Some(
                                        t!(
                                            "forge.auth.device_enter_code",
                                            code = challenge.user_code.as_str()
                                        )
                                        .to_string(),
                                    );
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
                .label(
                    t!(
                        "forge.auth.device_copy_open",
                        code = challenge.user_code.as_str()
                    )
                    .to_string(),
                )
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
        let notify_poll = Rc::clone(ctx.notify_auth_changed);
        let updating_poll = ctx.st.updating_account.clone();
        oauth_row = oauth_row.child(
            Button::new("forge-device-poll")
                .primary()
                .small()
                .disabled(ctx.st.busy)
                .label(t!("forge.auth.device_poll").to_string())
                .on_click(move |_, _window, cx| {
                    let prov = Rc::clone(&prov_poll);
                    let host = host_poll.clone();
                    let dev_code = dev_code.clone();
                    let state = state_poll.clone();
                    let host_api = Arc::clone(&host_api_poll);
                    let settings = settings_poll.clone();
                    let notify_poll = Rc::clone(&notify_poll);
                    let target = updating_poll.clone();
                    state.update(cx, |s, cx| {
                        s.busy = true;
                        s.error = None;
                        cx.notify();
                    });
                    cx.spawn(async move |cx| {
                        let res = prov.poll_device_flow(&host, &dev_code).await;
                        match res {
                            Ok(DevicePollOutcome::Authorized(set)) => {
                                let (was_update, saved) = save_token_for_dialog(
                                    target, host_api, prov, host, set, settings,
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
                                                s.updating_account = None;
                                                s.status = Some(if was_update {
                                                    t!(
                                                        "forge.auth.updated_token_done",
                                                        login = acc.login.as_str(),
                                                        host = acc.host.as_str()
                                                    )
                                                    .to_string()
                                                } else {
                                                    t!(
                                                        "forge.auth.added_account",
                                                        login = acc.login.as_str(),
                                                        host = acc.host.as_str()
                                                    )
                                                    .to_string()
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
                                                    t!("forge.auth.device_waiting").to_string(),
                                                );
                                            }
                                            Ok(DevicePollOutcome::SlowDown {
                                                next_interval_secs,
                                            }) => {
                                                s.status = Some(
                                                    t!(
                                                        "forge.auth.device_slow_down",
                                                        seconds = next_interval_secs
                                                    )
                                                    .to_string(),
                                                );
                                            }
                                            Ok(DevicePollOutcome::Denied) => {
                                                s.device_challenge = None;
                                                s.error = Some(
                                                    t!("forge.auth.device_denied").to_string(),
                                                );
                                            }
                                            Ok(DevicePollOutcome::Expired) => {
                                                s.device_challenge = None;
                                                s.error = Some(
                                                    t!("forge.auth.device_expired").to_string(),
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
        let notify_pkce = Rc::clone(ctx.notify_auth_changed);
        let updating_pkce = ctx.st.updating_account.clone();
        Button::new("forge-pkce-start")
            .primary()
            .small()
            .disabled(ctx.st.busy)
            .label(
                t!(
                    "forge.auth.pkce_start",
                    provider = ctx.provider.display_name()
                )
                .to_string(),
            )
            .on_click(move |_, _window, cx| {
                let prov = Rc::clone(&prov_pkce);
                let host = host_pkce.clone();
                let state = state_pkce.clone();
                let host_api = Arc::clone(&host_api_pkce);
                let settings = settings_pkce.clone();
                let notify_pkce = Rc::clone(&notify_pkce);
                let target = updating_pkce.clone();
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
                    s.status = Some(t!("forge.auth.pkce_waiting").to_string());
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
                    let (was_update, saved) = match token_res {
                        Ok(set) => {
                            save_token_for_dialog(target, host_api, prov, host, set, settings).await
                        }
                        Err(err) => (target.is_some(), Err(err.to_string())),
                    };
                    cx.update(|cx| {
                        let mut authed = false;
                        state.update(cx, |s, cx| {
                            s.busy = false;
                            match saved {
                                Ok(acc) => {
                                    authed = true;
                                    s.updating_account = None;
                                    s.status = Some(if was_update {
                                        t!(
                                            "forge.auth.updated_token_done",
                                            login = acc.login.as_str(),
                                            host = acc.host.as_str()
                                        )
                                        .to_string()
                                    } else {
                                        t!(
                                            "forge.auth.added_account",
                                            login = acc.login.as_str(),
                                            host = acc.host.as_str()
                                        )
                                        .to_string()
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
            .child(t!("forge.auth.pkce_wasm_unsupported").to_string())
            .into_any_element()
    }
}

async fn save_token_for_dialog(
    updating_target: Option<UpdatingAccountTarget>,
    host_api: Arc<dyn githunk_platform::AppHost>,
    provider: Rc<dyn ForgeProvider>,
    host: String,
    token_set: OAuthTokenSet,
    settings: PluginSettingsScope,
) -> (
    bool,
    Result<githunk_plugin_forge_api::ForgeAccountRecord, String>,
) {
    if let Some(target) = updating_target {
        let res = update_account_token_in_place(
            host_api,
            provider,
            target.account_id,
            target.host,
            token_set,
            settings,
        )
        .await;
        (true, res)
    } else {
        let res =
            finalize_account_authentication(host_api, provider, host, token_set, settings).await;
        (false, res)
    }
}

pub(super) fn render_pat_section(ctx: &OAuthFlowCtx<'_>) -> AnyElement {
    let prov_save = Rc::clone(ctx.provider);
    let host_save = ctx.current_host.to_owned();
    let pat_save = ctx.pat_input.clone();
    let state_save = ctx.state.clone();
    let host_api_save = Arc::clone(ctx.host_api);
    let settings_save = ctx.settings.clone();
    let notify_save = Rc::clone(ctx.notify_auth_changed);
    let updating_target = ctx.st.updating_account.clone();
    let button_label = if updating_target.is_some() {
        t!("forge.auth.update_token_save").to_string()
    } else {
        t!("forge.auth.add_account").to_string()
    };

    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(ctx.colors.muted_foreground)
                .child(t!("forge.auth.pat_label").to_string()),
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
                        .label(button_label)
                        .on_click(move |_, window, cx| {
                            let token = pat_save.read(cx).value().trim().to_owned();
                            if token.is_empty() {
                                state_save.update(cx, |s, cx| {
                                    s.error = Some(t!("forge.auth.pat_empty").to_string());
                                    cx.notify();
                                });
                                return;
                            }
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
                                s.status = Some(t!("forge.auth.pat_verifying").to_string());
                                cx.notify();
                            });
                            let prov = Rc::clone(&prov_save);
                            let host = host_save.clone();
                            let host_api = Arc::clone(&host_api_save);
                            let settings = settings_save.clone();
                            let state = state_save.clone();
                            let notify = Rc::clone(&notify_save);
                            let target = updating_target.clone();
                            cx.spawn(async move |cx| {
                                let (was_update, saved) = save_token_for_dialog(
                                    target, host_api, prov, host, set, settings,
                                )
                                .await;
                                cx.update(|cx| {
                                    let mut ok = false;
                                    state.update(cx, |s, cx| {
                                        s.busy = false;
                                        match saved {
                                            Ok(acc) => {
                                                ok = true;
                                                s.updating_account = None;
                                                s.error = None;
                                                s.status = Some(if was_update {
                                                    t!(
                                                        "forge.auth.updated_token_done",
                                                        login = acc.login.as_str(),
                                                        host = acc.host.as_str()
                                                    )
                                                    .to_string()
                                                } else {
                                                    t!(
                                                        "forge.auth.added_account",
                                                        login = acc.login.as_str(),
                                                        host = acc.host.as_str()
                                                    )
                                                    .to_string()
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
